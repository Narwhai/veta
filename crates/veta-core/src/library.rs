//! The library: SQLite is the source of truth, and everything reads a snapshot of it in memory.
//!
//! `library.db` holds what can't be worked out again: which files are one item, what people
//! typed, and their views. What reading the files gives is in `cache.db`, which can be deleted.

mod apply;
mod artwork;
mod backup;
mod change;
mod films;
mod highlights;
mod people;
mod schema;
mod series;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use uuid::Uuid;

use crate::extract;
use crate::extract::Format;
use crate::item::{File, FileId, Item, ItemId, Metadata, Parts, Place, Track};
use crate::online::Titles;
use crate::property::{Catalog, ItemType, Origin, Property, PropertyId, id};
use crate::query::{View, ViewId};
use crate::scan::{Fingerprint, Known, Stamp};
use crate::value::{Kind, Value, text_key};

pub use apply::Report;
pub use artwork::Artwork;
pub use change::{Before, Change, KindPlan};
pub use highlights::{COLORS, Marked};
pub use people::PARTS;
pub use series::has_status;

pub type Error = Box<dyn std::error::Error + Send + Sync>;
pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RootId(pub(crate) i64);

/// A folder the library is made from.
#[derive(Clone, Debug, PartialEq)]
pub struct Root {
    pub id: RootId,
    pub path: PathBuf,
}

impl Root {
    /// Whether it's there now. An unplugged drive's folder isn't, and its items stay.
    pub fn is_reachable(&self) -> bool {
        self.path.is_dir()
    }
}

/// Two items made one, and what it takes to undo that.
#[derive(Clone, Debug)]
pub struct Merged {
    pub into: ItemId,
    from: ItemId,
    item_type: ItemType,
    added: i64,
    parent: Option<ItemId>,
    files: Vec<FileId>,
    /// What was typed on the one that went, and whether the other took it.
    edits: Vec<(String, String, bool)>,
    matched: Option<(Option<i64>, bool, bool)>,
    openings: Vec<i64>,
    children: Vec<String>,
}

pub struct Library {
    /// Where it's kept, unless it's in memory.
    dir: Option<PathBuf>,
    db: Connection,
    cache: Connection,
    catalog: Catalog,
    roots: Vec<Root>,
    items: Vec<Item>,
    /// How many of them are things. Everyone comes after, and then the highlights.
    things: usize,
    /// How many are things or people.
    everyone: usize,
    /// Where each is among them.
    index: HashMap<ItemId, usize>,
    /// Who a name on something is, by its key.
    named: HashMap<(String, ItemId), ItemId>,
    views: Vec<View>,
    titles: Titles,
}

impl Library {
    /// Opens the library kept in `dir`, making one if there's none. The strings are things worth
    /// telling the person that didn't stop it from opening.
    pub fn open(dir: &Path) -> Result<(Library, Vec<String>)> {
        std::fs::create_dir_all(dir)?;
        let (db, saved) = schema::open(dir)?;
        let (mut library, mut warnings) = Library::load(db, schema::open_cache(Some(dir))?)?;
        library.dir = Some(dir.to_owned());
        if let Some(backup) = saved
            && let Err(e) = backup.export(&library)
        {
            warnings.push(format!("Couldn't write the JSON copy of the library: {e}"));
        }
        Ok((library, warnings))
    }

    /// A library that's gone when it's dropped.
    pub fn in_memory() -> Result<Library> {
        let mut db = Connection::open_in_memory()?;
        schema::prepare(&mut db)?;
        Ok(Library::load(db, schema::open_cache(None)?)?.0)
    }

    fn load(db: Connection, cache: Connection) -> Result<(Library, Vec<String>)> {
        let mut library = Library {
            dir: None,
            db,
            cache,
            catalog: Catalog::default(),
            roots: Vec::new(),
            items: Vec::new(),
            things: 0,
            everyone: 0,
            index: HashMap::new(),
            named: HashMap::new(),
            views: Vec::new(),
            titles: Titles::default(),
        };
        library.reload()?;
        let (views, warnings) = read_views(&library.db)?;
        library.views = views;
        let kinds = library.kinds()?;
        library.gather()?;
        library.welcome_kinds(&kinds)?;
        Ok((library, warnings))
    }

    /// The folder it's kept in. One in memory has none.
    pub fn dir(&self) -> Option<&Path> {
        self.dir.as_deref()
    }

    pub fn catalog(&self) -> &Catalog {
        &self.catalog
    }

    pub fn roots(&self) -> &[Root] {
        &self.roots
    }

    /// Every item with a file in one of the folders, in library order.
    pub fn items(&self) -> &[Item] {
        &self.items[..self.things]
    }

