//! What files say about themselves: their metadata, and what can be guessed from their names.

pub(crate) mod artwork;
pub(crate) mod audio;
mod comic;
mod epub;
pub(crate) mod game;
pub(crate) mod language;
mod name;
mod pdf;
mod video;

use std::path::Path;

use crate::item::Metadata;
use crate::property::{ItemType, id};

/// Raised whenever reading gives something new for the same file, so scans read them all again.
pub const VERSION: i64 = 3;

/// `.ts` is left out: far more of them are TypeScript than video.
const VIDEOS: [&str; 7] = ["mkv", "mp4", "m4v", "mov", "avi", "webm", "m2ts"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Epub,
    Pdf,
    /// Pictures in a zip.
    Comic,
    Video,
    /// A song, or a part of an audiobook.
    Audio,
    /// For a console.
    Game,
}

impl Format {
    /// What a file is, by its extension, and for games by its folders too. `None` for the ones Veta
    /// doesn't keep.
    pub fn of(path: &Path) -> Option<Format> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        match ext.as_str() {
            "epub" => Some(Format::Epub),
            "pdf" => Some(Format::Pdf),
            "cbz" => Some(Format::Comic),
            e if VIDEOS.contains(&e) => Some(Format::Video),
            e if audio::EXTENSIONS.contains(&e) => Some(Format::Audio),
            _ => game::is_game(path).then_some(Format::Game),
        }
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
        Format::Pdf => pdf::read(path),
        Format::Comic => comic::read(path),
        Format::Video => video::read(path),
        Format::Audio => audio::read(path),
        Format::Game => game::read(path),
    }
}

