//! The databases' tables, and opening them.

use std::path::Path;

use rusqlite::{Connection, TransactionBehavior};

use super::backup::{self, Backup};
use super::{Error, Result, films, unix_now, write_view};
use crate::property::ItemType;
use crate::query::View;

const VERSION: i64 = 8;

pub(super) const V1: &str = "
-- A removed folder stays, inactive, with its files: nothing typed is lost with it.
CREATE TABLE roots (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    path TEXT NOT NULL UNIQUE,
    active INTEGER NOT NULL DEFAULT 1 CHECK(active IN (0, 1))
);
CREATE TABLE items (
    id TEXT PRIMARY KEY,
    type TEXT NOT NULL,
    added INTEGER NOT NULL
) WITHOUT ROWID;
-- Paths are relative to their folder, so a library moves by moving its folders.
CREATE TABLE files (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    item TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    root INTEGER NOT NULL REFERENCES roots(id),
    path TEXT NOT NULL,
    size INTEGER NOT NULL,
    modified INTEGER NOT NULL,
    fingerprint BLOB NOT NULL CHECK(length(fingerprint) = 32),
    missing_since INTEGER,
    UNIQUE(root, path)
);
CREATE INDEX files_item ON files(item);
-- People's own. Veta's are in the code (see property.rs), so edits can't have a foreign key.
CREATE TABLE properties (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    kind TEXT NOT NULL,
    types TEXT NOT NULL DEFAULT '[]' CHECK(json_valid(types))
);
-- What someone typed: a JSON list of strings, empty to hide what the files say.
CREATE TABLE edits (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    item TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    property TEXT NOT NULL,
    stored TEXT NOT NULL CHECK(json_valid(stored)),
    UNIQUE(item, property)
);
CREATE INDEX edits_property ON edits(property);
CREATE TABLE views (
    id TEXT PRIMARY KEY,
    body TEXT NOT NULL CHECK(json_valid(body))
);
PRAGMA user_version = 1;";

const V2: &str = "
ALTER TABLE views ADD COLUMN position INTEGER NOT NULL DEFAULT 0;
UPDATE views SET position = rowid;
PRAGMA user_version = 2;";

const V3: &str = "
-- Which film an item is, by TMDB's number, or none because a person said so. What TMDB says about
-- it is in the cache: its terms don't let that be kept for good.
CREATE TABLE matches (
    item TEXT PRIMARY KEY REFERENCES items(id) ON DELETE CASCADE,
    film INTEGER,
    chosen INTEGER NOT NULL CHECK(chosen IN (0, 1)),
    CHECK(film IS NOT NULL OR chosen)
) WITHOUT ROWID;
PRAGMA user_version = 3;";

const V4: &str = "
-- Each time an item was opened from Veta.
CREATE TABLE openings (
    item TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    opened INTEGER NOT NULL
);
CREATE INDEX openings_item ON openings(item, opened);
PRAGMA user_version = 4;";

const V5: &str = "
-- The show or comic an episode or volume is in. Those are items too, without files.
ALTER TABLE items ADD COLUMN parent TEXT REFERENCES items(id) ON DELETE SET NULL;
CREATE INDEX items_parent ON items(parent);
PRAGMA user_version = 5;";

const V6: &str = "
-- How far someone got in something, by file since copies differ: how many seconds into it.
CREATE TABLE places (
    file INTEGER PRIMARY KEY REFERENCES files(id) ON DELETE CASCADE,
    at REAL NOT NULL CHECK(at >= 0),
    saved INTEGER NOT NULL
);
PRAGMA user_version = 6;";

const V7: &str = "
-- In a book that's read, `at` is how much of it, from 0 to 1, and this is what the reader finds the
-- very words by. Nothing else looks into it.
ALTER TABLE places ADD COLUMN words TEXT;
PRAGMA user_version = 7;";

const V8: &str = "
-- What someone marked in a book, by file since copies differ. Each is an item too, so it can have
-- properties. The words are here, so it says them without the file and is found in another copy.
-- `at` is how far through the book it is, and `place` is what the reader finds it by.
CREATE TABLE highlights (
    item TEXT PRIMARY KEY REFERENCES items(id) ON DELETE CASCADE,
    file INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
    at REAL NOT NULL,
    text TEXT NOT NULL,
    chapter TEXT,
    color TEXT NOT NULL,
    place TEXT NOT NULL
) WITHOUT ROWID;
CREATE INDEX highlights_file ON highlights(file);
PRAGMA user_version = 8;";