    pub fn item(&self, id: ItemId) -> Option<&Item> {
        self.index.get(&id).map(|&at| &self.items[at])
    }

    /// A file, and what it's of.
    pub fn file(&self, id: FileId) -> Option<(&Item, &File)> {
        self.items().iter().find_map(|i| Some((i, i.files.iter().find(|f| f.id == id)?)))
    }

    pub fn views(&self) -> &[View] {
        &self.views
    }

    /// The values a property has across the library, the most used first, with the ones worth
    /// offering anyway after them. Empty for kinds whose values are rarely reused.
    pub fn choices(&self, property: &PropertyId) -> Vec<String> {
        let Some(property) = self.catalog.get(property).filter(|p| matches!(p.kind, Kind::Text | Kind::List)) else {
            return Vec::new();
        };
        let mut used: HashMap<String, (usize, &str)> = HashMap::new();
        for value in self.items.iter().flat_map(|i| i.value(property.id.as_str()).texts()) {
            used.entry(text_key(value)).or_insert((0, value)).0 += 1;
        }
        for value in property.suggestions() {
            used.entry(text_key(value)).or_insert((0, value));
        }
        let mut used: Vec<(usize, &str)> = used.into_values().collect();
        // Suggestions nobody has used keep the order they're given in.
        let place =
            |v: &str| property.suggestions().iter().position(|s| text_key(s) == text_key(v)).unwrap_or(usize::MAX);
        used.sort_by(|(count_a, a), (count_b, b)| {
            let by_name = || crate::value::natural(&text_key(a), &text_key(b));
            count_b.cmp(count_a).then(place(a).cmp(&place(b))).then_with(by_name)
        });
        used.into_iter().map(|(_, v)| v.to_owned()).collect()
    }

    /// Opens the store of covers and stills. Each thread that uses it needs its own.
    pub fn artwork(&self) -> Result<Artwork> {
        Artwork::open(self.dir.as_deref())
    }

    /// Has films go by these titles. It isn't kept: whoever opens the library says.
    pub fn set_titles(&mut self, titles: Titles) -> Result<()> {
        if std::mem::replace(&mut self.titles, titles) == titles {
            return Ok(());
        }
        self.reload()
    }

    /// Reads folders, properties and items again.
    fn reload(&mut self) -> Result<()> {
        self.catalog = read_catalog(&self.db)?;
        self.roots = read_roots(&self.db)?;
        self.items = self.read_items(None)?;
        self.items.sort_by(Item::library_order);
        self.things = self.items.len();
        self.show_people()
    }

    /// Notes where each item is.
    fn place(&mut self) {
        self.index = self.items.iter().enumerate().map(|(n, i)| (i.id, n)).collect();
    }

    /// Reads one item again after a change to it.
    fn refresh(&mut self, id: ItemId) -> Result<()> {
        if self.item(id).is_some_and(|i| i.person.is_some()) {
            return self.show_people();
        }
        if self.item(id).is_some_and(|i| i.highlight.is_some()) {
            return self.show_highlights();
        }
        // A series and what's in it depend on each other.
        if self.item(id).is_none_or(|i| i.parent.is_some() || i.is_series()) {
            return self.reload();
        }
        let before = self.item(id).map(people::names);
        let fresh = self.read_items(Some(id))?;
        let mut everyone = self.items.split_off(self.things);
        everyone.truncate(self.everyone - self.things);
        self.items.retain(|i| i.id != id);
        self.items.extend(fresh);
        self.items.sort_by(Item::library_order);
        self.things = self.items.len();
        if self.items.iter().find(|i| i.id == id).map(people::names) != before {
            return self.show_people();
        }
        self.items.extend(everyone);
        self.everyone = self.items.len();
        self.show_highlights()
    }

