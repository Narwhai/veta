//! The properties items have. Veta's own are listed here; the ones people make are rows in the
//! library. Both are found by id, so everything else treats them alike.

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::value::Kind;

/// What an item is, which decides the properties it's offered.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemType {
    Book,
    /// Anything else to read: a paper, an article, a manual.
    Document,
    Movie,
    /// A series of episodes.
    Show,
    /// One episode of a show.
    Episode,
    /// A comic or manga: a series of volumes, or one that's whole by itself.
    Comic,
    /// One volume, issue or chapter of a comic.
    Volume,
    /// Any other video: a recording, a lecture, a clip.
    Video,
    /// Songs that came out together. They're its files, and not items of their own.
    Album,
    /// A book that's read out, in as many files as it comes in.
    Audiobook,
    /// Any other sound: a loose song, a recording.
    Audio,
    /// A console game.
    Game,
    /// Someone the others name, or a group of them. They have no files.
    Person,
    /// Words someone marked in a book.
    Highlight,
}

impl ItemType {
    pub const ALL: [ItemType; 14] = [
        ItemType::Book,
        ItemType::Document,
        ItemType::Movie,
        ItemType::Show,
        ItemType::Episode,
        ItemType::Comic,
        ItemType::Volume,
        ItemType::Video,
        ItemType::Album,
        ItemType::Audiobook,
        ItemType::Audio,
        ItemType::Game,
        ItemType::Person,
        ItemType::Highlight,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ItemType::Book => "Book",
            ItemType::Document => "Document",
            ItemType::Movie => "Movie",
            ItemType::Show => "Show",
            ItemType::Episode => "Episode",
            ItemType::Comic => "Comic",
            ItemType::Volume => "Volume",
            ItemType::Video => "Video",
            ItemType::Album => "Album",
            ItemType::Audiobook => "Audiobook",
            ItemType::Audio => "Audio",
            ItemType::Game => "Game",
            ItemType::Person => "Person",
            ItemType::Highlight => "Highlight",
        }
    }

    /// Several of them.
    pub fn plural(self) -> &'static str {
        match self {
            ItemType::Book => "Books",
            ItemType::Document => "Documents",
            ItemType::Movie => "Movies",
            ItemType::Show => "Shows",
            ItemType::Episode => "Episodes",
            ItemType::Comic => "Comics",
            ItemType::Volume => "Volumes",
            ItemType::Video => "Videos",
            ItemType::Album => "Albums",
            ItemType::Audiobook => "Audiobooks",
            ItemType::Audio => "Audio",
            ItemType::Game => "Games",
            ItemType::Person => "People",
            ItemType::Highlight => "Highlights",
        }
    }

    /// As the library stores it.
    pub fn code(self) -> &'static str {
        match self {
            ItemType::Book => "book",
            ItemType::Document => "document",
            ItemType::Movie => "movie",
            ItemType::Show => "show",
            ItemType::Episode => "episode",
            ItemType::Comic => "comic",
            ItemType::Volume => "volume",
            ItemType::Video => "video",
            ItemType::Album => "album",
            ItemType::Audiobook => "audiobook",
            ItemType::Audio => "audio",
            ItemType::Game => "game",
            ItemType::Person => "person",
            ItemType::Highlight => "highlight",
        }
    }

    pub fn from_code(code: &str) -> Option<ItemType> {
        ItemType::ALL.into_iter().find(|t| t.code() == code)
    }

    /// What it's a part of, if it's a part.
    pub fn series(self) -> Option<ItemType> {
        match self {
            ItemType::Episode => Some(ItemType::Show),
            ItemType::Volume => Some(ItemType::Comic),
            _ => None,
        }
    }

    /// Whether it's listened to.
    pub fn is_heard(self) -> bool {
        matches!(self, ItemType::Album | ItemType::Audiobook | ItemType::Audio)
    }

    /// Whether its picture is as wide as it's high: a sleeve, a game's icon, a face. Or a few lines of
    /// text, which is what a highlight looks like.
    pub fn is_square(self) -> bool {
        self.is_heard() || matches!(self, ItemType::Game | ItemType::Person | ItemType::Highlight)
    }

    /// Whether it's watched, on a screen that's wide.
    pub fn is_watched(self) -> bool {
        matches!(self, ItemType::Movie | ItemType::Show | ItemType::Episode | ItemType::Video)
    }

    /// Whether its files are parts of it, one after another, and not copies.
    pub fn has_tracks(self) -> bool {
        matches!(self, ItemType::Album | ItemType::Audiobook)
    }

    /// Whether it's read.
    pub fn is_read(self) -> bool {
        matches!(self, ItemType::Book | ItemType::Document | ItemType::Comic | ItemType::Volume)
    }
}

