//! What online sources say about things in the library: films and shows, from TMDB, manga, from
//! MangaUpdates, and books, from Open Library.
//!
//! Looking something up sends its title, director, year and IMDb ID, so nothing here runs unless the app was told it
//! may. TMDB's terms let what it says be kept for six months, so it's fetched again before then
//! and thrown away after; see [`KEEP`].

pub(crate) mod books;
mod host;
mod manga;
mod matching;
mod shows;
mod tmdb;

use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use crate::item::{ItemId, Metadata};
use crate::property::{ItemType, id};

pub use books::OpenLibrary;
pub use manga::MangaUpdates;
pub use matching::name_key;
pub use shows::{Aired, Place, Season};
pub use tmdb::{Size, Tmdb};

/// Why a source didn't answer.
#[derive(Clone, Debug, PartialEq)]
pub enum Trouble {
    /// The key isn't accepted, so no other request will be either.
    Key(String),
    /// It can't be reached, or isn't well. Worth trying later.
    Away(String),
}

impl std::fmt::Display for Trouble {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (Trouble::Key(why) | Trouble::Away(why)) = self;
        f.write_str(why)
    }
}

impl std::error::Error for Trouble {}

const DAY: i64 = 86_400;
/// How long anything from TMDB is kept, in seconds.
pub const KEEP: i64 = 180 * DAY;
/// When it's fetched again, which leaves a month to be online in.
pub(crate) const REFRESH: i64 = 150 * DAY;
/// When a show is fetched again that has less than someone's own files do.
pub(crate) const BEHIND: i64 = 7 * DAY;
/// How long until something that wasn't found is looked for again: people add films every day.
pub(crate) const RETRY: i64 = 30 * DAY;

/// The sources that may be asked.
#[derive(Default)]
pub struct Online {
    pub tmdb: Option<Tmdb>,
    pub manga: Option<MangaUpdates>,
    pub books: Option<OpenLibrary>,
}

impl Online {
    /// Whether something of this type can be looked up.
    pub fn knows(&self, item_type: ItemType) -> bool {
        match Work::of(item_type) {
            Some(Work::Film | Work::Show) => self.tmdb.is_some(),
            Some(Work::Comic) => self.manga.is_some(),
            Some(Work::Book) => self.books.is_some(),
            None => false,
        }
    }

    /// Titles to choose from for what a person typed: one, one with its year, or a link to its page.
    pub fn find(&self, typed: &str, item_type: ItemType) -> Result<Vec<Film>, Trouble> {
        let found = match Work::of(item_type) {
            Some(Work::Comic) => self.manga.as_ref().map(|manga| manga.find(typed)),
            Some(Work::Book) => self.books.as_ref().map(|books| books.find(typed)),
            Some(Work::Film | Work::Show) => self.tmdb.as_ref().map(|tmdb| tmdb.find(typed, item_type)),
            None => None,
        };
        found.unwrap_or(Ok(Vec::new()))
    }

    /// Someone, by the number a service has for them. `None` when it has nobody, and `Ok(None)` inside
    /// when it's turned off.
    pub fn person(&self, service: Service, number: u64) -> Result<Option<Option<PersonDetails>>, Trouble> {
        let found = match service {
            Service::Tmdb => self.tmdb.as_ref().map(|tmdb| tmdb.person(number)),
            Service::OpenLibrary => self.books.as_ref().map(|books| books.person(number)),
            Service::MangaUpdates => None,
        };
        found.transpose()
    }

    /// A picture's bytes, or `None` when it's gone or its source is turned off.
    pub fn picture(&self, path: &str, size: Size) -> Result<Option<Option<Vec<u8>>>, Trouble> {
        let books = self.books.as_ref().filter(|books| books.has(path));
        let picture = match (path.contains("://"), books) {
            (true, Some(books)) => Some(books.picture(path)),
            (true, None) => self.manga.as_ref().map(|manga| manga.picture(path)),
            (false, _) => self.tmdb.as_ref().map(|tmdb| tmdb.picture(path, size)),
        };
        picture.transpose()
    }
}

/// What a [`Film`] is. Each is numbered apart.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Work {
    #[default]
    Film,
    Show,
    Comic,
    Book,
}

/// Who can be asked, each only once someone says so.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Service {
    Tmdb,
    MangaUpdates,
    OpenLibrary,
}

