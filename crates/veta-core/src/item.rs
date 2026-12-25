//! An item: a book, a movie or an episode, whichever files it comes in.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::extract::audio;
use crate::online::{Film, Match, Service, Titles, Work, books};
use crate::property::{Catalog, ItemType, PropertyId, id};
use crate::scan::Fingerprint;
use crate::value::{Kind, PartialDate, Value, natural, text_key};

/// Values as stored, by property. What reading a file or its name gives.
pub type Metadata = BTreeMap<PropertyId, Vec<String>>;

/// Permanent and unique across libraries, so two of them can be merged.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ItemId(pub(crate) Uuid);

impl ItemId {
    pub(crate) fn new() -> ItemId {
        ItemId(Uuid::now_v7())
    }

    /// Reads an id written with `Display`.
    pub fn parse(s: &str) -> Option<ItemId> {
        Uuid::parse_str(s).ok().map(ItemId)
    }
}

impl std::fmt::Display for ItemId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct FileId(pub(crate) i64);

/// How far someone got in something.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub file: FileId,
    /// Seconds into that file, or how much of it has been read, from 0 to 1.
    pub at: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct File {
    pub id: FileId,
    pub path: PathBuf,
    /// What's in it, for finding its artwork.
    pub content: Fingerprint,
    pub size: u64,
    /// How long it is, for what's watched or heard.
    pub seconds: Option<f64>,
    /// Which part of an album or audiobook it is.
    pub track: Option<Track>,
    /// When a scan first didn't find it, in seconds since the Unix epoch. A file in a folder
    /// that can't be reached isn't missing.
    pub missing_since: Option<i64>,
}

/// A sound this long, in seconds, is something to come back to.
const LONG: f64 = 20.0 * 60.0;

/// Someone things in the library name.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Person {
    /// What they did for what, by the property that names them, as [`crate::PARTS`] has them.
    pub works: Vec<(&'static str, ItemId)>,
    /// Who knows them, and by which number.
    pub numbers: Vec<(Service, u64)>,
    /// For [`crate::online::Online::picture`].
    pub portrait: Option<String>,
    /// A web page about them.
    pub page: Option<String>,
    /// Names that were joined to theirs, each with the key that takes it away again.
    pub joined: Vec<(String, String)>,
}

/// A stretch of a book someone marked.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Highlight {
    pub book: ItemId,
    /// The copy it was marked in.
    pub file: FileId,
    /// How far through the book it starts, from 0 to 1.
    pub at: f64,
    /// What the reader finds it by.
    pub place: String,
    /// The words as they are in the book, whatever its title says now.
    pub text: String,
}

/// A song of an album, or a part of an audiobook.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
    pub disc: Option<u32>,
    pub number: Option<u32>,
    pub title: String,
    /// As its file has it: "A feat. B".
    pub artist: Option<String>,
}

impl Track {
    /// What a file says of itself, and its name where it doesn't.
    pub(crate) fn of(said: &Metadata, name: &Metadata) -> Option<Track> {
        let get = |id: &str| said.get(id).or_else(|| name.get(id)).and_then(|v| v.first()).cloned();
        Some(Track {
            disc: get(audio::DISC).and_then(|n| n.parse().ok()),
            number: get(audio::TRACK).and_then(|n| n.parse().ok()),
            title: get(audio::TRACK_TITLE)?,
            artist: get(audio::TRACK_ARTIST),
        })
    }
}

/// Where a value comes from, the most trusted first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    /// Someone typed it in Veta.
    Edit,
    /// From the film it was matched with.
    Online,
    /// The file's own metadata.
    File,
    /// Guessed from the file's name.
    Name,
    /// From the episodes or volumes in it.
    Parts,
    /// Worked out by Veta.
    Computed,
}

