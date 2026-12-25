//! A copy of the library a day, for the last seven days it was opened, and one as JSON that
//! anything can read.

use std::fs;
use std::path::{Path, PathBuf};

use rusqlite::Connection;
use serde_json::{Map, Value as Json, json};

use super::{Library, Result, unix_now};
use crate::item::Item;
use crate::property::{Origin, Property, id};
use crate::value::{Kind, PartialDate};

const KEPT: usize = 7;

pub(super) struct Backup {
    dir: PathBuf,
}

impl Backup {
    /// Copies the database if it hasn't been today (UTC), dropping the oldest copies.
    pub(super) fn today(db: &Connection, dir: &Path) -> Result<Option<Backup>> {
        let dir = dir.join("backups");
        let target = dir.join(format!("library-{}.db", PartialDate::from_unix(unix_now())));
        if target.exists() {
            return Ok(None);
        }
        copy(db, &dir, &target)?;
        let mut copies: Vec<PathBuf> = fs::read_dir(&dir)?
            .filter_map(|e| Some(e.ok()?.path()))
            .filter(|p| {
                p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("library-") && n.ends_with(".db"))
            })
            .collect();
        copies.sort();
        let extra = copies.len().saturating_sub(KEPT);
        copies.iter().take(extra).try_for_each(fs::remove_file)?;
        Ok(Some(Backup { dir }))
    }

    pub(super) fn export(self, library: &Library) -> Result<()> {
        let partial = self.dir.join("partial.json");
        fs::write(&partial, serde_json::to_vec_pretty(&library.export()?)?)?;
        fs::rename(partial, self.dir.join("library.json"))?;
        Ok(())
    }
}

/// Copies the database before its tables change, whether or not it has been copied today. These
/// aren't cleared away.
pub(super) fn before_upgrade(db: &Connection, dir: &Path, version: i64) -> Result<()> {
    let dir = dir.join("backups");
    copy(db, &dir, &dir.join(format!("before-version-{version}-{}.db", unix_now())))
}

/// Writes the copy whole or not at all.
fn copy(db: &Connection, dir: &Path, target: &Path) -> Result<()> {
    fs::create_dir_all(dir)?;
    let partial = dir.join(format!("partial-{}", std::process::id()));
    let _ = fs::remove_file(&partial);
    // This includes what's still in the write-ahead log.
    db.execute("VACUUM INTO ?", [partial.to_str().ok_or("The library's folder isn't valid text.")?])?;
    Ok(fs::rename(&partial, target)?)
}

impl Library {
    /// What an item's properties say, without what Veta works out.
    fn values_of(&self, item: &Item) -> Map<String, Json> {
        let shown = |p: &Property| {
            let value = item.value(p.id.as_str());
            let shown = match value.texts() {
                [] if value.is_none() => return None,
                [] => json!(p.kind.display(value)),
                [one] if p.kind != Kind::List => json!(one),
                many => json!(many),
            };
            Some((p.id.as_str().to_owned(), shown))
        };
        self.catalog().iter().filter(|p| p.origin != Origin::Computed).filter_map(shown).collect()
    }

    /// The library as JSON: its items with the values they show and which of them were typed, the
    /// highlights in them, the people something was said about, the properties people made, and
    /// their views.
    pub fn export(&self) -> Result<Json> {
        let items: Vec<Json> = self
            .items()
            .iter()
            .map(|item| {
                json!({
                    "id": item.id,
                    "type": item.item_type,
                    "in": item.parent,
                    "added": PartialDate::local(item.added).to_string(),
                    "opened": item.opened.map(|at| PartialDate::local(at).to_string()),
                    "place": item.place.and_then(|p| {
                        let file = item.files.iter().find(|f| f.id == p.file)?;
                        let unit = if item.item_type.is_read() { "part" } else { "seconds" };
                        Some(json!({ "file": file.path.to_string_lossy(), unit: p.at }))
                    }),
                    "files": item.files.iter().map(|f| f.path.to_string_lossy()).collect::<Vec<_>>(),
                    "values": self.values_of(item),
                    "film": item.film().map(|f| f.url()),
                    "edited": item.edited,
                })
            })
            .collect();
        let highlights: Vec<Json> = self
            .highlights()
            .iter()
            .filter_map(|item| Some((item, item.highlight.as_ref()?)))
            .map(|(item, highlight)| {
                json!({
                    "id": item.id,
                    "in": highlight.book,
                    "added": PartialDate::local(item.added).to_string(),
                    "text": highlight.text,
                    "chapter": item.value(id::CHAPTER_TITLE).texts().first(),
                    "part": highlight.at,
                    "values": self.values_of(item),
                    "edited": item.edited,
                })
            })
            .collect();
        let people: Vec<Json> = self
            .people()
            .iter()
            .filter(|p| !p.edited.is_empty())
            .map(|p| json!({ "id": p.id, "values": self.values_of(p), "edited": p.edited }))
            .collect();
        let properties: Vec<Json> = self
            .catalog()
            .iter()
            .filter(|p| p.origin == Origin::Custom)
            .map(|p| json!({ "id": p.id, "name": p.name, "kind": p.kind, "types": p.types }))
            .collect();
        Ok(json!({
            "version": 1,
            "items": items,
            "highlights": highlights,
            "people": people,
            "properties": properties,
            "views": self.views(),
        }))
    }
}