impl Service {
    pub const ALL: [Service; 3] = [Service::Tmdb, Service::MangaUpdates, Service::OpenLibrary];

    /// Who knows things of this type, if anyone does.
    pub fn of(item_type: ItemType) -> Option<Service> {
        Work::of(item_type).map(Work::service)
    }

    pub fn name(self) -> &'static str {
        match self {
            Service::Tmdb => "TMDB",
            Service::MangaUpdates => "MangaUpdates",
            Service::OpenLibrary => "Open Library",
        }
    }

    /// As the cache stores it.
    pub(crate) fn code(self) -> &'static str {
        match self {
            Service::Tmdb => "tmdb",
            Service::MangaUpdates => "mangaupdates",
            Service::OpenLibrary => "openlibrary",
        }
    }

    pub(crate) fn from_code(code: &str) -> Option<Service> {
        Service::ALL.into_iter().find(|s| s.code() == code)
    }

    /// The page about someone with this number.
    pub(crate) fn person_page(self, number: u64) -> String {
        match self {
            Service::Tmdb => format!("https://www.themoviedb.org/person/{number}"),
            Service::OpenLibrary => format!("https://openlibrary.org/authors/OL{number}A"),
            Service::MangaUpdates => format!("https://www.mangaupdates.com/authors.html?id={number}"),
        }
    }
}

/// What a service says about someone.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PersonDetails {
    pub name: String,
    /// Other names of theirs, and how others write them.
    pub also: Vec<String>,
    pub about: String,
    /// `YYYY-MM-DD`, or as much of it as is known.
    pub born: Option<String>,
    pub died: Option<String>,
    pub birthplace: Option<String>,
    pub country: Option<String>,
    /// For [`Online::picture`].
    pub picture: Option<String>,
    pub page: Option<String>,
}

impl PersonDetails {
    pub(crate) fn page(&self) -> Option<String> {
        self.page.clone()
    }

    /// As a person's values.
    pub(crate) fn metadata(&self) -> Metadata {
        let about = Some(self.about.clone()).filter(|a| !a.is_empty());
        let values = [
            (id::DESCRIPTION, about),
            (id::BORN, self.born.clone()),
            (id::DIED, self.died.clone()),
            (id::BIRTHPLACE, self.birthplace.clone()),
            (id::COUNTRY, self.country.clone()),
        ];
        values.into_iter().filter_map(|(id, value)| Some((id.into(), vec![value?]))).collect()
    }
}

impl Work {
    pub fn of(item_type: ItemType) -> Option<Work> {
        match item_type {
            ItemType::Movie => Some(Work::Film),
            ItemType::Show => Some(Work::Show),
            ItemType::Comic => Some(Work::Comic),
            ItemType::Book | ItemType::Audiobook => Some(Work::Book),
            _ => None,
        }
    }

    /// Who knows about it.
    pub fn service(self) -> Service {
        match self {
            Work::Film | Work::Show => Service::Tmdb,
            Work::Comic => Service::MangaUpdates,
            Work::Book => Service::OpenLibrary,
        }
    }

    pub fn source(self) -> &'static str {
        self.service().name()
    }

    /// As the cache stores it.
    pub(crate) fn code(self) -> &'static str {
        match self {
            Work::Film => "film",
            Work::Show => "show",
            Work::Comic => "comic",
            Work::Book => "book",
        }
    }
}

/// Asked for in the page's credits. TMDB's terms want these words, with its logo.
pub const NOTICE: &str = "This product uses the TMDB API but is not endorsed or certified by TMDB.";

/// Which of a film's titles it goes by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Titles {
    #[default]
    English,
    /// The original one, unless it's in another script than Latin.
    Latin,
    Original,
}

impl Titles {
    pub const ALL: [Titles; 3] = [Titles::English, Titles::Latin, Titles::Original];

    pub fn id(self) -> &'static str {
        match self {
            Titles::English => "english",
            Titles::Latin => "latin",
            Titles::Original => "original",
        }
    }
}