#[derive(Clone, Debug)]
pub struct Item {
    pub id: ItemId,
    pub item_type: ItemType,
    /// When its first file was put there, in seconds since the Unix epoch.
    pub added: i64,
    /// When it was last opened from here, in seconds since the Unix epoch.
    pub opened: Option<i64>,
    /// Where someone left it, if it isn't at the start.
    pub place: Option<Place>,
    pub files: Vec<File>,
    /// The series it's in.
    pub parent: Option<ItemId>,
    /// The episodes or volumes in it, in order. A series has these instead of files.
    pub children: Vec<ItemId>,
    /// What its file calls the series it's in, whatever that goes by now.
    pub(crate) series_name: Option<String>,
    /// A picture of an episode, by its path on TMDB.
    pub still: Option<String>,
    /// Which film or show it is.
    pub matched: Match,
    /// What there is to a person beside their properties.
    pub person: Option<Arc<Person>>,
    /// Where a highlight is.
    pub highlight: Option<Arc<Highlight>>,
    /// Properties edited on this item, in the order they were first set. An edit with no value
    /// hides what the file says.
    pub edited: Vec<PropertyId>,
    values: HashMap<PropertyId, (Source, Value)>,
    /// What the edited ones would be without the edit.
    unedited: HashMap<PropertyId, (Source, Value)>,
}

/// What an item is resolved from.
pub(crate) struct Parts {
    pub id: ItemId,
    pub item_type: ItemType,
    pub added: i64,
    pub opened: Option<i64>,
    pub place: Option<Place>,
    /// Each file with its own metadata and what its name says.
    pub files: Vec<(File, Metadata, Metadata)>,
    pub edits: Vec<(PropertyId, Vec<String>)>,
    pub matched: Match,
    /// Which title a film goes by.
    pub titles: Titles,
    pub parent: Option<ItemId>,
    /// What TMDB says about it, when it's an episode of a show there.
    pub episode: Option<Metadata>,
    /// What its parts say, when it's a series, and what's counted from them.
    pub said: Metadata,
    pub counted: Metadata,
}

impl Parts {
    pub fn new(id: ItemId, item_type: ItemType, added: i64) -> Parts {
        Parts {
            id,
            item_type,
            added,
            opened: None,
            place: None,
            files: Vec::new(),
            edits: Vec::new(),
            matched: Match::Unknown,
            titles: Titles::English,
            parent: None,
            episode: None,
            said: Metadata::new(),
            counted: Metadata::new(),
        }
    }

    /// A value before anything online has its say: typed, else from a file or its name.
    pub fn first(&self, id: &str) -> Option<&str> {
        let edited = self.edits.iter().find(|(p, _)| p.as_str() == id).map(|(_, v)| v);
        let said = || self.files.iter().find_map(|(_, said, _)| said.get(id));
        let named = || self.files.iter().find_map(|(_, _, name)| name.get(id));
        edited.or_else(said).or_else(named)?.first().map(String::as_str)
    }
}

