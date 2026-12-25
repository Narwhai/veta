//! Shows and comics: how their page splits them up, and marking what's finished.

use veta_core::item::{Item, ItemId};
use veta_core::property::{ItemType, id};
use veta_core::value::Value;

use super::App;
use super::home::FINISHED;

/// How many volumes one group has, when there are too many for one.
const IN_A_GROUP: usize = 60;

/// A season, or a run of volumes.
pub struct Group<'a> {
    pub number: usize,
    pub title: String,
    pub parts: Vec<&'a Item>,
}

impl App {
    /// A series' parts as its page groups them.
    pub fn groups<'a>(&'a self, series: &'a Item) -> Vec<Group<'a>> {
        let parts: Vec<&Item> = self.library.children(series).collect();
        if series.item_type != ItemType::Show {
            let several = parts.len() > IN_A_GROUP;
            let groups = parts.chunks(IN_A_GROUP).enumerate().map(|(number, run)| {
                let title = match (several, run.first().and_then(|i| i.label()), run.last().and_then(|i| i.label())) {
                    (true, Some(first), Some(last)) => format!("{first} – {last}"),
                    _ => "Volumes".to_owned(),
                };
                Group { number, title, parts: run.to_vec() }
            });
            return groups.collect();
        }
        let mut groups: Vec<Group> = Vec::new();
        for part in parts {
            let (number, title) = match part.value(id::SEASON) {
                Value::Number(n) if *n == 0.0 => (0, "Specials".to_owned()),
                Value::Number(n) => (*n as usize, format!("Season {n}")),
                _ => (1, "Episodes".to_owned()),
            };
            match groups.last_mut().filter(|g| g.number == number) {
                Some(group) => group.parts.push(part),
                None => groups.push(Group { number, title, parts: vec![part] }),
            }
        }
        groups
    }

    /// Whether a group shows what's in it: the one with what's next does, until it's folded.
    pub fn is_group_open(&self, series: &Item, group: &Group) -> bool {
        let has_next = match self.next_part {
            Some(next) => group.parts.iter().any(|i| i.id == next),
            None => self.library.children(series).next().is_some_and(|first| group.parts[0].id == first.id),
        };
        has_next != self.toggled_seasons.contains(&(series.id, group.number))
    }

    pub fn toggle_season(&mut self, series: ItemId, number: usize) {
        match self.toggled_seasons.iter().position(|t| *t == (series, number)) {
            Some(at) => drop(self.toggled_seasons.remove(at)),
            None => self.toggled_seasons.push((series, number)),
        }
    }

    /// Works out what's next in the series that's open, and whether there's another copy of it.
    pub(super) fn update_next(&mut self) {
        self.has_copies = self.open_item().is_some_and(|i| !self.library.look_alikes(i).is_empty());
        let next = self.open_item().filter(|i| i.is_series()).and_then(|i| self.library.next_in(i)).map(|i| i.id);
        self.next_part = next;
    }

    pub fn mark_finished(&mut self, items: &[ItemId], is_finished: bool) {
        self.set_status(items, is_finished.then_some(FINISHED));
    }

    /// Sets how far along things are, or clears it. Finishing a series finishes all of it.
    pub fn set_status(&mut self, items: &[ItemId], status: Option<&str>) {
        let property = id::STATUS.into();
        let values: Vec<String> = status.map(str::to_owned).into_iter().collect();
        let series = |s: &App| -> Vec<Item> {
            items.iter().filter_map(|i| s.library.item(*i)).filter(|i| i.is_series()).cloned().collect()
        };
        let series = series(self);
        self.keep(|l| {
            if status.is_none_or(|s| s == FINISHED) && !series.is_empty() {
                // Its own status would hide what its parts add up to.
                let own: Vec<ItemId> = series.iter().map(|i| i.id).collect();
                let inside: Vec<ItemId> = series.iter().flat_map(|i| i.children.clone()).collect();
                l.set_all(&own, &property, &[])?;
                return l.set_all(&inside, &property, &values);
            }
            l.set_all(items, &property, &values)
        });
        self.library_changed();
    }

    /// The types something can be changed to: what a file of its kind can be.
    pub fn types_for(&self, item: &Item) -> Vec<ItemType> {
        if item.is_series() {
            return Vec::new();
        }
        let has = |format: &str| item.value(id::FORMAT).texts().iter().any(|f| f == format);
        match item.item_type {
            _ if has("CBZ") => vec![ItemType::Comic, ItemType::Volume, ItemType::Book],
            _ if has("PDF") => vec![ItemType::Book, ItemType::Document, ItemType::Comic, ItemType::Volume],
            t if t.is_read() => vec![ItemType::Book, ItemType::Document],
            _ => vec![ItemType::Movie, ItemType::Episode, ItemType::Video],
        }
    }
}