/// A film or a show as TMDB describes it, a comic as MangaUpdates does, or a book as Open Library
/// does. A book's number is its edition's, and it's `released` when the work first was.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Film {
    pub id: u64,
    #[serde(default)]
    pub work: Work,
    pub title: String,
    /// In its own language.
    pub original_title: String,
    /// `YYYY-MM-DD`.
    pub released: Option<String>,
    pub minutes: Option<u32>,
    pub overview: String,
    pub genres: Vec<String>,
    /// What a book is about.
    #[serde(default)]
    pub subjects: Vec<String>,
    #[serde(default)]
    pub edition: Option<Edition>,
    pub languages: Vec<String>,
    pub countries: Vec<String>,
    pub studios: Vec<String>,
    /// The series it's in ("Three Colors").
    pub collection: Option<String>,
    pub imdb: Option<String>,
    /// Its web page, when that can't be told from its number.
    #[serde(default)]
    pub page: Option<String>,
    /// How many volumes a comic has.
    #[serde(default)]
    pub volumes: Option<u32>,
    /// For [`Online::picture`]: a path on TMDB, or a whole address.
    pub poster: Option<String>,
    pub backdrop: Option<String>,
    pub credits: Vec<Credit>,
    /// Whether the credits were read with their pictures, which older ones weren't.
    #[serde(default)]
    pub has_faces: bool,
    /// A show's, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seasons: Vec<Season>,
}

/// One edition of a book. Only what someone has is worth anything about it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Edition {
    pub isbns: Vec<String>,
    pub publisher: Option<String>,
    /// As it's written: "May 26, 2020", "2019".
    pub published: Option<String>,
    pub pages: Option<u32>,
}

/// Someone's part in a film. The number is theirs across TMDB, so it tells namesakes apart.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Credit {
    pub person: u64,
    pub name: String,
    pub role: Role,
    /// Who an actor plays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub character: Option<String>,
    /// Their picture, by its path on TMDB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Of a show.
    Creator,
    Director,
    /// Of a book or a comic. Their numbers are Open Library's and MangaUpdates', not TMDB's.
    Author,
    Artist,
    Writer,
    Cinematographer,
    Composer,
    Editor,
    Cast,
}

/// How many of a film's actors a property lists. All that were kept are in [`Film::credits`].
const LISTED_CAST: usize = 12;

impl Film {
    pub fn year(&self) -> Option<u32> {
        self.released.as_deref()?.get(..4)?.parse().ok()
    }

    /// The people with a role, in their order, each once.
    pub fn people(&self, role: Role) -> impl Iterator<Item = &str> {
        let mut seen = Vec::new();
        self.credits.iter().filter(move |c| c.role == role).filter_map(move |c| {
            let is_new = !seen.contains(&c.person);
            seen.push(c.person);
            is_new.then_some(c.name.as_str())
        })
    }

    /// Whether it's from before pictures of people were kept.
    pub(crate) fn lacks_faces(&self) -> bool {
        self.work.service() == Service::Tmdb && !self.has_faces && !self.credits.is_empty()
    }

    /// Its web page.
    pub fn url(&self) -> String {
        let kind = if self.work == Work::Show { "tv" } else { "movie" };
        self.page.clone().unwrap_or_else(|| format!("https://www.themoviedb.org/{kind}/{}", self.id))
    }

    /// How many episodes or volumes there are of it, whether or not they're here. Specials don't
    /// count.
    pub fn total(&self) -> Option<u32> {
        let episodes = self.seasons.iter().filter(|s| s.number > 0).map(|s| s.count).sum();
        self.volumes.or(Some(episodes)).filter(|n| *n > 0)
    }

    /// The title it goes by.
    pub fn titled(&self, titles: Titles) -> &str {
        // Up to the last accented letter, and the ones Vietnamese adds.
        let is_latin = |c: char| !c.is_alphabetic() || matches!(c as u32, ..0x250 | 0x1E00..0x1F00);
        match titles {
            Titles::English => &self.title,
            Titles::Latin if !self.original_title.chars().all(is_latin) => &self.title,
            Titles::Latin | Titles::Original => &self.original_title,
        }
    }