impl Item {
    /// Takes each property from the first source that has it: an edit, the film it was
    /// matched with, a file, a file name.
    /// Files that are there come before missing ones.
    pub(crate) fn resolve(catalog: &Catalog, mut parts: Parts) -> Item {
        parts.files.sort_by_key(|(f, _, _)| (f.missing_since.is_some(), f.id));
        // Songs don't say what's on the others, so an album is what they say together.
        let together = parts.item_type.has_tracks().then(|| {
            parts.files.sort_by(|(a, _, _), (b, _, _)| in_order(a, b));
            let is_list = |id: &PropertyId| catalog.get(id).is_some_and(|p| p.kind == Kind::List);
            let all = |of: fn(&(File, Metadata, Metadata)) -> &Metadata| {
                parts.files.iter().map(of).fold(Metadata::new(), |mut all, meta| {
                    for (id, values) in meta {
                        let has = all.entry(id.clone()).or_default();
                        if has.is_empty() || is_list(id) {
                            let is_new = |v: &&String| !has.iter().any(|h| text_key(h) == text_key(v));
                            let new: Vec<String> = values.iter().filter(is_new).cloned().collect();
                            has.extend(new);
                        }
                    }
                    all
                })
            };
            let mut said = all(|(_, said, _)| said);
            // One song's length isn't the album's.
            said.remove(id::DURATION);
            (said, all(|(_, _, name)| name))
        });
        let files: Vec<File> = parts.files.iter().map(|(f, _, _)| f.clone()).collect();
        let computed = computed(&files, &parts);
        let film = parts.matched.film().cloned();
        let book = film.as_ref().filter(|f| f.work == Work::Book);
        // What a book's files say is about that very edition, so Open Library only fills it in.
        // Their genres are the exception: those are mostly a shop's codes.
        let numbers = parts.files.iter().flat_map(|(_, said, name)| [said.get(id::ISBN), name.get(id::ISBN)]);
        let isbns: Vec<String> = numbers.flatten().flatten().cloned().collect();
        let filling = book.map(|b| b.book(&isbns));
        let online = match book {
            Some(book) => {
                let said = |id: &str| parts.files.iter().find_map(|(_, said, _)| said.get(id));
                let mut out = Metadata::new();
                if let Some(title) = said(id::TITLE).and_then(|t| books::tidied(t.first()?, book)) {
                    out.insert(id::TITLE.into(), vec![title]);
                }
                let own = said(id::GENRE).map(|g| books::genres(g)).unwrap_or_default();
                let known = |genres: &Vec<String>| !genres.is_empty() && genres[..] != ["Fiction"];
                let genres = [&book.genres, &own].into_iter().find(|g| known(g)).unwrap_or(&book.genres);
                if !genres.is_empty() {
                    out.insert(id::GENRE.into(), genres.clone());
                }
                Some(out)
            }
            None => parts.episode.take().or_else(|| Some(film.as_ref()?.metadata(parts.titles))),
        };
        let (online, filling) = (online.iter(), filling.iter());
        let online = online.map(|meta| (Source::Online, meta));
        let filling = filling.map(|meta| (Source::Online, meta));
        let series_name = parts.item_type.series().and_then(|_| parts.first(id::SERIES)).map(str::to_owned);
        let apart = if together.is_some() { &[][..] } else { &parts.files[..] };
        let said = together.iter().map(|(said, _)| said).chain(apart.iter().map(|(_, said, _)| said));
        let named = together.iter().map(|(_, name)| name).chain(apart.iter().map(|(_, _, name)| name));
        let (said, named) = (said.map(|meta| (Source::File, meta)), named.map(|meta| (Source::Name, meta)));
        let mut values: HashMap<PropertyId, (Source, Value)> = HashMap::new();
        for (source, meta) in online.chain(said).chain(filling).chain(named).chain([
            (Source::Parts, &parts.said),
            (Source::Computed, &parts.counted),
            (Source::Computed, &computed),
        ]) {
            for (id, stored) in meta {
                let Some(property) = catalog.get(id).filter(|_| !values.contains_key(id)) else { continue };
                let value = property.kind.read(stored);
                if !value.is_none() {
                    values.insert(id.clone(), (source, value));
                }
            }
        }
        let mut unedited = HashMap::new();
        for (id, stored) in &parts.edits {
            let Some(property) = catalog.get(id) else { continue };
            // An edit counts even when it's empty: it hides what was there.
            if let Some(old) = values.insert(id.clone(), (Source::Edit, property.kind.read(stored))) {
                unedited.insert(id.clone(), old);
            }
        }
        // A book has a publication date and a movie a year; either answers for the other's.
        if let Some((source, Value::Date(d))) = values.get(id::PUBLISHED).cloned() {
            values.entry(id::YEAR.into()).or_insert((source, Value::Number(f64::from(d.year()))));
        }
        // One that says nothing of its year is at least from when it first came out, which can't be
        // after this one did.
        if let Some(first) = values.get(id::FIRST_PUBLISHED).cloned() {
            let year = values.entry(id::YEAR.into()).or_insert_with(|| first.clone()).clone();
            if let ((_, Value::Number(year)), (Source::Online, Value::Number(first))) = (year, first)
                && first > year
            {
                values.remove(id::FIRST_PUBLISHED);
            }
        }
        let edited = parts.edits.into_iter().map(|(id, _)| id).collect();
        Item {
            id: parts.id,
            item_type: parts.item_type,
            added: parts.added,
            opened: parts.opened,
            place: parts.place,
            files,
            matched: parts.matched,
            person: None,
            highlight: None,
            parent: parts.parent,
            children: Vec::new(),
            series_name,
            still: None,
            edited,
            values,
            unedited,
        }
    }

