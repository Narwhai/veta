//! Bringing the library up to date with a scan.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use rusqlite::params;

use super::{Library, Result, RootId, unix_now};
use crate::extract;
use crate::item::{ItemId, Metadata};
use crate::property::ItemType;
use crate::scan::{Fingerprint, Found, FoundFile};

/// What a scan changed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    /// New items.
    pub added: usize,
    /// New files that are another copy of something, joined to its item.
    pub copies: usize,
    /// Files found somewhere else.
    pub moved: usize,
    /// Files whose content changed.
    pub changed: usize,
    /// Files that aren't there any more. Their items stay.
    pub missing: usize,
    /// Files and folders that couldn't be read, one line each.
    pub problems: Vec<String>,
}

struct Row {
    id: i64,
    item: ItemId,
    root: RootId,
    path: String,
    fingerprint: Fingerprint,
    was_missing: bool,
    /// Whether the scan found it.
    seen: bool,
}

impl Library {
    /// Brings the library up to date with what a scan found, all of it or none.
    ///
    /// A file keeps its item when it's changed, moved or renamed. One that's new joins the item of
    /// a file with the same content, else the item of the same thing (see [`extract::identity`]),
    /// else gets its own.
    pub fn apply(&mut self, found: Found) -> Result<Report> {
        self.keep_readings(&found)?;
        let kinds = self.kinds()?;
        let mut report = Report { problems: found.problems, ..Report::default() };
        let mut files = Files::read(self)?;
        let now = unix_now();
        let active: HashSet<RootId> = found.roots.iter().map(|r| r.id).collect();
        let tx = self.db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        {
            let mut update = tx.prepare(
                "UPDATE files SET root = ?, path = ?, size = ?, modified = ?, fingerprint = ?, missing_since = NULL WHERE id = ?",
            )?;
            let mut insert_item = tx.prepare("INSERT INTO items(id, type, added) VALUES (?,?,?)")?;
            let mut insert_file =
                tx.prepare("INSERT INTO files(item, root, path, size, modified, fingerprint) VALUES (?,?,?,?,?,?)")?;
            // Files still where they were go first, so a copy of one isn't taken for its move.
            let mut new: Vec<(RootId, &FoundFile)> = Vec::new();
            for root in &found.roots {
                for file in &root.files {
                    let Some(&at) = files.by_path.get(&(root.id, file.path.clone())) else {
                        new.push((root.id, file));
                        continue;
                    };
                    let (stamp, row) = (&file.stamp, &mut files.rows[at]);
                    row.seen = true;
                    let changed = row.fingerprint != stamp.fingerprint;
                    if changed || row.was_missing || files.modified[at] != stamp.modified {
                        let (size, print) = (stamp.size as i64, stamp.fingerprint.0);
                        update.execute(params![root.id.0, file.path, size, stamp.modified, print, row.id])?;
                    }
                    report.changed += usize::from(changed);
                    files.set_fingerprint(at, stamp.fingerprint);
                }
            }
            let unread = |row: &Row| {
                found.roots.iter().any(|r| {
                    let inside = |u: &String| {
                        u.is_empty()
                            || row.path.strip_prefix(u.as_str()).is_some_and(|p| p.is_empty() || p.starts_with('/'))
                    };
                    r.id == row.root && r.unread.iter().any(inside)
                })
            };
            for (root, file) in new {
                let (stamp, print) = (&file.stamp, file.stamp.fingerprint);
                let same: Vec<usize> = files.by_content.get(&print).cloned().unwrap_or_default();
                // The same content that's gone from its place has moved here. If its folder just
                // can't be reached, this is a copy.
                if let Some(at) = same.iter().copied().find(|&at| !files.rows[at].seen && !unread(&files.rows[at])) {
                    let row = &mut files.rows[at];
                    row.seen = true;
                    update.execute(params![root.0, file.path, stamp.size as i64, stamp.modified, print.0, row.id])?;
                    report.moved += 1;
                    continue;
                }
                let (item_type, said, name) = extract::describe(Path::new(&file.path), files.readings.get(&print));
                let keys = extract::identity(item_type, &said, &name);
                let known = same.first().map(|&at| files.rows[at].item);
                let item = match known.or_else(|| keys.iter().find_map(|k| files.by_identity.get(k).copied())) {
                    Some(item) => {
                        report.copies += usize::from(!item_type.has_tracks() || known.is_some());
                        item
                    }
                    None => {
                        let item = ItemId::new();
                        // A library made today from years of files still sorts by when each came.
                        insert_item.execute(params![item.to_string(), item_type.code(), file.created.min(now)])?;
                        report.added += 1;
                        item
                    }
                };
                insert_file.execute(params![
                    item.to_string(),
                    root.0,
                    file.path,
                    stamp.size as i64,
                    stamp.modified,
                    print.0
                ])?;
                let row = Row {
                    id: tx.last_insert_rowid(),
                    item,
                    root,
                    path: file.path.clone(),
                    fingerprint: print,
                    was_missing: false,
                    seen: true,
                };
                files.push(row, stamp.modified, keys);
            }
            for row in &files.rows {
                if !row.seen && !row.was_missing && active.contains(&row.root) && !unread(row) {
                    tx.execute("UPDATE files SET missing_since = ? WHERE id = ?", params![now, row.id])?;
                    report.missing += 1;
                }
            }
        }
        tx.commit()?;
        self.reload()?;
        self.gather()?;
        self.welcome_kinds(&kinds)?;
        Ok(report)
    }