    /// As a book's values, where its files leave something out. What's an edition's is only taken
    /// when that's the one someone has, by its ISBN.
    pub(crate) fn book(&self, isbns: &[String]) -> Metadata {
        let mut out = Metadata::new();
        let mut set = |id: &str, values: Vec<String>| {
            if !values.is_empty() {
                out.insert(id.into(), values);
            }
        };
        set(id::TITLE, vec![self.title.clone()]);
        if self.original_title != self.title {
            set(id::ORIGINAL_TITLE, vec![self.original_title.clone()]);
        }
        set(id::AUTHOR, self.people(Role::Author).map(str::to_owned).collect());
        set(id::FIRST_PUBLISHED, self.year().map(|y| y.to_string()).into_iter().collect());
        set(id::SUBJECT, self.subjects.clone());
        if !self.overview.is_empty() {
            set(id::DESCRIPTION, vec![self.overview.clone()]);
        }
        let own = self.edition.as_ref().filter(|e| e.isbns.iter().any(|n| isbns.contains(n)));
        if let Some(edition) = own {
            set(id::PUBLISHER, edition.publisher.clone().into_iter().collect());
            set(id::PAGES, edition.pages.filter(|n| *n > 0).map(|n| n.to_string()).into_iter().collect());
            let year = edition
                .published
                .as_deref()
                .and_then(|p| p.split(|c: char| !c.is_ascii_digit()).find(|w| w.len() == 4).map(str::to_owned));
            set(id::PUBLISHED, year.into_iter().collect());
        }
        out
    }

    /// As an item's values.
    pub(crate) fn metadata(&self, titles: Titles) -> Metadata {
        let mut out = Metadata::new();
        let mut set = |id: &str, values: Vec<String>| {
            let values: Vec<String> = values.into_iter().filter(|v| !v.trim().is_empty()).collect();
            if !values.is_empty() {
                out.insert(id.into(), values);
            }
        };
        let people = |role| self.people(role).map(str::to_owned).collect::<Vec<_>>();
        if self.work == Work::Comic {
            // Its main name there is in Latin letters whatever it's known as, and which of the
            // others is English isn't said. What its files call it is one of them.
            if titles == Titles::Original {
                set(id::TITLE, vec![self.original_title.clone()]);
            }
            set(id::ORIGINAL_TITLE, vec![self.original_title.clone()]);
            set(id::AUTHOR, people(Role::Author));
            set(id::ARTIST, people(Role::Artist));
            set(id::PUBLISHER, self.studios.clone());
            set(id::YEAR, self.year().map(|y| y.to_string()).into_iter().collect());
            set(id::GENRE, self.genres.clone());
            set(id::COUNTRY, self.countries.clone());
            set(id::DESCRIPTION, vec![self.overview.clone()]);
            return out;
        }
        set(id::TITLE, vec![self.titled(titles).to_owned()]);
        if self.original_title != self.title {
            set(id::ENGLISH_TITLE, vec![self.title.clone()]);
            set(id::ORIGINAL_TITLE, vec![self.original_title.clone()]);
        }
        set(id::CREATOR, people(Role::Creator));
        // A show can have dozens, for an episode or two each. A few made it together.
        let directors = people(Role::Director);
        if self.work != Work::Show || directors.len() <= 3 {
            set(id::DIRECTOR, directors);
        }
        set(id::WRITER, people(Role::Writer));
        set(id::CINEMATOGRAPHER, people(Role::Cinematographer));
        set(id::COMPOSER, people(Role::Composer));
        set(id::CAST, self.people(Role::Cast).take(LISTED_CAST).map(str::to_owned).collect());
        set(id::SERIES, self.collection.clone().into_iter().collect());
        set(id::YEAR, self.year().map(|y| y.to_string()).into_iter().collect());
        set(id::RELEASED, self.released.clone().into_iter().collect());
        set(id::GENRE, self.genres.clone());
        set(id::COUNTRY, self.countries.clone());
        set(id::LANGUAGE, self.languages.clone());
        set(id::STUDIO, self.studios.clone());
        set(id::DESCRIPTION, vec![self.overview.clone()]);
        set(id::IMDB, self.imdb.clone().into_iter().collect());
        set(id::TMDB, vec![self.id.to_string()]);
        out
    }
}

/// Which film an item is.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Match {
    /// Not looked up yet.
    #[default]
    Unknown,
    /// TMDB has nothing like it.
    NotFound,
    /// It could be one of these, the likeliest first. A person has to say.
    Unsure(Vec<Arc<Film>>),
    Film {
        /// Only its number when it has yet to be fetched.
        film: Arc<Film>,
        /// By a person, so it's never changed without one.
        chosen: bool,
    },
    /// A person said it's none of them, so it isn't looked up.
    Refused,
}