    /// The film it was matched with. One that hasn't been fetched yet has only its number.
    pub fn film(&self) -> Option<&Arc<Film>> {
        self.matched.film()
    }

    pub fn value(&self, id: &str) -> &Value {
        self.values.get(id).map_or(&Value::None, |(_, v)| v)
    }

    pub fn source(&self, id: &str) -> Option<Source> {
        self.values.get(id).map(|(s, _)| *s)
    }

    /// What an edited property goes back to without the edit, if anything.
    pub fn unedited(&self, id: &str) -> Option<(Source, &Value)> {
        self.unedited.get(id).map(|(s, v)| (*s, v))
    }

    /// Notes how many highlights are in it.
    pub(crate) fn count_highlights(&mut self, count: usize) {
        match count {
            0 => _ = self.values.remove(id::HIGHLIGHTS),
            n => _ = self.values.insert(id::HIGHLIGHTS.into(), (Source::Computed, Value::Number(n as f64))),
        }
    }

    /// Has an episode or a volume go by its series' title.
    pub(crate) fn name_series(&mut self, title: &str) {
        if !self.edited.iter().any(|p| p.as_str() == id::SERIES) {
            self.values.insert(id::SERIES.into(), (Source::Parts, Value::Text(title.to_owned())));
        }
    }

    /// Which part of its series it is: "S01E02", "Vol. 3", "Ch. 12".
    pub fn label(&self) -> Option<String> {
        let number = |id: &str| match self.value(id) {
            Value::Number(n) => Some(*n),
            _ => None,
        };
        match self.item_type {
            ItemType::Episode => {
                let episode = format!("E{:02}", number(id::EPISODE)?);
                Some(number(id::SEASON).map(|s| format!("S{s:02}")).unwrap_or_default() + &episode)
            }
            ItemType::Volume => {
                let volume = number(id::SERIES_NUMBER).map(|n| format!("Vol. {n}"));
                volume.or_else(|| number(id::CHAPTER).map(|n| format!("Ch. {n}")))
            }
            _ => None,
        }
    }

    /// The title of an episode or a volume, unless it's only its series' and a number.
    pub fn own_title(&self) -> Option<&str> {
        let title = self.title();
        let is_made_up = self.source(id::TITLE) == Some(Source::Name)
            && self.series_name.as_deref().is_some_and(|name| title.starts_with(name));
        (!is_made_up).then_some(title)
    }

    /// Whether it's made of episodes or volumes.
    pub fn is_series(&self) -> bool {
        !self.children.is_empty()
    }

    /// Its title, else its first file's name.
    pub fn title(&self) -> &str {
        match self.value(id::TITLE) {
            Value::Text(s) => s,
            _ => self.files.first().and_then(|f| f.path.file_stem()?.to_str()).unwrap_or("Untitled"),
        }
    }

    /// The songs of an album or the parts of an audiobook, in order and each once.
    pub fn tracks(&self) -> Vec<&File> {
        if self.item_type.has_tracks() { tracks(&self.files).collect() } else { Vec::new() }
    }

    /// What's played one after another: its songs or parts, or its only file.
    pub fn played(&self) -> Vec<&File> {
        played(self.item_type, &self.files).collect()
    }

    /// Whether someone goes on where they left it, as in a book, and not from the start.
    pub fn keeps_place(&self) -> bool {
        match self.item_type {
            ItemType::Audiobook => true,
            // A talk or a mix, but not a song.
            ItemType::Audio => self.main_file().and_then(|f| f.seconds).is_some_and(|s| s >= LONG),
            _ => false,
        }
    }

    /// How many seconds of all of it are behind a place, and how many there are.
    pub fn heard(&self, place: Place) -> Option<(f64, f64)> {
        heard(played(self.item_type, &self.files), place)
    }

    /// How much of it is behind someone, from 0 to 1.
    pub fn progress(&self) -> Option<f64> {
        progress(self.item_type, &self.files, self.place?)
    }

