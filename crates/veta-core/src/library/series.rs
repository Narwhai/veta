//! Shows and comics: items of their own, that have episodes and volumes instead of files.

use std::collections::{HashMap, HashSet};

use rusqlite::params;

use super::{Library, Result, unix_now};
use crate::extract::letters;
use crate::item::{Item, ItemId, Metadata, Source};
use crate::property::{ItemType, id};
use crate::query::View;
use crate::value::{Kind, Value, natural};

const IN_PROGRESS: &str = "In progress";
const FINISHED: &str = "Finished";

/// What finds an episode's show again: the same kind of series by the same name.
type Key = (ItemType, String);

fn key(series: ItemType, name: &str) -> Option<Key> {
    Some((series, letters(name))).filter(|(_, name)| !name.is_empty())
}

impl Library {
    /// Puts episodes and volumes that aren't in a series in theirs, making the ones that are new.
    pub(super) fn gather(&mut self) -> Result<()> {
        // An item without a series' name stays on its own until someone gives it one.
        let lone: Vec<(ItemId, Key, String)> = self
            .items
            .iter()
            .filter(|i| i.parent.is_none())
            .filter_map(|i| {
                let name = i.value(id::SERIES).texts().first()?;
                Some((i.id, key(i.item_type.series()?, name)?, name.clone()))
            })
            .collect();
        if lone.is_empty() {
            return Ok(());
        }
        let mut known: HashMap<Key, ItemId> = HashMap::new();
        for item in &self.items {
            if let (Some(parent), Some(series)) = (item.parent, item.item_type.series()) {
                // What its file calls the series, which may have another title by now.
                let named = item.series_name.as_deref().and_then(|n| key(series, n));
                named.into_iter().for_each(|k| _ = known.entry(k).or_insert(parent));
            }
            if !item.children.is_empty() {
                key(item.item_type, item.title()).into_iter().for_each(|k| _ = known.insert(k, item.id));
            }
        }
        let now = unix_now();
        let tx = self.db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        for (item, key, _) in &lone {
            let series = match known.get(key) {
                Some(series) => *series,
                None => {
                    let series = ItemId::new();
                    let row = params![series.to_string(), key.0.code(), now];
                    tx.execute("INSERT INTO items(id, type, added) VALUES (?,?,?)", row)?;
                    known.insert(key.clone(), series);
                    series
                }
            };
            tx.execute("UPDATE items SET parent = ? WHERE id = ?", params![series.to_string(), item.to_string()])?;
        }
        tx.commit()?;
        self.reload()
    }

    /// The kinds of things there are, in removed folders too.
    pub(super) fn kinds(&self) -> Result<HashSet<String>> {
        let mut stmt = self.db.prepare("SELECT DISTINCT type FROM items")?;
        let kinds = stmt.query_map([], |r| r.get(0))?;
        Ok(kinds.collect::<rusqlite::Result<_>>()?)
    }

    /// Makes a view for shows, one for comics and one for documents when they're the first, given
    /// what there was before. Someone who deletes it isn't given another.
    pub(super) fn welcome_kinds(&mut self, before: &HashSet<String>) -> Result<()> {
        let now = self.kinds()?;
        for kind in
            [ItemType::Show, ItemType::Comic, ItemType::Document, ItemType::Album, ItemType::Audiobook, ItemType::Game]
        {
            let is_new = now.contains(kind.code()) && !before.contains(kind.code());
            if is_new && !self.views.iter().any(|v| v.types.contains(&kind)) {
                self.save_view(View::new(kind.plural(), [kind]))?;
            }
        }
        Ok(())
    }

    /// Takes an item out of its series and puts it in the one it names now.
    pub(super) fn regather(&mut self, item: ItemId) -> Result<()> {
        self.db.execute("UPDATE items SET parent = NULL WHERE id = ?", [item.to_string()])?;
        self.reload()?;
        self.gather()
    }

    /// What's in a series, in order.
    pub fn children<'a>(&'a self, series: &'a Item) -> impl Iterator<Item = &'a Item> {
        series.children.iter().filter_map(|id| self.item(*id))
    }

    /// Where someone is in a series: its first part that's in progress or not finished.
    pub fn next_in<'a>(&'a self, series: &'a Item) -> Option<&'a Item> {
        let is_there = |i: &&Item| i.is_available() && !has_status(i, FINISHED);
        self.children(series).filter(is_there).find(|i| has_status(i, IN_PROGRESS)).or_else(|| {
            // After the last one that was finished, else someone who starts at volume 5 is always
            // sent back to 1.
            let last = self.children(series).enumerate().filter(|(_, i)| has_status(i, FINISHED)).last();
            let after = last.map_or(0, |(n, _)| n + 1);
            self.children(series).skip(after).find(is_there).or_else(|| self.children(series).find(is_there))
        })
    }