impl Match {
    /// As views filter and group by it.
    pub fn label(&self) -> &'static str {
        match self {
            Match::Unknown => "Not looked up",
            Match::NotFound => "Not found",
            Match::Unsure(_) => "To check",
            Match::Film { .. } => "Matched",
            Match::Refused => "Left out",
        }
    }

    pub fn film(&self) -> Option<&Arc<Film>> {
        match self {
            Match::Film { film, .. } => Some(film),
            _ => None,
        }
    }
}

/// An item to look up, and what's known to find it by.
#[derive(Clone, Debug, PartialEq)]
pub struct Lookup {
    pub item: ItemId,
    /// A movie, a show or a comic.
    pub kind: ItemType,
    pub title: String,
    pub year: Option<u32>,
    /// How long it could be, in minutes: each file on its own, and all of them as its parts. A
    /// show's are its episodes', in their order.
    pub lengths: Vec<f64>,
    /// Or authors.
    pub directors: Vec<String>,
    /// Its files' names and the folders they're in, which often say who made it.
    pub places: Vec<String>,
    pub imdb: Option<String>,
    /// What it is there, when that's known and only needs fetching.
    pub known: Option<u64>,
    /// A show's episodes that are here.
    pub episodes: Vec<Place>,
    /// The highest volume of a comic that's here.
    pub last_volume: Option<u32>,
    /// A book's.
    pub isbns: Vec<String>,
}

impl Lookup {
    pub(crate) fn empty(item: ItemId, kind: ItemType) -> Lookup {
        Lookup {
            item,
            kind,
            title: String::new(),
            year: None,
            lengths: Vec::new(),
            directors: Vec::new(),
            places: Vec::new(),
            imdb: None,
            known: None,
            episodes: Vec::new(),
            last_volume: None,
            isbns: Vec::new(),
        }
    }

    /// What the answer depends on. Once this changes, it's worth asking again.
    pub(crate) fn asked(&self) -> String {
        let year = self.year.map(|y| y.to_string()).unwrap_or_default();
        let imdb = self.imdb.clone().unwrap_or_default();
        let known = self.known.map(|id| id.to_string()).unwrap_or_default();
        // Better matching finds more, so that's a new question too.
        [
            matching::VERSION.to_string(),
            self.title.clone(),
            year,
            self.directors.join(","),
            self.isbns.join(","),
            imdb,
            known,
        ]
        .join("|")
    }
}

/// Looks an item up. `Err` means its source couldn't be asked, not that there's nothing.
pub fn look_up(online: &Online, item: &Lookup) -> Result<Answer, Trouble> {
    match (Work::of(item.kind), &online.tmdb, &online.manga) {
        (Some(Work::Film), Some(tmdb), _) => matching::look_up(tmdb, item),
        (Some(Work::Show), Some(tmdb), _) => shows::look_up(tmdb, item),
        (Some(Work::Comic), _, Some(manga)) => manga::look_up(manga, item),
        // Books are looked up many at once.
        _ => Err(Trouble::Away("Looking this up is turned off.".into())),
    }
}

/// How many films are looked up at once. TMDB answers in a tenth of a second or so, and [`Tmdb`]
/// keeps them all to its pace. MangaUpdates' pace leaves nothing to do at once.
const WORKERS: usize = 4;
/// How many may fail before it's the source that's at fault and not what was asked.
const FAILURES: usize = 3;

/// Looks up many items, saying what came of each until `heard` says to stop. Ones whose source is
/// turned off are left out. `Err` is why it gave up on a source. One that fails by itself is only
/// left out.
pub fn look_up_all(
    online: &Online,
    items: Vec<Lookup>,
    heard: impl Fn(Lookup, Answer) -> bool + Sync,
) -> Result<(), Trouble> {
    let known: Vec<Lookup> = items.into_iter().filter(|i| online.knows(i.kind)).collect();
    let (books, others): (Vec<Lookup>, Vec<Lookup>) =
        known.into_iter().partition(|i| Work::of(i.kind) == Some(Work::Book));
    let (comics, films): (Vec<Lookup>, Vec<Lookup>) = others.into_iter().partition(|i| i.kind == ItemType::Comic);
    // One that's away doesn't keep the others from going on.
    let ended = std::thread::scope(|scope| {
        let comics = scope.spawn(|| look_up_with(1, online, comics, &heard));
        let books = scope.spawn(|| match &online.books {
            Some(library) if !books.is_empty() => books::look_up_all(library, books, &heard),
            _ => Ok(()),
        });
        let films = look_up_with(WORKERS, online, films, &heard);
        [films, comics.join().unwrap_or(Ok(())), books.join().unwrap_or(Ok(()))]
    });
    ended.into_iter().collect()
}