    /// The file to open and to take artwork from: the first that was there at the last scan.
    pub fn main_file(&self) -> Option<&File> {
        self.files.iter().find(|f| f.missing_since.is_none()).or(self.files.first())
    }

    /// Whether any of its files was there at the last scan.
    pub fn is_available(&self) -> bool {
        self.files.iter().any(|f| f.missing_since.is_none())
    }

    /// Whether every word (lowercased) appears in the title or in what one of `ids` shows. A film
    /// is found by its English and its original title, whichever it goes by.
    pub fn matches(&self, catalog: &Catalog, ids: &[PropertyId], words: &[String]) -> bool {
        if words.is_empty() {
            return true;
        }
        let film = self.film().into_iter().flat_map(|f| [f.title.to_lowercase(), f.original_title.to_lowercase()]);
        let fields: Vec<String> = std::iter::once(self.title().to_lowercase())
            .chain(film)
            .chain(
                ids.iter().filter_map(|id| Some(catalog.get(id)?.kind.display(self.value(id.as_str())).to_lowercase())),
            )
            .collect();
        words.iter().all(|w| fields.iter().any(|f| f.contains(w.as_str())))
    }

    /// Library order: by title, ignoring case and a leading article.
    pub(crate) fn library_order(&self, other: &Item) -> std::cmp::Ordering {
        natural(&title_key(self.title()), &title_key(other.title())).then_with(|| self.id.cmp(&other.id))
    }
}

fn title_key(title: &str) -> String {
    let key = text_key(title);
    ["the ", "a ", "an "].iter().find_map(|a| key.strip_prefix(a)).map(str::to_owned).unwrap_or(key)
}

/// How an album goes: by disc, by number, then by name. What says neither goes last.
fn in_order(a: &File, b: &File) -> std::cmp::Ordering {
    let place = |f: &File| {
        let track = f.track.as_ref();
        (track.and_then(|t| t.disc).unwrap_or(1), track.and_then(|t| t.number).unwrap_or(u32::MAX))
    };
    place(a).cmp(&place(b)).then_with(|| natural(&a.path.to_string_lossy(), &b.path.to_string_lossy()))
}

/// The files that are parts of a whole, without the second copies of any.
pub(crate) fn tracks(files: &[File]) -> impl Iterator<Item = &File> {
    let key = |f: &File| f.track.as_ref().map(|t| (t.disc.unwrap_or(1), t.number, text_key(&t.title)));
    let mut seen = HashSet::new();
    files.iter().filter(move |f| key(f).is_none_or(|k| seen.insert(k)))
}

fn played(item_type: ItemType, files: &[File]) -> Box<dyn Iterator<Item = &File> + '_> {
    if item_type.has_tracks() { Box::new(tracks(files)) } else { Box::new(files.iter().take(1)) }
}

/// Nothing when it isn't one of those files, or nobody knows how long one is.
fn heard<'a>(played: impl Iterator<Item = &'a File>, place: Place) -> Option<(f64, f64)> {
    let (mut behind, mut all) = (None, 0.0);
    for file in played {
        if file.id == place.file {
            behind = Some(all + place.at);
        }
        all += file.seconds?;
    }
    Some((behind?.min(all), all))
}

fn progress(item_type: ItemType, files: &[File], place: Place) -> Option<f64> {
    if item_type.is_read() {
        return Some(place.at.clamp(0.0, 1.0));
    }
    let (behind, all) = heard(played(item_type, files), place)?;
    (all > 0.0).then_some(behind / all)
}