    fn read_items(&self, only: Option<ItemId>) -> Result<Vec<Item>> {
        let only = only.map(|id| id.to_string());
        let mut edits: HashMap<String, Vec<(PropertyId, Vec<String>)>> = HashMap::new();
        let mut stmt =
            self.db.prepare("SELECT item, property, stored FROM edits WHERE ?1 IS NULL OR item = ?1 ORDER BY id")?;
        let mut rows = stmt.query([&only])?;
        while let Some(row) = rows.next()? {
            let stored = serde_json::from_str(&row.get::<_, String>(2)?)?;
            edits.entry(row.get(0)?).or_default().push((PropertyId::new(row.get::<_, String>(1)?), stored));
        }
        let mut matches = self.read_matches(only.as_deref())?;
        let sql = "SELECT item, max(opened) FROM openings WHERE ?1 IS NULL OR item = ?1 GROUP BY item";
        let mut stmt = self.db.prepare(sql)?;
        let opened = stmt.query_map([&only], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let opened: HashMap<String, i64> = opened.collect::<rusqlite::Result<_>>()?;
        let mut meta = self.cache.prepare("SELECT meta FROM readings WHERE fingerprint = ? AND meta IS NOT NULL")?;
        let roots: HashMap<RootId, &Path> = self.roots.iter().map(|r| (r.id, r.path.as_path())).collect();
        let mut stmt = self.db.prepare(
            "SELECT i.id, i.type, i.added, f.id, f.root, f.path, f.size, f.missing_since, f.fingerprint, i.parent,
                    p.at, p.saved
             FROM items i JOIN files f ON f.item = i.id JOIN roots r ON r.id = f.root
             LEFT JOIN places p ON p.file = f.id
             WHERE r.active AND (?1 IS NULL OR i.id = ?1) ORDER BY i.id, f.id",
        )?;
        let mut rows = stmt.query([&only])?;
        let mut items: Vec<Parts> = Vec::new();
        let mut place_saved = i64::MIN;
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            let item = ItemId::parse(&id).ok_or("Unreadable item id")?;
            if items.last().is_none_or(|p| p.id != item) {
                let item_type: String = row.get(1)?;
                let item_type = ItemType::from_code(&item_type).ok_or("Unknown item type")?;
                items.push(Parts {
                    opened: opened.get(&id).copied(),
                    edits: edits.remove(&id).unwrap_or_default(),
                    matched: matches.remove(&id).unwrap_or_default(),
                    titles: self.titles,
                    parent: row.get::<_, Option<String>>(9)?.as_deref().and_then(ItemId::parse),
                    ..Parts::new(item, item_type, row.get(2)?)
                });
                place_saved = i64::MIN;
            }
            // Two copies that were made one can each have a place. The later one is where they are.
            if let (Some(at), Some(saved)) = (row.get(10)?, row.get::<_, Option<i64>>(11)?)
                && saved > place_saved
                && let Some(parts) = items.last_mut()
            {
                (parts.place, place_saved) = (Some(Place { file: FileId(row.get(3)?), at }), saved);
            }
            let relative: String = row.get(5)?;
            let reading: Option<String> = meta.query_row([row.get::<_, [u8; 32]>(8)?], |r| r.get(0)).optional()?;
            let reading: Option<Metadata> = reading.map(|m| serde_json::from_str(&m)).transpose()?;
            let item_type = items.last().map_or(ItemType::Video, |p| p.item_type);
            let (said, name) = extract::describe_as(item_type, Path::new(&relative), reading.as_ref());
            let file = File {
                id: FileId(row.get(3)?),
                path: roots[&RootId(row.get(4)?)].join(&relative),
                content: Fingerprint(row.get(8)?),
                size: match said.get(extract::game::WHOLE_SIZE).and_then(|v| v.first()?.parse().ok()) {
                    Some(whole) => whole,
                    None => row.get::<_, i64>(6)? as u64,
                },
                seconds: said.get(id::DURATION).and_then(|v| v.first()?.parse().ok()),
                missing_since: row.get(7)?,
                track: Track::of(&said, &name).filter(|_| Format::of(Path::new(&relative)) == Some(Format::Audio)),
            };
            items.last_mut().expect("pushed above").files.push((file, said, name));
        }
        let mut series: HashMap<ItemId, Parts> = HashMap::new();
        for parent in items.iter().filter_map(|parts| parts.parent) {
            if series.contains_key(&parent) {
                continue;
            }
            let id = parent.to_string();
            let item_type: String = self.db.query_row("SELECT type FROM items WHERE id = ?", [&id], |r| r.get(0))?;
            let item_type = ItemType::from_code(&item_type).ok_or("Unknown item type")?;
            let parts = Parts {
                edits: edits.remove(&id).unwrap_or_default(),
                matched: matches.remove(&id).unwrap_or_default(),
                titles: self.titles,
                ..Parts::new(parent, item_type, 0)
            };
            series.insert(parent, parts);
        }
        let mut stills: HashMap<ItemId, String> = HashMap::new();
        for parts in &mut items {
            let Some(show) = parts.parent.and_then(|p| series.get(&p)?.matched.film()) else { continue };
            let number = |id: &str| parts.first(id).and_then(|n| n.parse().ok());
            let Some(aired) = number(id::EPISODE).and_then(|n| show.episode(number(id::SEASON), n)) else { continue };
            stills.extend(aired.1.still.clone().map(|still| (parts.id, still)));
            parts.episode = Some(aired.1.metadata(aired.0));
        }
        let mut items: Vec<Item> = items.into_iter().map(|parts| Item::resolve(&self.catalog, parts)).collect();
        for item in &mut items {
            item.still = stills.remove(&item.id);
        }
        for (id, mut parts) in series {
            let mut inside: Vec<&Item> = items.iter().filter(|i| i.parent == Some(id)).collect();
            inside.sort_by(|a, b| series::in_order(a, b));
            let derived = series::derive(&inside);
            let children: Vec<ItemId> = inside.iter().map(|i| i.id).collect();
            (parts.said, parts.counted) = (derived.said, derived.counted);
            (parts.added, parts.opened) = (derived.added, derived.opened);
            let mut item = Item::resolve(&self.catalog, parts);
            item.children = children;
            let title = item.title().to_owned();
            items.iter_mut().filter(|i| i.parent == Some(id)).for_each(|i| i.name_series(&title));
            items.push(item);
        }
        Ok(items)
    }

