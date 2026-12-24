//! What files say about themselves: their metadata, and what can be guessed from their names.

pub(crate) mod artwork;
mod epub;
pub(crate) mod language;
mod name;
mod video;

use std::path::Path;

use crate::item::Metadata;
use crate::property::{ItemType, id};

/// Raised whenever reading gives something new for the same file, so scans read them all again.
pub const VERSION: i64 = 1;

/// `.ts` is left out: far more of them are TypeScript than video.
const VIDEOS: [&str; 7] = ["mkv", "mp4", "m4v", "mov", "avi", "webm", "m2ts"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Epub,
    Video,
}

impl Format {
    /// What a file is, by its extension. `None` for the ones Veta doesn't keep.
    pub fn of(path: &Path) -> Option<Format> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        match ext.as_str() {
            "epub" => Some(Format::Epub),
            e if VIDEOS.contains(&e) => Some(Format::Video),
            _ => None,
        }
    }

    pub fn is_book(self) -> bool {
        self == Format::Epub
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Failure {
    /// This file can't be read. Trying again won't help until it changes.
    File(String),
    /// Something Veta needs isn't installed, so the file is worth another try.
    Tool(String),
}

/// Reads a file's own metadata. It never writes to the file.
pub fn read(path: &Path, format: Format) -> Result<Metadata, Failure> {
    match format {
        Format::Epub => epub::read(path),
        Format::Video => video::read(path),
    }
}

/// What a file is, what it says and what its name says, each only where it's to be trusted.
/// `reading` is what [`read`] gave, if it did.
pub fn describe(path: &Path, reading: Option<&Metadata>) -> (ItemType, Metadata, Metadata) {
    let format = Format::of(path).unwrap_or(Format::Video);
    let (mut item_type, name) = name::guess(path, format);
    let mut file = reading.cloned().unwrap_or_default();
    if !format.is_book() {
        // Someone wrote the year in the name, so its title was written with care too. Title tags
        // are mostly whatever the program that made the file put there.
        if name.contains_key(id::YEAR) {
            file.remove(id::TITLE);
            file.remove(id::YEAR);
        } else if item_type == ItemType::Video && file.contains_key(id::YEAR) {
            item_type = ItemType::Movie;
        }
    }
    (item_type, file, name)
}

/// Names one thing in every copy of it: an ISBN, or a title with whoever made it or its year.
/// Files that share one are the same item. Nothing here is a guess between similar titles.
pub fn identity(item_type: ItemType, file: &Metadata, name: &Metadata) -> Vec<String> {
    let get = |id: &str| file.get(id).or_else(|| name.get(id));
    let first = |id: &str| get(id).and_then(|v| v.first()).map(|s| letters(s)).filter(|s| !s.is_empty());
    let joined = |kind: &str, ids: &[&str]| -> Option<String> {
        let parts: Option<Vec<String>> = ids.iter().map(|id| first(id)).collect();
        Some(format!("{kind}:{}", parts?.join("|")))
    };
    let of_type = match item_type {
        ItemType::Book => joined("book", &[id::TITLE, id::AUTHOR]),
        ItemType::Movie => joined("movie", &[id::TITLE, id::YEAR]),
        ItemType::Episode => joined("episode", &[id::SERIES, id::SEASON, id::EPISODE]),
        ItemType::Video => None,
    };
    let isbns = get(id::ISBN).into_iter().flatten().map(|v| format!("isbn:{v}"));
    let ids = [id::IMDB, id::TMDB].into_iter().filter_map(|k| joined(k, &[k]));
    of_type.into_iter().chain(isbns).chain(ids).collect()
}

/// Letters and digits only, lowercased, so punctuation and spacing don't tell titles apart.
fn letters(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// Adds a value under `id`, skipping blanks and repeats.
fn push(meta: &mut Metadata, id: &str, value: impl Into<String>) {
    let value = value.into();
    let value = value.trim();
    if value.is_empty() {
        return;
    }
    let values = meta.entry(id.into()).or_default();
    if !values.iter().any(|v| v == value) {
        values.push(value.to_owned());
    }
}