/// Opens `library.db` in `dir`, first backing it up if it hasn't been today. The backup comes
/// back for the JSON copy that goes with it.
pub(super) fn open(dir: &Path) -> Result<(Connection, Option<Backup>)> {
    let mut db = Connection::open(dir.join("library.db"))?;
    db.busy_timeout(std::time::Duration::from_secs(2))?;
    db.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = FULL;")?;
    let version: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if (1..VERSION).contains(&version) {
        backup::before_upgrade(&db, dir, VERSION)?;
    }
    let backup = if version == 0 { None } else { Backup::today(&db, dir)? };
    prepare(&mut db)?;
    Ok((db, backup))
}

/// Brings the tables up to date.
pub(super) fn prepare(db: &mut Connection) -> Result<()> {
    db.execute_batch("PRAGMA foreign_keys = ON;")?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let version: i64 = tx.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version > VERSION {
        return Err("This library needs a newer version of Veta.".into());
    }
    for step in [V1, V2, V3, V4, V5, V6, V7, V8].iter().skip(version as usize) {
        tx.execute_batch(step)?;
    }
    if version == 0 {
        for (name, types) in
            [("Everything", vec![]), ("Books", vec![ItemType::Book]), ("Movies", vec![ItemType::Movie])]
        {
            write_view(&tx, &View::new(name, types))?;
        }
    }
    tx.commit()?;
    Ok(())
}

/// What reading files gave, by their content. Any problem with it is solved by starting over.
pub(super) fn open_cache(dir: Option<&Path>) -> Result<Connection> {
    let prepare = |db: Connection| -> Result<Connection> {
        db.busy_timeout(std::time::Duration::from_secs(2))?;
        db.execute_batch(
            "PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;
             CREATE TABLE IF NOT EXISTS readings (
                 fingerprint BLOB PRIMARY KEY,
                 version INTEGER NOT NULL,
                 meta TEXT,
                 error TEXT
             ) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS artwork (
                 fingerprint BLOB PRIMARY KEY,
                 version INTEGER NOT NULL,
                 image BLOB
             );
             -- Films and shows, which TMDB numbers apart.
             DROP TABLE IF EXISTS films;
             CREATE TABLE IF NOT EXISTS titles (
                 kind TEXT NOT NULL,
                 id INTEGER NOT NULL,
                 fetched INTEGER NOT NULL,
                 film TEXT NOT NULL,
                 PRIMARY KEY(kind, id)
             ) WITHOUT ROWID;
             -- Items that couldn't be matched, with the films they could be.
             CREATE TABLE IF NOT EXISTS searches (
                 item TEXT PRIMARY KEY,
                 asked TEXT NOT NULL,
                 searched INTEGER NOT NULL,
                 films TEXT NOT NULL
             ) WITHOUT ROWID;
             -- What services say about people, by their numbers.
             CREATE TABLE IF NOT EXISTS people (
                 service TEXT NOT NULL,
                 id INTEGER NOT NULL,
                 fetched INTEGER NOT NULL,
                 body TEXT NOT NULL,
                 PRIMARY KEY(service, id)
             ) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS pictures (
                 path TEXT NOT NULL,
                 size TEXT NOT NULL,
                 fetched INTEGER NOT NULL,
                 image BLOB,
                 PRIMARY KEY(path, size)
             );",
        )?;
        db.query_row(
            "SELECT count(fingerprint) + count(version) + count(meta) + count(error) FROM readings",
            [],
            |_| Ok(()),
        )?;
        films::expire(&db, unix_now())?;
        Ok(db)
    };
    let Some(dir) = dir else {
        return prepare(Connection::open_in_memory()?);
    };
    let path = dir.join("cache.db");
    if let Ok(db) = Connection::open(&path).map_err(Error::from).and_then(prepare) {
        return Ok(db);
    }
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(dir.join(format!("cache.db{suffix}")));
    }
    prepare(Connection::open(&path)?)
}