    /// A transaction that holds the write lock from the start, so what it checks stays true.
    fn begin(&mut self) -> Result<Transaction<'_>> {
        Ok(self.db.transaction_with_behavior(TransactionBehavior::Immediate)?)
    }

    // Folders

    /// Adds a folder. Scan afterwards to find what's in it. One that holds folders already in the
    /// library takes their place, keeping their items.
    pub fn add_root(&mut self, path: &Path) -> Result<RootId> {
        let path = folder(path)?;
        if let Some(outer) =
            self.roots.iter().find(|r| Path::new(&path).starts_with(&r.path) && r.path != Path::new(&path))
        {
            return Err(format!("{} is already in the library.", outer.path.display()).into());
        }
        let tx = self.begin()?;
        let id: i64 = tx.query_row(
            "INSERT INTO roots(path) VALUES (?) ON CONFLICT(path) DO UPDATE SET active = 1 RETURNING id",
            [&path],
            |r| r.get(0),
        )?;
        for (inner, inner_path) in all_roots(&tx)? {
            let Ok(prefix) = Path::new(&inner_path).strip_prefix(&path) else {
                continue;
            };
            if inner == id {
                continue;
            }
            let prefix: Vec<_> = prefix.iter().filter_map(|p| p.to_str()).collect();
            // A folder that was removed and added back can have the same file under both.
            tx.execute(
                "UPDATE OR IGNORE files SET root = ?1, path = ?2 || '/' || path WHERE root = ?3",
                params![id, prefix.join("/"), inner],
            )?;
            tx.execute("UPDATE roots SET active = 0 WHERE id = ?", [inner])?;
            tx.execute(
                "DELETE FROM roots WHERE id = ?1 AND NOT EXISTS (SELECT 1 FROM files WHERE root = ?1)",
                [inner],
            )?;
        }
        tx.commit()?;
        self.reload()?;
        Ok(RootId(id))
    }

    /// Takes a folder out of the library. Its items and what's typed on them are kept, and come
    /// back with it or with their files elsewhere.
    pub fn remove_root(&mut self, id: RootId) -> Result<()> {
        self.db.execute("UPDATE roots SET active = 0 WHERE id = ?", [id.0])?;
        self.reload()
    }

    /// Points a folder at where it is now, on this machine or another.
    pub fn move_root(&mut self, id: RootId, path: &Path) -> Result<()> {
        let path = folder(path)?;
        let tx = self.begin()?;
        for (other, other_path) in all_roots(&tx)? {
            let (a, b) = (Path::new(&path), Path::new(&other_path));
            if other != id.0 && (a.starts_with(b) || b.starts_with(a)) {
                return Err(format!("It overlaps {other_path}, which is in the library.").into());
            }
        }
        tx.execute("UPDATE roots SET path = ? WHERE id = ?", params![path, id.0])?;
        tx.commit()?;
        self.reload()
    }

    /// What a scan needs to know.
    pub fn known(&self) -> Result<Known> {
        let mut known =
            Known { roots: self.roots.iter().map(|r| (r.id, r.path.clone())).collect(), ..Known::default() };
        let mut stmt = self.db.prepare("SELECT root, path, size, modified, fingerprint FROM files")?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let stamp = Stamp {
                size: row.get::<_, i64>(2)? as u64,
                modified: row.get(3)?,
                fingerprint: Fingerprint(row.get(4)?),
            };
            known.files.insert((RootId(row.get(0)?), row.get(1)?), stamp);
        }
        let mut stmt = self.cache.prepare("SELECT fingerprint FROM readings WHERE version = ?")?;
        let read = stmt.query_map([extract::VERSION], |r| r.get(0).map(Fingerprint))?;
        known.read = read.collect::<rusqlite::Result<HashSet<_>>>()?;
        Ok(known)
    }

    // Items

    /// Sets a property on an item, over whatever its files say. No values hides what they say.
    pub fn set(&mut self, item: ItemId, property: &PropertyId, values: &[String]) -> Result<()> {
        let property = self.catalog.get(property).ok_or("Unknown property")?;
        let stored = self.stored(property, values)?;
        let id = property.id.clone();
        write_edit(&self.db, item, &id, &stored)?;
        self.changed(item, &id)
    }

    /// Drops what was typed, going back to what the files say.
    pub fn reset(&mut self, item: ItemId, property: &PropertyId) -> Result<()> {
        self.db.execute(
            "DELETE FROM edits WHERE item = ? AND property = ?",
            params![item.to_string(), property.as_str()],
        )?;
        self.changed(item, property)
    }

    /// Reads an item again after a property of it changed. An episode whose series changed goes
    /// to that one.
    fn changed(&mut self, item: ItemId, property: &PropertyId) -> Result<()> {
        let is_part = self.item(item).is_some_and(|i| i.item_type.series().is_some());
        if is_part && property.as_str() == id::SERIES { self.regather(item) } else { self.refresh(item) }
    }

    /// How the library already spells a reusable value: "autumn" is "Autumn" if that's in use.
    /// Titles and the like are nobody else's, so they stay as typed.
    fn spelling(&self, property: &Property, value: &str) -> Option<String> {
        if property.kind != Kind::List && !(property.kind == Kind::Text && property.origin == Origin::Custom) {
            return None;
        }
        let key = text_key(value);
        let mut used = self.items.iter().flat_map(|i| i.value(property.id.as_str()).texts());
        used.find(|v| text_key(v) == key).cloned()
    }

    /// Notes that an item was opened just now.
    pub fn mark_opened(&mut self, item: ItemId) -> Result<()> {
        self.mark_opened_at(item, unix_now())
    }

    fn mark_opened_at(&mut self, item: ItemId, at: i64) -> Result<()> {
        self.db.execute("INSERT INTO openings(item, opened) VALUES (?,?)", params![item.to_string(), at])?;
        self.refresh(item)
    }

    /// Forgets every time an item was opened.
    pub fn forget_openings(&mut self, item: ItemId) -> Result<()> {
        self.db.execute("DELETE FROM openings WHERE item = ?", [item.to_string()])?;
        self.refresh(item)
    }

    /// Keeps how far someone got in something, in place of where they were in it before.
    pub fn set_place(&mut self, place: Place) -> Result<()> {
        self.keep_place(place, None)
    }

    /// The same in a book that's read, with what its reader finds the words by.
    pub fn set_place_in_text(&mut self, place: Place, words: &str) -> Result<()> {
        self.keep_place(place, Some(words))
    }

    /// What was kept with a file's place, for finding the words again.
    pub fn words_at_place(&self, file: FileId) -> Result<Option<String>> {
        let words = self.db.query_row("SELECT words FROM places WHERE file = ?", [file.0], |r| r.get(0));
        Ok(words.optional()?.flatten())
    }

    fn keep_place(&mut self, place: Place, words: Option<&str>) -> Result<()> {
        let item = self.file(place.file).ok_or("Unknown file")?.0.id;
        let tx = self.begin()?;
        forget_place(&tx, item)?;
        tx.execute(
            "INSERT INTO places(file, at, saved, words) VALUES (?,?,?,?)",
            params![place.file.0, place.at, unix_now(), words],
        )?;
        tx.commit()?;
        self.refresh(item)
    }

    pub fn forget_place(&mut self, item: ItemId) -> Result<()> {
        forget_place(&self.db, item)?;
        self.refresh(item)
    }

    /// Changes what an item is.
    pub fn set_type(&mut self, item: ItemId, item_type: ItemType) -> Result<()> {
        self.db.execute("UPDATE items SET type = ? WHERE id = ?", params![item_type.code(), item.to_string()])?;
        self.regather(item)
    }

    /// Whether one item can be a second copy of another: the same sort of thing, and whole.
    pub fn could_merge(&self, one: &Item, other: &Item) -> bool {
        use ItemType::{Book, Document, Movie, Video};
        let types = (one.item_type, other.item_type);
        let alike = types.0 == types.1
            || matches!(types, (Book, Document) | (Document, Book) | (Movie, Video) | (Video, Movie));
        // An episode or a volume is only told from the others by its place in its series.
        one.id != other.id && alike && one.item_type.series().is_none() && one.highlight.is_none()
    }

    /// The items that look like another copy of this one: matched with the same thing, or with the
    /// same title before its subtitle and nothing known that tells them apart.
    pub fn look_alikes(&self, item: &Item) -> Vec<&Item> {
        if item.person.is_some() {
            return self.like_person(item);
        }
        let key = |i: &Item| text_key(&crate::online::books::main_title(i.title())).replace(' ', "");
        let people = |i: &Item| {
            [id::AUTHOR, id::DIRECTOR, id::ARTIST]
                .map(|p| i.value(p).texts().iter().map(|n| text_key(n)).collect::<Vec<_>>())
                .concat()
        };
        let (own, own_people) = (key(item), people(item));
        let year = |i: &Item| match i.value(id::YEAR) {
            Value::Number(year) if !i.item_type.is_read() => Some(*year),
            _ => None,
        };
        let is_like = |other: &&Item| {
            if !self.could_merge(item, other) {
                return false;
            }
            if let (Some(a), Some(b)) = (item.film(), other.film()) {
                return a.work == b.work && (a.id == b.id || a.page.is_some() && a.page == b.page);
            }
            let theirs = people(other);
            let agrees = own_people.is_empty() || theirs.is_empty() || theirs.iter().any(|p| own_people.contains(p));
            let same_year = year(item).zip(year(other)).is_none_or(|(a, b)| a == b);
            !own.is_empty() && own == key(other) && agrees && same_year
        };
        self.items().iter().filter(is_like).collect()
    }

    /// Makes two items one, with the files of both. What's typed on `into` wins. No file is touched.
    pub fn merge(&mut self, into: ItemId, from: ItemId) -> Result<Merged> {
        let (Some(_), Some(item)) = (self.item(into), self.item(from).filter(|_| into != from)) else {
            return Err("Choose two different items.".into());
        };
        let mut merged = Merged {
            into,
            from,
            item_type: item.item_type,
            added: item.added,
            parent: item.parent,
            files: item.files.iter().map(|f| f.id).collect(),
            edits: Vec::new(),
            matched: None,
            openings: Vec::new(),
            children: Vec::new(),
        };
        let ids = params![into.to_string(), from.to_string()];
        let tx = self.db.transaction()?;
        {
            let mut read = tx.prepare(
                "SELECT property, stored, property NOT IN (SELECT property FROM edits WHERE item = ?1) FROM edits WHERE item = ?2",
            )?;
            let rows = read.query_map(ids, |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            merged.edits = rows.collect::<rusqlite::Result<_>>()?;
            let mut read = tx.prepare(
                "SELECT film, chosen, NOT EXISTS (SELECT 1 FROM matches WHERE item = ?1) FROM matches WHERE item = ?2",
            )?;
            merged.matched = read.query_row(ids, |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?;
            let mut read = tx.prepare("SELECT rowid FROM openings WHERE item = ?")?;
            merged.openings = read.query_map([from.to_string()], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            let mut read = tx.prepare("SELECT id FROM items WHERE parent = ?")?;
            merged.children = read.query_map([from.to_string()], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        }
        tx.execute("UPDATE files SET item = ?1 WHERE item = ?2", ids)?;
        tx.execute("UPDATE OR IGNORE edits SET item = ?1 WHERE item = ?2", ids)?;
        tx.execute("UPDATE OR IGNORE matches SET item = ?1 WHERE item = ?2", ids)?;
        tx.execute("UPDATE openings SET item = ?1 WHERE item = ?2", ids)?;
        tx.execute("UPDATE items SET parent = ?1 WHERE parent = ?2", ids)?;
        tx.execute("DELETE FROM items WHERE id = ?2 AND ?1 <> ?2", ids)?;
        tx.commit()?;
        self.reload()?;
        Ok(merged)
    }

    /// Makes one item two again, as they were. What was typed since stays with the one that was kept.
    pub fn unmerge(&mut self, merged: &Merged) -> Result<()> {
        if self.item(merged.into).is_none() || self.item(merged.from).is_some() {
            return Err("They can't be taken apart any more.".into());
        }
        let (into, from) = (merged.into.to_string(), merged.from.to_string());
        let parent = merged.parent.map(|p| p.to_string());
        let tx = self.begin()?;
        tx.execute(
            "INSERT INTO items(id, type, added, parent) VALUES (?,?,?,(SELECT id FROM items WHERE id = ?))",
            params![from, merged.item_type.code(), merged.added, parent],
        )?;
        for file in &merged.files {
            tx.execute("UPDATE files SET item = ? WHERE id = ? AND item = ?", params![from, file.0, into])?;
        }
        for (property, stored, moved) in &merged.edits {
            if *moved {
                tx.execute(
                    "DELETE FROM edits WHERE item = ? AND property = ? AND stored = ?",
                    params![into, property, stored],
                )?;
            }
            tx.execute("INSERT INTO edits(item, property, stored) VALUES (?,?,?)", params![from, property, stored])?;
        }
        if let Some((film, chosen, moved)) = &merged.matched {
            if *moved {
                tx.execute("DELETE FROM matches WHERE item = ? AND film IS ?", params![into, film])?;
            }
            tx.execute("INSERT INTO matches(item, film, chosen) VALUES (?,?,?)", params![from, film, chosen])?;
        }
        for opening in &merged.openings {
            tx.execute("UPDATE openings SET item = ? WHERE rowid = ?", params![from, opening])?;
        }
        for child in &merged.children {
            tx.execute("UPDATE items SET parent = ? WHERE id = ?", params![from, child])?;
        }
        tx.commit()?;
        self.reload()
    }

    /// Gives a file an item of its own. What was typed stays with the item it leaves.
    pub fn split(&mut self, file: FileId) -> Result<ItemId> {
        let item = self.items.iter().find(|i| i.files.iter().any(|f| f.id == file)).ok_or("Unknown file")?;
        if item.files.len() < 2 {
            return Err("It's the item's only file.".into());
        }
        let (new, item_type, added) = (ItemId::new(), item.item_type, item.added);
        let tx = self.begin()?;
        tx.execute(
            "INSERT INTO items(id, type, added) VALUES (?,?,?)",
            params![new.to_string(), item_type.code(), added],
        )?;
        tx.execute("UPDATE files SET item = ? WHERE id = ?", params![new.to_string(), file.0])?;
        tx.commit()?;
        self.reload()?;
        self.gather()?;
        Ok(new)
    }

    // Properties

    /// Makes a property. No types offers it on every one.
    pub fn define(&mut self, name: &str, kind: Kind, types: &[ItemType]) -> Result<PropertyId> {
        if !Kind::CUSTOM.contains(&kind) {
            return Err(format!("{} is only for what Veta measures.", kind.label()).into());
        }
        let name = self.checked_name(name, None)?;
        let id = PropertyId::new(Uuid::now_v7().to_string());
        self.db.execute(
            "INSERT INTO properties(id, name, kind, types) VALUES (?,?,?,?)",
            params![id.as_str(), name, code(&kind)?, serde_json::to_string(types)?],
        )?;
        self.catalog = read_catalog(&self.db)?;
        Ok(id)
    }

    pub fn rename_property(&mut self, id: &PropertyId, name: &str) -> Result<()> {
        self.custom(id)?;
        let name = self.checked_name(name, Some(id))?;
        self.db.execute("UPDATE properties SET name = ? WHERE id = ?", params![name, id.as_str()])?;
        self.catalog = read_catalog(&self.db)?;
        Ok(())
    }

    /// Deletes a property nothing uses any more, so no value is ever lost with it.
    pub fn delete_property(&mut self, id: &PropertyId) -> Result<()> {
        let name = self.custom(id)?.name.clone();
        if let Some(view) = self.views.iter().find(|v| v.uses(id)) {
            return Err(format!("The view “{}” uses {name}.", view.name).into());
        }
        // Counted in the database: items in a removed folder aren't in memory.
        let tx = self.begin()?;
        let used: i64 = tx.query_row("SELECT count(*) FROM edits WHERE property = ?", [id.as_str()], |r| r.get(0))?;
        if used > 0 {
            let items = if used == 1 { "1 item has".to_owned() } else { format!("{used} items have") };
            return Err(format!("{items} {name}. Take it off them first.").into());
        }
        tx.execute("DELETE FROM properties WHERE id = ?", [id.as_str()])?;
        tx.commit()?;
        self.catalog = read_catalog(&self.db)?;
        Ok(())
    }

    fn custom(&self, id: &PropertyId) -> Result<&Property> {
        let property = self.catalog.get(id).ok_or("Unknown property")?;
        if property.origin != Origin::Custom {
            return Err(format!("{} is one of Veta's own properties.", property.name).into());
        }
        Ok(property)
    }

    fn checked_name(&self, name: &str, existing: Option<&PropertyId>) -> Result<String> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 40 || name.chars().any(char::is_control) {
            return Err("Enter a name between 1 and 40 characters.".into());
        }
        if self.catalog.iter().any(|p| Some(&p.id) != existing && text_key(&p.name) == text_key(name)) {
            return Err("That property name is already taken.".into());
        }
        Ok(name.to_owned())
    }

    // Views

    /// Saves a view, adding it after the others when it's new.
    pub fn save_view(&mut self, view: View) -> Result<()> {
        write_view(&self.db, &view)?;
        match self.views.iter_mut().find(|v| v.id == view.id) {
            Some(old) => *old = view,
            None => self.views.push(view),
        }
        Ok(())
    }

    /// Puts the views in this order. Ones left out go last.
    pub fn order_views(&mut self, order: &[ViewId]) -> Result<()> {
        let place = |v: &View| order.iter().position(|id| *id == v.id).unwrap_or(order.len());
        let mut views = self.views.clone();
        views.sort_by_key(place);
        let tx = self.begin()?;
        for (n, view) in views.iter().enumerate() {
            tx.execute("UPDATE views SET position = ? WHERE id = ?", params![n as i64, view.id.0.to_string()])?;
        }
        tx.commit()?;
        self.views = views;
        Ok(())
    }

    pub fn delete_view(&mut self, id: ViewId) -> Result<()> {
        self.db.execute("DELETE FROM views WHERE id = ?", [id.0.to_string()])?;
        self.views.retain(|v| v.id != id);
        Ok(())
    }
}

/// A folder's real path, as text.
fn forget_place(db: &Connection, item: ItemId) -> Result<()> {
    db.execute("DELETE FROM places WHERE file IN (SELECT id FROM files WHERE item = ?)", [item.to_string()])?;
    Ok(())
}

fn folder(path: &Path) -> Result<String> {
    let real = path.canonicalize().map_err(|e| format!("{}: {e}", path.display()))?;
    if !real.is_dir() {
        return Err(format!("{} isn't a folder.", path.display()).into());
    }
    let real = real.to_str().ok_or("The folder's name isn't valid text.")?;
    Ok(real.to_owned())
}

/// Removed folders too.
fn all_roots(db: &Connection) -> Result<Vec<(i64, String)>> {
    let mut stmt = db.prepare("SELECT id, path FROM roots")?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn read_roots(db: &Connection) -> Result<Vec<Root>> {
    let mut stmt = db.prepare("SELECT id, path FROM roots WHERE active ORDER BY id")?;
    let rows = stmt.query_map([], |r| Ok(Root { id: RootId(r.get(0)?), path: r.get::<_, String>(1)?.into() }))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn read_catalog(db: &Connection) -> Result<Catalog> {
    let mut stmt = db.prepare("SELECT id, name, kind, types FROM properties ORDER BY rowid")?;
    let mut rows = stmt.query([])?;
    let mut custom = Vec::new();
    while let Some(row) = rows.next()? {
        custom.push(Property {
            id: PropertyId::new(row.get::<_, String>(0)?),
            name: row.get(1)?,
            kind: serde_json::from_value(row.get::<_, String>(2)?.into())?,
            origin: Origin::Custom,
            types: serde_json::from_str(&row.get::<_, String>(3)?)?,
        });
    }
    Ok(Catalog::new(custom))
}

/// The views that can be read, and a line for each that can't. Those stay in the database.
fn read_views(db: &Connection) -> Result<(Vec<View>, Vec<String>)> {
    let mut stmt = db.prepare("SELECT body FROM views ORDER BY position, rowid")?;
    let (mut views, mut warnings) = (Vec::new(), Vec::new());
    for body in stmt.query_map([], |r| r.get::<_, String>(0))? {
        match serde_json::from_str(&body?) {
            Ok(view) => views.push(view),
            Err(e) => warnings.push(format!("A saved view can't be read: {e}")),
        }
    }
    Ok((views, warnings))
}

fn write_view(db: &Connection, view: &View) -> Result<()> {
    db.execute(
        "INSERT INTO views(id, body, position) VALUES (?,?, (SELECT coalesce(max(position), -1) + 1 FROM views))
         ON CONFLICT(id) DO UPDATE SET body = excluded.body",
        params![view.id.0.to_string(), serde_json::to_string(view)?],
    )?;
    Ok(())
}

fn write_edit(db: &Connection, item: ItemId, property: &PropertyId, stored: &[String]) -> Result<()> {
    // Someone nothing was said about yet isn't stored. Everything else is.
    db.execute(
        "INSERT OR IGNORE INTO items(id, type, added) VALUES (?,?,0)",
        params![item.to_string(), ItemType::Person.code()],
    )?;
    // An existing row keeps its id, and with it its place on the item's page.
    db.execute(
        "INSERT INTO edits(item, property, stored) VALUES (?,?,?)
         ON CONFLICT(item, property) DO UPDATE SET stored = excluded.stored",
        params![item.to_string(), property.as_str(), serde_json::to_string(stored)?],
    )?;
    Ok(())
}

/// A serde name on its own, without the quotes JSON puts around it.
fn code<T: serde::Serialize>(value: &T) -> Result<String> {
    match serde_json::to_value(value)? {
        serde_json::Value::String(s) => Ok(s),
        other => Err(format!("Not a name: {other}").into()),
    }
}

pub(crate) fn unix_now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}