/// A property's permanent id: a word for Veta's own ("title"), a UUID for the others. Saved
/// views and values refer to this, never to the name.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PropertyId(Arc<str>);

impl PropertyId {
    pub fn new(id: impl Into<Arc<str>>) -> PropertyId {
        PropertyId(id.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<&str> for PropertyId {
    fn from(id: &str) -> PropertyId {
        PropertyId::new(id)
    }
}

impl std::borrow::Borrow<str> for PropertyId {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for PropertyId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}", self.as_str())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// Read from files, and people can correct it.
    Builtin,
    /// Worked out by Veta (size, format), so there's nothing to edit.
    Computed,
    Custom,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Property {
    pub id: PropertyId,
    pub name: String,
    pub kind: Kind,
    pub origin: Origin,
    /// The types it's offered on. Empty means all of them.
    pub types: Vec<ItemType>,
}

/// What someone would do with a book or a film, offered before any is in use.
const STATUSES: [&str; 4] = ["Planned", "In progress", "Finished", "Dropped"];

impl Property {
    /// Values worth offering whether or not anything has them.
    pub fn suggestions(&self) -> &'static [&'static str] {
        match self.id.as_str() {
            id::STATUS => &STATUSES,
            id::COLOR => &crate::COLORS,
            _ => &[],
        }
    }

    /// Whether it's about one thing alone, so no two share a value: a title, an ISBN.
    pub fn is_own(&self) -> bool {
        const OWN: [&str; 14] = [
            id::NOTE,
            id::ALSO_KNOWN_AS,
            id::SERIAL,
            id::VERSION,
            id::TITLE,
            id::ENGLISH_TITLE,
            id::ORIGINAL_TITLE,
            id::DESCRIPTION,
            id::ISBN,
            id::IMDB,
            id::TMDB,
            id::SERIES_NUMBER,
            id::EPISODE,
            id::CHAPTER,
        ];
        OWN.contains(&self.id.as_str())
    }

    /// Whether its values are names that things share, so one can be renamed on all of them.
    pub fn has_names(&self) -> bool {
        // There are only so many colors.
        let is_free = !self.is_own() && self.id.as_str() != id::COLOR;
        matches!(self.kind, Kind::Text | Kind::List) && self.origin != Origin::Computed && is_free
    }

    pub fn applies_to(&self, t: ItemType) -> bool {
        // What's for everything is mostly for things.
        const OF_ALL: [&str; 4] = [id::TITLE, id::RATING, id::TYPE, id::ADDED];
        if self.types.is_empty() && self.origin != Origin::Custom {
            let is_said = OF_ALL.contains(&self.id.as_str());
            match t {
                ItemType::Person => return is_said || self.id.as_str() == id::DESCRIPTION,
                ItemType::Highlight => return is_said,
                _ => {}
            }
        }
        self.types.is_empty() || self.types.contains(&t)
    }

    /// Whether it can be changed on one. Who wrote what's highlighted is for its book to say.
    pub fn is_typed_on(&self, t: ItemType) -> bool {
        let is_the_books = t == ItemType::Highlight && self.id.as_str() == id::AUTHOR;
        self.origin != Origin::Computed && self.applies_to(t) && !is_the_books
    }
}

/// The ids of Veta's own properties, for code that reads or writes them.
pub mod id {
    pub const TITLE: &str = "title";
    pub const TYPE: &str = "type";
    pub const YEAR: &str = "year";
    pub const GENRE: &str = "genre";
    pub const LANGUAGE: &str = "language";
    pub const DESCRIPTION: &str = "description";
    pub const STATUS: &str = "status";
    pub const PROGRESS: &str = "progress";
    pub const RATING: &str = "rating";
    pub const ADDED: &str = "added";
    pub const FORMAT: &str = "format";
    pub const FOLDER: &str = "folder";
    pub const SIZE: &str = "size";
    pub const FILES: &str = "files";
    pub const SERIES: &str = "series";
    pub const SERIES_NUMBER: &str = "series_number";
    pub const AUTHOR: &str = "author";
    pub const TRANSLATOR: &str = "translator";
    pub const PUBLISHER: &str = "publisher";
    pub const PUBLISHED: &str = "published";
    pub const ISBN: &str = "isbn";
    pub const DIRECTOR: &str = "director";
    pub const ORIGINAL_TITLE: &str = "original_title";
    pub const ENGLISH_TITLE: &str = "english_title";
    pub const WRITER: &str = "writer";
    pub const CAST: &str = "cast";
    pub const CINEMATOGRAPHER: &str = "cinematographer";
    pub const COMPOSER: &str = "composer";
    pub const RELEASED: &str = "released";
    pub const COUNTRY: &str = "country";
    pub const STUDIO: &str = "studio";
    pub const MATCH: &str = "match";
    pub const OPENED: &str = "opened";
    pub const ARTIST: &str = "artist";
    pub const CREATOR: &str = "creator";
    pub const CHAPTER: &str = "chapter";
    pub const PAGES: &str = "pages";
    /// The year a book first came out, in whatever language that was.
    pub const FIRST_PUBLISHED: &str = "first_published";
    pub const SUBJECT: &str = "subject";
    pub const NARRATOR: &str = "narrator";
    /// Someone on a song of an album that isn't theirs.
    pub const GUEST: &str = "guest";
    pub const PRODUCER: &str = "producer";
    pub const LABEL: &str = "label";
    /// Album, EP, Single, Live, Compilation.
    pub const RELEASE_TYPE: &str = "release_type";
    pub const TRACKS: &str = "tracks";
    pub const PLATFORM: &str = "platform";
    pub const DEVELOPER: &str = "developer";
    /// Where a game was sold.
    pub const REGION: &str = "region";
    /// The code its maker gave it: BPEE, ULUS10308.
    pub const SERIAL: &str = "serial";
    pub const VERSION: &str = "version";
    /// What someone did: director, author, artist.
    pub const ROLE: &str = "role";
    /// How many things in the library name them.
    pub const WORKS: &str = "works";
    /// The types of those things.
    pub const APPEARS_IN: &str = "appears_in";
    pub const ALSO_KNOWN_AS: &str = "also_known_as";
    /// What someone wrote about words they marked.
    pub const NOTE: &str = "note";
    pub const COLOR: &str = "color";
    /// The title of the book a highlight is in.
    pub const BOOK: &str = "book";
    pub const CHAPTER_TITLE: &str = "chapter_title";
    /// How many highlights a book has.
    pub const HIGHLIGHTS: &str = "highlights";
    pub const BORN: &str = "born";
    pub const DIED: &str = "died";
    pub const BIRTHPLACE: &str = "birthplace";
    /// How many episodes or volumes a series has here.
    pub const PARTS: &str = "parts";
    pub const PARTS_FINISHED: &str = "parts_finished";
    pub const SEASON: &str = "season";
    pub const EPISODE: &str = "episode";
    pub const DURATION: &str = "duration";
    pub const RESOLUTION: &str = "resolution";
    pub const VIDEO_CODEC: &str = "video_codec";
    pub const AUDIO_LANGUAGE: &str = "audio_language";
    pub const SUBTITLE_LANGUAGE: &str = "subtitle_language";
    pub const CHAPTERS: &str = "chapters";
    pub const IMDB: &str = "imdb";
    pub const TMDB: &str = "tmdb";
}

fn builtins() -> Vec<Property> {
    use ItemType::{
        Album, Audio, Audiobook, Book, Comic, Document, Episode, Game, Highlight, Movie, Person, Show, Video, Volume,
    };
    use Kind::{Date, Duration, List, Notes, Number, Size, Text};
    use Origin::{Builtin, Computed};
    const SCREEN: &[ItemType] = &[Movie, Show, Episode, Video];
    const FILM: &[ItemType] = &[Movie, Show, Episode];
    const PAPER: &[ItemType] = &[Book, Document, Comic, Volume];
    const WRITTEN: &[ItemType] = &[Book, Document, Comic, Volume, Audiobook];
    const RELEASED: &[ItemType] = &[Movie, Show, Episode, Album, Audio, Game];
    const MADE: &[ItemType] = &[Movie, Show, Episode, Album];
    const TIMED: &[ItemType] = &[Movie, Show, Episode, Video, Album, Audiobook, Audio];
    // In the order pages and pickers list them: what it is, what someone thinks of it, then what
    // was measured.
    let table: [(&str, &str, Kind, Origin, &[ItemType]); 74] = [
        (id::TITLE, "Title", Text, Builtin, &[]),
        (id::ENGLISH_TITLE, "English title", Text, Builtin, FILM),
        (id::ORIGINAL_TITLE, "Original title", Text, Builtin, &[Book, Audiobook, Movie, Show, Episode, Comic]),
        (id::NOTE, "Note", Notes, Builtin, &[Highlight]),
        (id::COLOR, "Color", Text, Builtin, &[Highlight]),
        (id::BOOK, "Book", Text, Computed, &[Highlight]),
        (id::CHAPTER_TITLE, "Chapter title", Text, Computed, &[Highlight]),
        (id::AUTHOR, "Author", List, Builtin, &[Book, Document, Comic, Volume, Audiobook, Highlight]),
        (id::ARTIST, "Artist", List, Builtin, &[Comic, Volume, Album, Audio]),
        (id::GUEST, "Guest artist", List, Builtin, &[Album, Audio]),
        (id::NARRATOR, "Narrator", List, Builtin, &[Audiobook]),
        (id::TRANSLATOR, "Translator", List, Builtin, WRITTEN),
        (id::CREATOR, "Creator", List, Builtin, &[Show]),
        (id::DIRECTOR, "Director", List, Builtin, FILM),
        (id::WRITER, "Writer", List, Builtin, MADE),
        (id::CAST, "Cast", List, Builtin, FILM),
        (id::CINEMATOGRAPHER, "Cinematographer", List, Builtin, FILM),
        (id::COMPOSER, "Composer", List, Builtin, MADE),
        (id::PRODUCER, "Producer", List, Builtin, &[Album]),
        (id::SERIES, "Series", Text, Builtin, &[Book, Movie, Episode, Volume]),
        (id::SERIES_NUMBER, "Number in series", Number, Builtin, &[Book, Volume]),
        (id::CHAPTER, "Chapter", Number, Builtin, &[Volume]),
        (id::SEASON, "Season", Number, Builtin, &[Episode]),
        (id::EPISODE, "Episode", Number, Builtin, &[Episode]),
        (id::YEAR, "Year", Number, Builtin, &[]),
        (id::FIRST_PUBLISHED, "First published", Number, Builtin, &[Book, Audiobook]),
        (id::PUBLISHED, "Date published", Date, Builtin, WRITTEN),
        (id::RELEASED, "Release date", Date, Builtin, RELEASED),
        (id::PLATFORM, "Platform", Text, Builtin, &[Game]),
        (id::DEVELOPER, "Developer", List, Builtin, &[Game]),
        (id::PUBLISHER, "Publisher", Text, Builtin, &[Book, Document, Comic, Volume, Audiobook, Game]),
        (id::LABEL, "Label", List, Builtin, &[Album]),
        (id::RELEASE_TYPE, "Release type", List, Builtin, &[Album]),
        (id::GENRE, "Genre", List, Builtin, &[]),
        (id::SUBJECT, "Subject", List, Builtin, &[Book, Document, Audiobook]),
        (id::COUNTRY, "Country", List, Builtin, &[Movie, Show, Episode, Comic, Person]),
        (id::BORN, "Born", Date, Builtin, &[Person]),
        (id::DIED, "Died", Date, Builtin, &[Person]),
        (id::BIRTHPLACE, "Place of birth", Text, Builtin, &[Person]),
        (id::ALSO_KNOWN_AS, "Also known as", List, Builtin, &[Person]),
        (id::ROLE, "Role", List, Computed, &[Person]),
        (id::WORKS, "Works", Number, Computed, &[Person]),
        (id::APPEARS_IN, "Appears in", List, Computed, &[Person]),
        (id::LANGUAGE, "Language", List, Builtin, &[]),
        (id::STUDIO, "Studio", List, Builtin, FILM),
        (id::AUDIO_LANGUAGE, "Audio language", List, Builtin, SCREEN),
        (id::SUBTITLE_LANGUAGE, "Subtitle language", List, Builtin, SCREEN),
        (id::STATUS, "Status", Text, Builtin, &[]),
        (id::PROGRESS, "Progress %", Number, Builtin, &[]),
        (id::RATING, "Rating", Number, Builtin, &[]),
        (id::DESCRIPTION, "Description", Notes, Builtin, &[]),
        (id::ISBN, "ISBN", List, Builtin, WRITTEN),
        (id::REGION, "Region", List, Builtin, &[Game]),
        (id::VERSION, "Version", Text, Builtin, &[Game]),
        (id::SERIAL, "Game ID", Text, Builtin, &[Game]),
        (id::IMDB, "IMDb ID", Text, Builtin, FILM),
        (id::TMDB, "TMDB ID", Text, Computed, &[Movie, Show]),
        (id::MATCH, "Online match", Text, Computed, &[Book, Audiobook, Movie, Show, Comic]),
        (id::TYPE, "Type", Text, Computed, &[]),
        (id::PARTS, "Parts", Number, Computed, &[Show, Comic]),
        (id::PARTS_FINISHED, "Parts finished", Number, Computed, &[Show, Comic]),
        (id::PAGES, "Pages", Number, Computed, PAPER),
        (id::HIGHLIGHTS, "Highlight count", Number, Computed, &[Book, Document]),
        (id::TRACKS, "Tracks", Number, Computed, &[Album, Audiobook]),
        (id::DURATION, "Duration", Duration, Computed, TIMED),
        (id::RESOLUTION, "Resolution", Text, Computed, SCREEN),
        (id::VIDEO_CODEC, "Video codec", Text, Computed, SCREEN),
        (id::CHAPTERS, "Chapter count", Number, Computed, SCREEN),
        (id::FORMAT, "Format", List, Computed, &[]),
        (id::SIZE, "Size", Size, Computed, &[]),
        (id::FILES, "File count", Number, Computed, &[]),
        (id::FOLDER, "Folder", Text, Computed, &[]),
        (id::ADDED, "Date added", Date, Computed, &[]),
        (id::OPENED, "Last opened", Date, Computed, &[]),
    ];
    table
        .into_iter()
        .map(|(id, name, kind, origin, types)| Property {
            id: id.into(),
            name: name.to_owned(),
            kind,
            origin,
            types: types.to_vec(),
        })
        .collect()
}

/// Every property, Veta's own first.
#[derive(Clone, Debug)]
pub struct Catalog {
    properties: Vec<Property>,
    by_id: HashMap<PropertyId, usize>,
}

impl Catalog {
    pub fn new(custom: impl IntoIterator<Item = Property>) -> Catalog {
        let properties: Vec<Property> = builtins().into_iter().chain(custom).collect();
        let by_id = properties.iter().enumerate().map(|(i, p)| (p.id.clone(), i)).collect();
        Catalog { properties, by_id }
    }

    pub fn iter(&self) -> impl Iterator<Item = &Property> {
        self.properties.iter()
    }

    pub fn get(&self, id: &PropertyId) -> Option<&Property> {
        self.by_id.get(id).map(|&i| &self.properties[i])
    }

    /// By name, ignoring case, or by id.
    pub fn find(&self, name: &str) -> Option<&Property> {
        let key = crate::value::text_key(name);
        self.iter()
            .find(|p| crate::value::text_key(&p.name) == key)
            .or_else(|| self.by_id.get(name).map(|&i| &self.properties[i]))
    }

    /// What a view of `types` offers: the properties that apply to any of them, or every one
    /// when it lists all types.
    pub fn for_types<'a>(&'a self, types: &'a [ItemType]) -> impl Iterator<Item = &'a Property> {
        self.iter().filter(move |p| types.is_empty() || types.iter().any(|&t| p.applies_to(t)))
    }
}

impl Default for Catalog {
    fn default() -> Catalog {
        Catalog::new([])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn ids_and_names_are_unique() {
        let catalog = Catalog::default();
        let ids: HashSet<_> = catalog.iter().map(|p| &p.id).collect();
        let names: HashSet<_> = catalog.iter().map(|p| p.name.to_lowercase()).collect();
        assert_eq!((ids.len(), names.len()), (catalog.iter().count(), catalog.iter().count()));
    }

    #[test]
    fn a_view_of_several_types_offers_shared_and_specific_properties() {
        let catalog = Catalog::default();
        let offers = |types: &[ItemType], id: &str| catalog.for_types(types).any(|p| p.id.as_str() == id);
        assert!(offers(&[ItemType::Book], id::TITLE) && offers(&[ItemType::Book], id::AUTHOR));
        assert!(!offers(&[ItemType::Book], id::DIRECTOR));
        assert!(offers(&[ItemType::Book, ItemType::Movie], id::DIRECTOR));
        assert!(offers(&[], id::SEASON));
    }
}