fn look_up_with(
    workers: usize,
    online: &Online,
    items: Vec<Lookup>,
    heard: &(impl Fn(Lookup, Answer) -> bool + Sync),
) -> Result<(), Trouble> {
    let items = Mutex::new(items.into_iter());
    let next = || items.lock().unwrap_or_else(|e| e.into_inner()).next();
    // The others stop too, once they're done with theirs.
    let stop = || while next().is_some() {};
    let failed: Mutex<Vec<Trouble>> = Mutex::default();
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                while let Some(item) = next() {
                    match look_up(online, &item) {
                        Ok(answer) => {
                            if !heard(item, answer) {
                                stop();
                            }
                        }
                        Err(trouble) => {
                            let mut failed = failed.lock().unwrap_or_else(|e| e.into_inner());
                            let is_key = matches!(trouble, Trouble::Key(_));
                            failed.push(trouble);
                            if is_key || failed.len() >= FAILURES {
                                stop();
                            }
                        }
                    }
                }
            });
        }
    });
    let failed = failed.into_inner().unwrap_or_else(|e| e.into_inner());
    let is_key = |t: &&Trouble| matches!(t, Trouble::Key(_));
    let why = failed.iter().find(is_key).or(failed.last().filter(|_| failed.len() >= FAILURES));
    why.map_or(Ok(()), |t| Err(t.clone()))
}

/// What came of looking an item up.
#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    /// Its title, year and whatever else is known agree with this film and no other.
    Sure(Box<Film>),
    /// It could be one of these, the likeliest first. A person has to say.
    Unsure(Vec<Film>),
    Nothing,
}

#[cfg(test)]
mod tests {
    use super::tmdb::tests::{Server, film_json};
    use super::*;

    #[test]
    fn a_film_goes_by_the_title_someone_wants() {
        let film = |title: &str, original: &str| Film {
            title: title.into(),
            original_title: original.into(),
            ..Film::default()
        };
        for (title, original, latin) in [
            ("Indian Summer", "La prima notte di quiete", "La prima notte di quiete"),
            ("The Scent of Green Papaya", "Mùi đu đủ xanh", "Mùi đu đủ xanh"),
            ("Yi Yi", "一一", "Yi Yi"),
            ("The Touch", "Прикосновение", "The Touch"),
            ("8½", "8½", "8½"),
        ] {
            let film = film(title, original);
            assert_eq!(Titles::ALL.map(|t| film.titled(t)), [title, latin, original]);
        }
    }

    #[test]
    fn one_that_fails_is_left_out_and_a_bad_key_stops_the_rest() {
        let item = |id| Lookup {
            title: format!("Film {id}"),
            known: Some(id),
            ..Lookup::empty(ItemId::new(), ItemType::Movie)
        };
        let film = |id| film_json(id, "Film", "Film", "1985-01-30", 100, "Someone");
        let server = Server::start(vec![
            ("/movie/11", 200, film(11)),
            ("/movie/12", 400, "{}".into()),
            ("/movie/13", 200, film(13)),
            ("/movie/14", 401, "{}".into()),
        ]);
        let online = Online { tmdb: Some(server.client("k")), manga: None, books: None };
        let answered = |ids: &[u64]| {
            let heard = Mutex::new(Vec::new());
            let ended = look_up_all(&online, ids.iter().copied().map(item).collect(), |lookup, _| {
                heard.lock().unwrap().push(lookup.known.unwrap());
                true
            });
            let mut heard = heard.into_inner().unwrap();
            heard.sort();
            (heard, ended)
        };
        assert_eq!(answered(&[11, 12, 13]), (vec![11, 13], Ok(())));
        assert!(matches!(answered(&[14, 14, 14, 14]).1, Err(Trouble::Key(_))));
        assert!(matches!(answered(&[12, 12, 12]).1, Err(Trouble::Away(_))));
    }
}