/// What a file is, what it says and what its name says, each only where it's to be trusted.
/// `reading` is what [`read`] gave, if it did.
pub fn describe(path: &Path, reading: Option<&Metadata>) -> (ItemType, Metadata, Metadata) {
    // A disc is known by its folder, which may be the library's own and not in `path`.
    let is_game = reading.is_some_and(|r| r.contains_key(id::PLATFORM));
    let format = if is_game { Format::Game } else { Format::of(path).unwrap_or(Format::Video) };
    let mut file = reading.cloned().unwrap_or_default();
    if format == Format::Comic {
        let (guessed, name) = comic::guess(path);
        let is_part = [id::SERIES_NUMBER, id::CHAPTER].iter().any(|id| file.contains_key(*id));
        let is_part = is_part && file.contains_key(id::SERIES);
        return (if is_part { ItemType::Volume } else { guessed }, file, name);
    }
    if format == Format::Pdf {
        let written = file.get(id::TITLE).and_then(|t| pdf::uncapitalized(t.first()?, path));
        file.extend(written.map(|t| (id::TITLE.into(), vec![t])));
        return (pdf::item_type(&file), file, pdf::guess(path));
    }
    if format == Format::Game {
        let (file, name) = game::describe(path, file);
        return (ItemType::Game, file, name);
    }
    if format == Format::Audio {
        let item_type = audio::item_type(path, &file);
        let (file, name) = audio::describe(path, file, item_type);
        return (item_type, file, name);
    }
    let (mut item_type, name) = name::guess(path, format);
    if format == Format::Video {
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

/// The same for a file whose item is already something, which someone may have said it is.
pub fn describe_as(item_type: ItemType, path: &Path, reading: Option<&Metadata>) -> (Metadata, Metadata) {
    if Format::of(path) == Some(Format::Audio) {
        return audio::describe(path, reading.cloned().unwrap_or_default(), item_type);
    }
    let (_, file, name) = describe(path, reading);
    (file, name)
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
    let of_type =
        match item_type {
            ItemType::Book => joined("book", &[id::TITLE, id::AUTHOR]),
            ItemType::Document => joined("document", &[id::TITLE, id::AUTHOR]),
            ItemType::Movie => joined("movie", &[id::TITLE, id::YEAR]),
            // One without a season counts through all of them.
            ItemType::Episode => joined("episode", &[id::SERIES, id::SEASON, id::EPISODE])
                .or_else(|| joined("episode-of-all", &[id::SERIES, id::EPISODE])),
            ItemType::Comic => joined("comic", &[id::TITLE, id::YEAR]),
            ItemType::Volume => joined("volume", &[id::SERIES, id::SERIES_NUMBER])
                .or_else(|| joined("chapter", &[id::SERIES, id::CHAPTER])),
            ItemType::Album => joined("album", &[id::TITLE, id::ARTIST, id::YEAR])
                .or_else(|| joined("album", &[id::TITLE, id::ARTIST])),
            ItemType::Audiobook => {
                joined("audiobook", &[id::TITLE, id::AUTHOR]).or_else(|| joined("audiobook", &[id::TITLE]))
            }
            ItemType::Game => return game::identity(file, name),
            ItemType::Show | ItemType::Video | ItemType::Audio | ItemType::Person | ItemType::Highlight => None,
        };
    if item_type == ItemType::Album {
        // Every song names its album the same way, except for the few that don't. This finds those.
        return of_type.into_iter().chain(joined("release", &[audio::RELEASE])).collect();
    }
    let isbns = get(id::ISBN).into_iter().flatten().map(|v| format!("isbn:{v}"));
    let ids = [id::IMDB, id::TMDB].into_iter().filter_map(|k| joined(k, &[k]));
    of_type.into_iter().chain(isbns).chain(ids).collect()
}

/// The ISBN-13 in an identifier ("urn:isbn:…", "978-…", Verso's "a978…"), checked by its last digit. An ISBN-10 is
/// turned into the ISBN-13 for the same book.
fn isbn(identifier: &str) -> Option<String> {
    let lower = identifier.to_lowercase();
    let value =
        lower.rsplit(':').next()?.trim_start_matches(|c: char| c.is_alphabetic() || c.is_whitespace()).trim_end();
    if value.chars().any(|c| !(c.is_ascii_digit() || matches!(c, '-' | ' ' | 'x'))) {
        return None;
    }
    let digits: Vec<u32> = value.chars().filter_map(|c| if c == 'x' { Some(10) } else { c.to_digit(10) }).collect();
    let check = |twelve: &[u32]| {
        (10 - twelve.iter().enumerate().map(|(i, d)| if i % 2 == 0 { *d } else { d * 3 }).sum::<u32>() % 10) % 10
    };
    let thirteen = match digits.len() {
        13 if digits[..2] == [9, 7] && digits[12] == check(&digits[..12]) => digits,
        10 if digits.iter().enumerate().map(|(i, d)| d * (10 - i as u32)).sum::<u32>() % 11 == 0 => {
            let mut twelve = vec![9, 7, 8];
            twelve.extend(&digits[..9]);
            twelve.push(check(&twelve));
            twelve
        }
        _ => return None,
    };
    // An x is only a check digit in an ISBN-10, which the sums above don't all rule out.
    thirteen.iter().map(|&d| char::from_digit(d, 10)).collect()
}

/// The people in a list of names, each given name first: "Mano, M. Morris; Ciletti, Michael",
/// "A B, C D and E F", "Kitamura,Katie".
fn names(said: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let separate = said.replace(" and ", ";").replace(" & ", ";").replace(" with ", ";").replace(" . ", ". ");
    for piece in separate.split(';') {
        let is_year = |p: &str| p.chars().all(|c| c.is_ascii_digit() || "-–? ".contains(c));
        let is_suffix =
            |p: &str| ["jr", "jr.", "sr", "sr.", "ii", "iii", "phd", "ph.d."].contains(&p.to_lowercase().as_str());
        let is_company = |p: &str| ["inc", "inc.", "ltd", "ltd.", "llc"].contains(&p.to_lowercase().as_str());
        let parts: Vec<&str> =
            piece.split(',').map(str::trim).filter(|p| !p.is_empty() && !is_year(p) && !is_suffix(p)).collect();
        let is_full = |p: &str| p.split_whitespace().count() > 1;
        match parts[..] {
            [name, end] if is_company(end) => out.push(format!("{name}, {end}")),
            // "Lynch, David K."
            [last, first] if !is_full(last) => out.push(format!("{first} {last}")),
            _ => out.extend(parts.into_iter().map(str::to_owned)),
        }
    }
    for name in &mut out {
        // "hiromi kawakami". One word is how someone signs: "bell hooks" is the exception.
        if name.contains(' ') && !name.chars().any(char::is_uppercase) {
            let capital = |w: &str| {
                let mut chars = w.chars();
                chars.next().map(|c| c.to_uppercase().chain(chars).collect::<String>()).unwrap_or_default()
            };
            *name = name.split_whitespace().map(capital).collect::<Vec<_>>().join(" ");
        }
    }
    out
}

/// A description's text without its HTML. Blocks end their line.
pub(crate) fn plain_text(html: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    while let Some(open) = rest.find('<') {
        out.push_str(&rest[..open]);
        let Some(close) = rest[open..].find('>') else {
            rest = &rest[open..];
            break;
        };
        let tag = rest[open + 1..open + close].trim_start_matches('/').to_lowercase();
        let name: String = tag.chars().take_while(char::is_ascii_alphanumeric).collect();
        if matches!(name.as_str(), "p" | "br" | "div" | "li" | "h1" | "h2" | "h3" | "h4" | "blockquote" | "tr") {
            out.push('\n');
        }
        rest = &rest[open + close + 1..];
    }
    out.push_str(rest);
    let out = entities(&out);
    let lines = out.lines().map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|l| !l.is_empty());
    lines.collect::<Vec<_>>().join("\n")
}

/// Text with its HTML entities as what they stand for: "&#8212;", "&#x27;", "&amp;".
fn entities(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest.find(';').filter(|end| *end <= 9);
        let known = end.and_then(|end| {
            let name = &rest[1..end];
            let number = name.strip_prefix('#').and_then(|n| match n.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok(),
                None => n.parse().ok(),
            });
            let named = [("nbsp", ' '), ("lt", '<'), ("gt", '>'), ("quot", '"'), ("apos", '\''), ("amp", '&')];
            number.and_then(char::from_u32).or_else(|| named.iter().find(|(n, _)| *n == name).map(|(_, c)| *c))
        });
        match (end, known) {
            (Some(end), Some(c)) => {
                out.push(if c == '\u{a0}' { ' ' } else { c });
                rest = &rest[end + 1..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    // Some were read as Windows text before they were made entities.
    let mistaken =
        [("â€™", "’"), ("â€˜", "‘"), ("â€œ", "“"), ("â€\u{9d}", "”"), ("â€“", "–"), ("â€”", "—"), ("â€¦", "…")];
    mistaken.iter().fold(out, |text, (wrong, right)| text.replace(wrong, right))
}

/// Letters and digits only, lowercased, so punctuation and spacing don't tell titles apart.
pub(crate) fn letters(s: &str) -> String {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entities_are_read_whichever_way_they_are_written() {
        let text =
            "woman&#8212;Se-yeon&#x2019;s A&amp;B &nbsp;today&#226;&#8364;&#8482;s R&D; <b>&unknown;</b>\n&#10;\nEnd";
        assert_eq!(plain_text(text), "woman—Se-yeon’s A&B today’s R&D; &unknown;\nEnd");
    }

    #[test]
    fn names_are_written_one_way() {
        for (said, want) in [
            ("Kitamura,Katie", &["Katie Kitamura"][..]),
            ("Tchaikovsky, Adrian", &["Adrian Tchaikovsky"]),
            ("Sayaka Murata;", &["Sayaka Murata"]),
            ("hiromi kawakami", &["Hiromi Kawakami"]),
            ("Sam Bett and David Boyd", &["Sam Bett", "David Boyd"]),
            ("Alexander V . Pantsov", &["Alexander V. Pantsov"]),
            ("Plato", &["Plato"]),
            ("Workman Publishing, Inc.", &["Workman Publishing, Inc."]),
            ("Ursula K. Le Guin", &["Ursula K. Le Guin"]),
        ] {
            assert_eq!(names(said), want, "{said}");
        }
    }
}