    /// Whether any file of an item, or of its parts, was there at the last scan.
    pub fn is_available(&self, item: &Item) -> bool {
        // Someone is always there, and so is what was marked in a book.
        item.person.is_some()
            || item.highlight.is_some()
            || item.is_available()
            || self.children(item).any(Item::is_available)
    }
}

pub fn has_status(item: &Item, status: &str) -> bool {
    item.value(id::STATUS).texts().iter().any(|s| s.eq_ignore_ascii_case(status))
}

/// The order of a series' parts: by season and episode, or volumes and then chapters.
pub(super) fn in_order(a: &Item, b: &Item) -> std::cmp::Ordering {
    let place = |i: &Item| {
        let number = |id: &str| match i.value(id) {
            Value::Number(n) => Some(*n),
            _ => None,
        };
        let (first, second) = match i.item_type {
            ItemType::Episode => {
                // Specials are season 0, and come last. Without a season, they're all one.
                let season = number(id::SEASON).unwrap_or(1.0);
                (if season == 0.0 { f64::MAX } else { season }, number(id::EPISODE))
            }
            _ => match (number(id::SERIES_NUMBER), number(id::CHAPTER)) {
                (None, Some(chapter)) => (1.0, Some(chapter)),
                (volume, _) => (0.0, volume),
            },
        };
        (first, second.unwrap_or(f64::MAX))
    };
    let (a_place, b_place) = (place(a), place(b));
    let by_place = a_place.0.total_cmp(&b_place.0).then(a_place.1.total_cmp(&b_place.1));
    by_place.then_with(|| natural(a.title(), b.title()))
}

/// What a series is worked out to be from its parts, which are in order.
pub(super) struct Derived {
    /// Said by the parts, unless something better does.
    pub said: Metadata,
    /// Counted.
    pub counted: Metadata,
    pub added: i64,
    pub opened: Option<i64>,
}

pub(super) fn derive(children: &[&Item]) -> Derived {
    let mut said = Metadata::new();
    let mut names: HashMap<&str, usize> = HashMap::new();
    children.iter().filter_map(|c| c.series_name.as_deref()).for_each(|n| *names.entry(n).or_default() += 1);
    let first_with = |name: &str| children.iter().position(|c| c.series_name.as_deref() == Some(name));
    // The spelling most of them use, and of several the first's.
    let name = names.iter().max_by_key(|(name, count)| (**count, std::cmp::Reverse(first_with(name))));
    said.extend(name.map(|(name, _)| (id::TITLE.into(), vec![(*name).to_owned()])));
    for property in [
        id::AUTHOR,
        id::ARTIST,
        id::TRANSLATOR,
        id::PUBLISHER,
        id::GENRE,
        id::LANGUAGE,
        id::AUDIO_LANGUAGE,
        id::SUBTITLE_LANGUAGE,
        id::RESOLUTION,
    ] {
        let values = children.iter().map(|c| c.value(property).texts()).find(|v| !v.is_empty());
        said.extend(values.map(|v| (property.into(), v.to_vec())));
    }
    // The first part's year, unless it's only when that episode aired.
    let dated = children.iter().find(|c| !matches!(c.source(id::YEAR), None | Some(Source::Online)));
    said.extend(dated.map(|c| (id::YEAR.into(), vec![Kind::Number.display(c.value(id::YEAR))])));

    let mut counted = Metadata::new();
    let mut count = |id: &str, n: f64| {
        if n > 0.0 {
            counted.insert(id.into(), vec![n.to_string()]);
        }
    };
    let finished = children.iter().filter(|c| has_status(c, FINISHED)).count();
    count(id::PARTS, children.len() as f64);
    count(id::PARTS_FINISHED, finished as f64);
    for property in [id::PAGES, id::DURATION, id::SIZE, id::FILES] {
        let numbers = children.iter().filter_map(|c| match c.value(property) {
            Value::Number(n) => Some(*n),
            _ => None,
        });
        count(property, numbers.sum());
    }
    let mut formats: Vec<String> = children.iter().flat_map(|c| c.value(id::FORMAT).texts()).cloned().collect();
    formats.sort();
    formats.dedup();
    counted.insert(id::FORMAT.into(), formats);
    let is_begun = finished > 0 || children.iter().any(|c| has_status(c, IN_PROGRESS));
    if is_begun {
        let status = if finished == children.len() { FINISHED } else { IN_PROGRESS };
        counted.insert(id::STATUS.into(), vec![status.to_owned()]);
    }
    Derived {
        said,
        counted,
        // A new episode makes the show new.
        added: children.iter().map(|c| c.added).max().unwrap_or(0),
        opened: children.iter().filter_map(|c| c.opened).max(),
    }
}