    fn keep_readings(&mut self, found: &Found) -> Result<()> {
        let tx = self.cache.transaction()?;
        {
            let mut insert =
                tx.prepare("INSERT OR REPLACE INTO readings(fingerprint, version, meta, error) VALUES (?,?,?,?)")?;
            for (print, reading) in &found.readings {
                let meta = reading.as_ref().ok().map(serde_json::to_string).transpose()?;
                insert.execute(params![print.0, extract::VERSION, meta, reading.as_ref().err()])?;
            }
        }
        tx.commit()?;
        Ok(())
    }
}

/// The library's files, found by where they are, what's in them and what they are.
struct Files {
    rows: Vec<Row>,
    modified: Vec<i64>,
    by_path: HashMap<(RootId, String), usize>,
    by_content: HashMap<Fingerprint, Vec<usize>>,
    by_identity: HashMap<String, ItemId>,
    /// Read for this scan or before it.
    readings: HashMap<Fingerprint, Metadata>,
}

impl Files {
    fn read(library: &Library) -> Result<Files> {
        let mut files = Files {
            rows: Vec::new(),
            modified: Vec::new(),
            by_path: HashMap::new(),
            by_content: HashMap::new(),
            by_identity: HashMap::new(),
            readings: HashMap::new(),
        };
        let mut stmt = library.cache.prepare("SELECT fingerprint, meta FROM readings WHERE meta IS NOT NULL")?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            files.readings.insert(Fingerprint(row.get(0)?), serde_json::from_str(&row.get::<_, String>(1)?)?);
        }
        let mut stmt = library.db.prepare(
            "SELECT f.id, f.item, f.root, f.path, f.fingerprint, f.missing_since IS NOT NULL, f.modified, i.type
             FROM files f JOIN items i ON i.id = f.item ORDER BY f.id",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let item: String = row.get(1)?;
            let file = Row {
                id: row.get(0)?,
                item: ItemId::parse(&item).ok_or("Unreadable item id")?,
                root: RootId(row.get(2)?),
                path: row.get(3)?,
                fingerprint: Fingerprint(row.get(4)?),
                was_missing: row.get(5)?,
                seen: false,
            };
            let item_type = ItemType::from_code(&row.get::<_, String>(7)?).ok_or("Unknown item type")?;
            let reading = files.readings.get(&file.fingerprint);
            let (said, name) = extract::describe_as(item_type, Path::new(&file.path), reading);
            files.push(file, row.get(6)?, extract::identity(item_type, &said, &name));
        }
        Ok(files)
    }

    fn push(&mut self, row: Row, modified: i64, keys: Vec<String>) {
        let at = self.rows.len();
        self.by_path.insert((row.root, row.path.clone()), at);
        self.by_content.entry(row.fingerprint).or_default().push(at);
        for key in keys {
            self.by_identity.entry(key).or_insert(row.item);
        }
        self.rows.push(row);
        self.modified.push(modified);
    }

    fn set_fingerprint(&mut self, at: usize, print: Fingerprint) {
        let old = std::mem::replace(&mut self.rows[at].fingerprint, print);
        if old != print {
            self.by_content.entry(old).or_default().retain(|&i| i != at);
            self.by_content.entry(print).or_default().push(at);
        }
    }
}