fn computed(files: &[File], parts: &Parts) -> Metadata {
    let mut out = Metadata::new();
    let mut set = |id: &str, stored: Vec<String>| {
        if !stored.is_empty() {
            out.insert(id.into(), stored);
        }
    };
    set(id::TYPE, vec![parts.item_type.label().into()]);
    set(id::ADDED, vec![PartialDate::local(parts.added).to_string()]);
    if matches!(parts.item_type, ItemType::Person | ItemType::Highlight) {
        return out;
    }
    let mut formats: Vec<String> =
        files.iter().filter_map(|f| f.path.extension()?.to_str()).map(str::to_uppercase).collect();
    // A game that's a folder is known by one file in it.
    formats.iter_mut().filter(|f| *f == "SFO").for_each(|f| *f = "Folder".into());
    formats.sort();
    formats.dedup();
    let folder = files.first().and_then(|f| f.path.parent()?.to_str());
    set(id::OPENED, parts.opened.map(|at| PartialDate::local(at).to_string()).into_iter().collect());
    set(id::FORMAT, formats);
    set(id::FOLDER, folder.map(str::to_owned).into_iter().collect());
    set(id::SIZE, vec![files.iter().map(|f| f.size).sum::<u64>().to_string()]);
    set(id::FILES, vec![files.len().to_string()]);
    if parts.item_type.has_tracks() {
        set(id::TRACKS, vec![tracks(files).count().to_string()]);
        let seconds: f64 = tracks(files).filter_map(|f| f.seconds).sum();
        set(id::DURATION, (seconds > 0.0).then(|| seconds.to_string()).into_iter().collect());
    }
    let part = parts.place.and_then(|place| progress(parts.item_type, files, place));
    set(id::PROGRESS, part.map(|p| (100.0 * p).floor().to_string()).into_iter().collect());
    if Work::of(parts.item_type).is_some() {
        set(id::MATCH, vec![parts.matched.label().into()]);
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// An item with these values and one file named after its title.
    pub(crate) fn item(item_type: ItemType, values: &[(&str, &[&str])]) -> Item {
        let stored = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let meta: Metadata = values.iter().map(|(id, v)| ((*id).into(), stored(v))).collect();
        let file = File {
            id: FileId(1),
            path: "/m/file.epub".into(),
            content: Fingerprint([0; 32]),
            size: 10,
            seconds: None,
            track: None,
            missing_since: None,
        };
        let files = vec![(file, meta, Metadata::new())];
        let parts = Parts { files, ..Parts::new(ItemId::new(), item_type, 0) };
        Item::resolve(&Catalog::default(), parts)
    }

    #[test]
    fn an_edit_beats_the_file_which_beats_its_name() {
        let meta = |pairs: &[(&str, &str)]| -> Metadata {
            pairs.iter().map(|(id, v)| ((*id).into(), vec![v.to_string()])).collect()
        };
        let file = |n, missing_since| File {
            id: FileId(n),
            path: format!("/m/{n}.mkv").into(),
            content: Fingerprint([0; 32]),
            size: 5,
            seconds: None,
            track: None,
            missing_since,
        };
        let parts = Parts {
            files: vec![
                (file(1, Some(9)), meta(&[("title", "Gone"), ("resolution", "2160p")]), Metadata::new()),
                (
                    file(2, None),
                    meta(&[("title", "From the file"), ("genre", "Drama")]),
                    meta(&[("title", "x"), ("year", "1972")]),
                ),
            ],
            edits: vec![("title".into(), vec!["Mine".into()]), ("genre".into(), vec![])],
            ..Parts::new(ItemId::new(), ItemType::Movie, 0)
        };
        let item = Item::resolve(&Catalog::default(), parts);
        assert_eq!((item.title(), item.source("title")), ("Mine", Some(Source::Edit)));
        assert_eq!(
            (item.value("genre"), item.source("genre")),
            (&Value::None, Some(Source::Edit)),
            "hidden by an empty edit"
        );
        assert_eq!(item.unedited("genre"), Some((Source::File, &Value::List(vec!["Drama".into()]))));
        assert_eq!((item.unedited("year"), item.unedited("rating")), (None, None));
        assert_eq!((item.value("year"), item.source("year")), (&Value::Number(1972.0), Some(Source::Name)));
        assert_eq!(item.value("resolution"), &Value::Text("2160p".into()), "a missing file still fills gaps");
        assert_eq!(item.value("size"), &Value::Number(10.0));
        assert!(item.is_available());
    }

    #[test]
    fn a_book_gets_its_year_from_its_date() {
        let book = item(ItemType::Book, &[("title", &["Solenoid"]), ("published", &["2022-10"])]);
        assert_eq!(book.value("year"), &Value::Number(2022.0));
    }
}
