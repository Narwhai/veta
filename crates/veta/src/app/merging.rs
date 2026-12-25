//! Making one item of two, when a library has the same thing twice.

use std::time::Instant;

use rune::{TextEdit, Tx};
use veta_core::item::{Item, ItemId};
use veta_core::property::id;

use super::{App, Notice, Undo};

/// How many are listed. Typing gets to the rest.
const LISTED: usize = 8;

/// The other copy being looked for.
pub struct Merger {
    pub item: ItemId,
    pub input: TextEdit,
}

impl App {
    pub fn start_merging(&mut self, item: ItemId, tx: &mut Tx) {
        self.stop_finding();
        self.merger = Some(Merger { item, input: TextEdit::new("") });
        tx.focus("merge-search", true);
    }

    /// A field can outlive what it's in by one event, like the editor's.
    pub fn merger_input(&mut self) -> &mut TextEdit {
        self.merger.as_mut().map_or(&mut self.closed_input, |m| &mut m.input)
    }

    /// What an item can be made one with: whatever looks the same, or has the words typed.
    pub fn mergeable(&self, item: &Item) -> Vec<&Item> {
        let typed = self.merger.as_ref().map(|m| m.input.text.to_lowercase()).unwrap_or_default();
        let words: Vec<&str> = typed.split_whitespace().collect();
        if words.is_empty() {
            return self.library.look_alikes(item);
        }
        let has_words = |other: &&Item| {
            let names = [id::AUTHOR, id::DIRECTOR].iter().flat_map(|p| other.value(p).texts());
            let files = other.files.iter().filter_map(|f| f.path.file_name()).map(|n| n.to_string_lossy());
            let text = names.map(String::as_str).chain([other.title()]).collect::<Vec<_>>().join(" ");
            let text = format!("{text} {}", files.collect::<Vec<_>>().join(" ")).to_lowercase();
            words.iter().all(|w| text.contains(w))
        };
        let others = self.library.all().iter().filter(|other| self.library.could_merge(item, other));
        others.filter(has_words).take(LISTED).collect()
    }

    /// Puts another item's files with this one's, and offers to undo it.
    pub fn merge(&mut self, into: ItemId, from: ItemId) {
        if self.library.item(into).is_some_and(|i| i.person.is_some()) {
            return self.merge_people(into, from);
        }
        self.merger = None;
        self.close_editor();
        let Some(title) = self.library.item(from).map(|i| i.title().to_owned()) else { return };
        if let Some(merged) = self.keep(|l| l.merge(into, from)) {
            self.library_changed();
            let text = format!("“{title}” is now part of this. Its file is where it was.");
            self.notice = Some(Notice { text, undo: Some(Undo::Merge(Box::new(merged))), since: Instant::now() });
        }
    }
}
