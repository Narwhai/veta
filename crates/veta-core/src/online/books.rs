//! Open Library (<https://openlibrary.org/developers/api>), for books. It needs no key. It asks not
//! to be sent hundreds of requests for one book each, so many are asked about at once: by ISBN,
//! then by title and author, then by title alone.

use std::time::Duration;

use serde_json::Value as Json;

use super::host::Host;
use super::matching::{Alike, alike, key, same_person};
use super::tmdb::text;
use super::{Answer, Credit, Edition, Film, Lookup, PersonDetails, Role, Service, Trouble, Work};
use crate::extract::plain_text;
use crate::value::text_key;

const API: &str = "https://openlibrary.org";
const COVERS: &str = "https://covers.openlibrary.org/b/id/";
/// It allows one a second, and three to apps that give an address to write to.
const PACE: Duration = Duration::from_millis(1000);
/// How many books one request asks about.
const BY_NUMBER: usize = 25;
const BY_TITLE: usize = 10;
const BY_TITLE_ALONE: usize = 5;
const OFFERED: usize = 10;
/// What's asked for: about the work, and about its edition that fits the question best.
const FIELDS: &str = "key,title,subtitle,author_name,author_key,author_alternative_name,first_publish_year,edition_count,subject,description,cover_i,\
    editions,editions.key,editions.title,editions.subtitle,editions.isbn,editions.publisher,editions.publish_date,\
    editions.number_of_pages,editions.cover_i,editions.language";

pub struct OpenLibrary {
    host: Host,
    api: String,
    covers: String,
}

/// A work in the answer, with its edition.
struct Found {
    film: Film,
    titles: Vec<String>,
    /// Its authors, by all the names they go by: an author from Japan is listed in Japanese.
    names: Vec<String>,
    editions: u64,
}

impl Default for OpenLibrary {
    fn default() -> OpenLibrary {
        OpenLibrary { host: Host::new("Open Library", PACE), api: API.into(), covers: COVERS.into() }
    }
}

impl OpenLibrary {
    /// One at another address, for a stand-in in tests.
    pub fn at(address: &str) -> OpenLibrary {
        let host = Host::new("Open Library", Duration::ZERO);
        OpenLibrary { host, api: address.to_owned(), covers: format!("{address}/b/id/") }
    }

    fn search(&self, query: &str, limit: usize) -> Result<Vec<Found>, Trouble> {
        let (url, limit) = (format!("{}/search.json", self.api), limit.to_string());
        let send = |a: &ureq::Agent| {
            a.get(&url).query("q", query).query("fields", FIELDS).query("limit", &limit).query("lang", "en").call()
        };
        let Some(answer) = self.host.ask(send)? else { return Ok(Vec::new()) };
        Ok(answer["docs"].as_array().into_iter().flatten().filter_map(|doc| self.read(doc)).collect())
    }

    fn read(&self, doc: &Json) -> Option<Found> {
        let edition = &doc["editions"]["docs"][0];
        let number =
            |key: &Json| key.as_str()?.rsplit('/').next()?.trim_matches(|c: char| !c.is_ascii_digit()).parse().ok();
        let list = |v: &Json| v.as_array().into_iter().flatten().filter_map(text).collect::<Vec<String>>();
        let whole = |v: &Json| {
            let title = text(&v["title"])?;
            Some(text(&v["subtitle"]).map_or(title.clone(), |sub| format!("{title}: {sub}")))
        };
        let work_title = text(&doc["title"])?;
        let title = text(&edition["title"]).unwrap_or_else(|| work_title.clone());
        // A work goes by its first title, which for a translation is another altogether.
        let is_other = alike(&key(&title), &key(&work_title)) == Alike::Different;
        let keys = list(&doc["author_key"]);
        let mut names = list(&doc["author_name"]);
        let mut credits: Vec<Credit> = Vec::new();
        for (listed, author) in names.iter().zip(keys) {
            let person = author.trim_matches(|c: char| !c.is_ascii_digit()).parse().unwrap_or(0);
            // "Abraham Silberschatz; Greg Gagne; Peter B. Galvin".
            for name in listed.split(';').map(str::trim) {
                if credits.iter().all(|c| text_key(&c.name) != text_key(name)) {
                    credits.push(Credit {
                        person,
                        name: name.to_owned(),
                        role: Role::Author,
                        character: None,
                        picture: None,
                    });
                }
            }
        }
        names.extend(credits.iter().map(|c| c.name.clone()));
        names.extend(list(&doc["author_alternative_name"]));
        let cover = edition["cover_i"].as_i64().or(doc["cover_i"].as_i64()).filter(|n| *n > 0);
        let subjects = list(&doc["subject"]);
        let film = Film {
            id: number(&edition["key"])?,
            work: Work::Book,
            original_title: if is_other { work_title.clone() } else { title.clone() },
            released: doc["first_publish_year"].as_u64().map(|y| format!("{y:04}")),
            overview: described(doc["description"].as_str().unwrap_or_default(), &list(&edition["language"])),
            genres: genres(&subjects),
            subjects: worthwhile(&subjects),
            poster: cover.map(|n| format!("{}{n}-L.jpg", self.covers)),
            page: text(&doc["key"]).map(|key| format!("{API}{key}")),
            credits,
            edition: Some(Edition {
                isbns: list(&edition["isbn"]),
                publisher: list(&edition["publisher"]).into_iter().next(),
                published: list(&edition["publish_date"]).into_iter().next(),
                pages: edition["number_of_pages"].as_u64().and_then(|n| n.try_into().ok()),
            }),
            title: title.clone(),
            ..Film::default()
        };
        let titles = [Some(title), whole(edition), Some(work_title), whole(doc)].into_iter().flatten().collect();
        Some(Found { film, titles, names, editions: doc["edition_count"].as_u64().unwrap_or(1) })
    }

    /// Books to choose from for what a person typed: a title, an author, an ISBN, or a link.
    pub(super) fn find(&self, typed: &str) -> Result<Vec<Film>, Trouble> {
        let typed = typed.trim();
        let linked = typed.split(['/', '?', ' ']).find(|w| w.starts_with("OL") && w.ends_with(['M', 'W']));
        let digits: String = typed.chars().filter(|c| c.is_ascii_digit() || *c == 'X').collect();
        let is_number =
            matches!(digits.len(), 10 | 13) && typed.chars().all(|c| c.is_ascii_digit() || "X- ".contains(c));
        let query = match linked {
            Some(key) if key.ends_with('M') => format!("edition_key:{key}"),
            Some(key) => format!("key:\"/works/{key}\""),
            None if is_number => format!("isbn:{digits}"),
            None => plain(typed),
        };
        Ok(self.search(&query, OFFERED)?.into_iter().map(|found| found.film).collect())
    }

    /// An author by their number.
    pub(super) fn person(&self, number: u64) -> Result<Option<PersonDetails>, Trouble> {
        let url = format!("{}/authors/OL{number}A.json", self.api);
        let Some(json) = self.host.ask(|a: &ureq::Agent| a.get(&url).call())? else { return Ok(None) };
        let about = text(&json["bio"]).or_else(|| text(&json["bio"]["value"])).unwrap_or_default();
        let photo = json["photos"].as_array().into_iter().flatten().filter_map(Json::as_i64).find(|n| *n > 0);
        Ok(Some(PersonDetails {
            name: text(&json["name"]).unwrap_or_default(),
            also: json["alternate_names"].as_array().into_iter().flatten().filter_map(text).collect(),
            about: described(&about, &[]),
            born: text(&json["birth_date"]).and_then(|d| written_date(&d)),
            died: text(&json["death_date"]).and_then(|d| written_date(&d)),
            country: None,
            birthplace: None,
            picture: photo.map(|n| format!("{}{n}-L.jpg", self.covers.replace("/b/id/", "/a/id/"))),
            page: Some(Service::OpenLibrary.person_page(number)),
        }))
    }

    /// A cover by its whole address, which has to be one of theirs.
    pub(super) fn picture(&self, url: &str) -> Result<Option<Vec<u8>>, Trouble> {
        if self.has(url) { self.host.picture(url) } else { Ok(None) }
    }

    pub(super) fn has(&self, url: &str) -> bool {
        url.starts_with(&self.covers) || url.starts_with(&self.covers.replace("/b/id/", "/a/id/"))
    }
}

/// Looks up many books, saying what came of each until `heard` says to stop.
pub(super) fn look_up_all(
    books: &OpenLibrary,
    items: Vec<Lookup>,
    heard: &impl Fn(Lookup, Answer) -> bool,
) -> Result<(), Trouble> {
    let mut left = items;
    // One that's known is only fetched again. One Open Library has dropped is looked for anew.
    let (known, new): (Vec<Lookup>, Vec<Lookup>) = left.into_iter().partition(|i| i.known.is_some());
    left = new;
    for some in known.chunks(BY_NUMBER) {
        let keys: Vec<String> = some.iter().filter_map(|i| Some(format!("OL{}M", i.known?))).collect();
        let found = books.search(&format!("edition_key:({})", keys.join(" OR ")), some.len() * 2)?;
        for item in some {
            match found.iter().find(|f| Some(f.film.id) == item.known) {
                Some(f) if !heard(item.clone(), Answer::Sure(Box::new(f.film.clone()))) => return Ok(()),
                Some(_) => {}
                None => left.push(item.clone()),
            }
        }
    }
    // By ISBN, which settles it.
    let (numbered, mut rest): (Vec<Lookup>, Vec<Lookup>) = left.into_iter().partition(|i| !i.isbns.is_empty());
    for some in numbered.chunks(BY_NUMBER) {
        let numbers: Vec<&str> = some.iter().flat_map(|i| &i.isbns).map(String::as_str).collect();
        let found = books.search(&format!("isbn:({})", numbers.join(" OR ")), numbers.len() * 2)?;
        for item in some {
            let is_it =
                |f: &&Found| f.film.edition.as_ref().is_some_and(|e| e.isbns.iter().any(|n| item.isbns.contains(n)));
            match found.iter().find(is_it) {
                Some(f) if !heard(item.clone(), Answer::Sure(Box::new(f.film.clone()))) => return Ok(()),
                Some(_) => {}
                // Often an e-book's, which it seldom has.
                None => rest.push(item.clone()),
            }
        }
    }
    let (by_someone, mut alone): (Vec<Lookup>, Vec<Lookup>) = rest.into_iter().partition(|i| !i.directors.is_empty());
    for some in by_someone.chunks(BY_TITLE) {
        let asked: Vec<String> = some
            .iter()
            .map(|i| {
                let by = plain(&i.directors[0]);
                format!(
                    "(title:\"{}\" AND (author:\"{by}\" OR author_alternative_name:\"{by}\"))",
                    asked_title(&i.title)
                )
            })
            .collect();
        let found = books.search(&asked.join(" OR "), 100)?;
        for item in some {
            match by_them(item, &found) {
                Some(film) => {
                    if !heard(item.clone(), Answer::Sure(Box::new(film))) {
                        return Ok(());
                    }
                }
                None => alone.push(item.clone()),
            }
        }
    }
    for some in alone.chunks(BY_TITLE_ALONE) {
        let asked: Vec<String> = some.iter().map(|i| format!("title:\"{}\"", asked_title(&i.title))).collect();
        let found = books.search(&asked.join(" OR "), 100)?;
        for item in some {
            let answer = by_title(item, &found);
            if !heard(item.clone(), answer) {
                return Ok(());
            }
        }
    }
    Ok(())
}

/// How well a book's title is one of a work's.
fn titled(item: &Lookup, found: &Found) -> Alike {
    let ours = titles(&item.title);
    let theirs = || found.titles.iter().flat_map(|t| [t.clone(), main_title(t)]).map(|t| key(&t));
    ours.iter().flat_map(|t| theirs().map(move |theirs| alike(&key(t), &theirs))).max().unwrap_or(Alike::Different)
}

/// Whether someone who wrote a book is who wrote a work. `None` when nobody is named, or only in
/// another script.
fn is_by(item: &Lookup, found: &Found) -> Option<bool> {
    let is_latin = |name: &&String| {
        name.chars().all(|c| !c.is_alphabetic() || (c as u32) < 0x250 || matches!(c as u32, 0x1E00..0x1F00))
    };
    let mut theirs = found.names.iter().filter(is_latin).peekable();
    if theirs.peek().is_none() || item.directors.is_empty() {
        return None;
    }
    Some(theirs.any(|t| item.directors.iter().any(|ours| same_person(ours, t))))
}

/// The work with a book's title by its author. Open Library has some works several times over; the
/// one with the most editions is the one people have looked after.
fn by_them(item: &Lookup, found: &[Found]) -> Option<Film> {
    let is_it = |f: &&Found| titled(item, f) >= Alike::Same && is_by(item, f) == Some(true);
    found.iter().filter(is_it).max_by_key(|f| f.editions).map(|f| f.film.clone())
}

/// What a title alone comes to. Sure only when nearly every edition by that title is of one work.
fn by_title(item: &Lookup, found: &[Found]) -> Answer {
    if let Some(film) = by_them(item, found) {
        return Answer::Sure(Box::new(film));
    }
    let mut same: Vec<&Found> =
        found.iter().filter(|f| titled(item, f) >= Alike::Same && is_by(item, f) != Some(false)).collect();
    same.sort_by_key(|f| std::cmp::Reverse(f.editions));
    // A word or two is many books' title, and a work nobody is said to have written is half made.
    let is_named = |f: &Found| !f.names.is_empty();
    let is_long = key(&main_title(&item.title)).chars().count() >= 12 && same.iter().all(|f| is_named(f));
    match &same[..] {
        [] => Answer::Nothing,
        [only] if is_long => Answer::Sure(Box::new(only.film.clone())),
        [first, second, ..] if is_long && first.editions >= 4 * second.editions => {
            Answer::Sure(Box::new(first.film.clone()))
        }
        several => Answer::Unsure(several.iter().take(OFFERED).map(|f| f.film.clone()).collect()),
    }
}

/// A date in words: "12 January 1949", "January 12, 1949", "1949".
fn written_date(date: &str) -> Option<String> {
    let months = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    let (mut year, mut month, mut day) = (None, None, None);
    for word in date.split([' ', ',', '/']).map(|w| w.trim_matches('.').to_lowercase()).filter(|w| !w.is_empty()) {
        match word.parse::<u32>() {
            Ok(n) if n > 31 => year = Some(n),
            Ok(n) => day = Some(n),
            Err(_) => month = month.or_else(|| months.iter().position(|m| word.starts_with(m)).map(|m| m + 1)),
        }
    }
    let written = match (year?, month, day) {
        (year, Some(month), Some(day)) => format!("{year:04}-{month:02}-{day:02}"),
        (year, Some(month), None) => format!("{year:04}-{month:02}"),
        (year, ..) => format!("{year:04}"),
    };
    crate::value::PartialDate::parse(&written).map(|d| d.to_string())
}

/// A title as it can be asked for: words only.
fn plain(text: &str) -> String {
    let words: String = text.chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
    words.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A book's title to ask for. The search has "The Russian Revolution" as "Russian Revolution".
fn asked_title(title: &str) -> String {
    let title = main_title(title).replace('’', "'");
    let title: String = title.chars().map(|c| if c.is_alphanumeric() || c == '\'' { c } else { ' ' }).collect();
    let words: Vec<&str> = title.split_whitespace().collect();
    let article = words.first().is_some_and(|w| ["the", "a", "an"].contains(&w.to_lowercase().as_str()));
    words[usize::from(article && words.len() > 1)..].join(" ")
}

/// A title without its subtitle, what's in brackets, or which edition it is.
pub(crate) fn main_title(title: &str) -> String {
    let title =
        [": ", " - ", " – "].iter().fold(title, |title, by| title.split_once(by).map_or(title, |(main, _)| main));
    let title = title.split_once(" (").map_or(title, |(main, _)| main);
    let words: Vec<&str> = title.split_whitespace().collect();
    let bare = |w: &str| w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
    let ordinals = [
        "first",
        "second",
        "third",
        "fourth",
        "fifth",
        "sixth",
        "seventh",
        "eighth",
        "ninth",
        "tenth",
        "revised",
        "global",
        "international",
    ];
    let is_ordinal = |w: &str| {
        let w = bare(w);
        ordinals.contains(&w.as_str())
            || (w.starts_with(|c: char| c.is_ascii_digit()) && ["st", "nd", "rd", "th"].iter().any(|e| w.ends_with(e)))
    };
    let is_edition = |w: &str| ["ed", "edition"].contains(&bare(w).as_str());
    let cut = words.windows(2).position(|w| (is_ordinal(w[0]) && is_edition(w[1])) || bare(w[0]) == "ebook");
    let kept = cut.filter(|at| *at > 0).map_or(&words[..], |at| &words[..at]);
    kept.join(" ").trim_end_matches([',', ' ', '-']).to_owned()
}

/// The forms of a book's title, the whole of it first.
fn titles(title: &str) -> Vec<String> {
    let bare = title.split_once(" (").map_or(title, |(main, _)| main).to_owned();
    let mut out = vec![title.to_owned()];
    for form in [bare, main_title(title)] {
        if !out.contains(&form) {
            out.push(form);
        }
    }
    out
}

/// A description without its sources, and the list of other books it's in. Anyone can write one,
/// in any language, so what's hardly one is left out, and what's in another language than the book.
fn described(text: &str, languages: &[String]) -> String {
    let text = text.split("\n--").next().unwrap_or_default();
    let mut text = plain_text(text).replace('*', "");
    // "([source][1])", "[1]: https://…".
    while let Some(at) = text.find("([") {
        let Some(end) = text[at..].find("])").map(|e| at + e + 2) else { break };
        text.replace_range(at..end, "");
    }
    let text = text.lines().filter(|l| !l.contains("://")).collect::<Vec<_>>().join("\n");
    let text = ["--Provided by", "—Provided by", "-- Provided by"]
        .iter()
        .fold(text.trim(), |t, by| t.split(by).next().unwrap_or(t).trim());
    let text = text.strip_prefix('"').and_then(|t| t.strip_suffix('"')).filter(|t| !t.contains('"')).unwrap_or(text);
    // Croatian, say, is no language that's told here.
    let is_read = match language_of(text) {
        Some(code) => code == "eng" || languages.iter().any(|l| l == code),
        None => languages.iter().any(|l| l != "eng"),
    };
    if text.chars().count() < 60 || !is_read { String::new() } else { text.to_owned() }
}

/// The language of a text of a few sentences, by its commonest words, as Open Library codes it.
fn language_of(text: &str) -> Option<&'static str> {
    let common: [(&str, [&str; 6]); 6] = [
        ("eng", ["the", "and", "of", "to", "is", "with"]),
        ("ger", ["der", "die", "und", "ist", "das", "mit"]),
        ("fre", ["les", "des", "est", "et", "une", "dans"]),
        ("spa", ["los", "las", "el", "y", "una", "con"]),
        ("ita", ["gli", "che", "il", "di", "una", "della"]),
        ("por", ["os", "uma", "do", "da", "em", "com"]),
    ];
    let text = text.to_lowercase();
    let words: Vec<&str> = text.split(|c: char| !c.is_alphabetic()).collect();
    let counts = common.map(|(code, common)| (words.iter().filter(|w| common.contains(w)).count(), code));
    counts.into_iter().max().filter(|(count, _)| *count >= 2).map(|(_, code)| code)
}

/// Subjects and the genre each is a sign of, in the order they're listed.
const FICTION: [(&str, &str); 20] = [
    ("science fiction", "Science Fiction"),
    ("dystopia", "Dystopian"),
    ("fantasy", "Fantasy"),
    ("horror", "Horror"),
    ("ghost stories", "Horror"),
    ("mystery", "Mystery"),
    ("detective", "Mystery"),
    ("thriller", "Thriller"),
    ("suspense", "Thriller"),
    ("fiction, historical", "Historical Fiction"),
    ("historical fiction", "Historical Fiction"),
    ("love stories", "Romance"),
    ("romance fiction", "Romance"),
    ("fiction, romance", "Romance"),
    ("humorous", "Humor"),
    ("satire", "Humor"),
    ("short stories", "Short Stories"),
    ("psychological fiction", "Psychological Fiction"),
    ("fiction, psychological", "Psychological Fiction"),
    ("literary", "Literary Fiction"),
];
const FACT: [(&str, &str); 38] = [
    ("poetry", "Poetry"),
    ("essays", "Essays"),
    ("memoir", "Memoir"),
    ("autobiograph", "Memoir"),
    ("biograph", "Biography"),
    ("philosoph", "Philosophy"),
    ("political science", "Politics"),
    ("politics", "Politics"),
    ("socialism", "Politics"),
    ("communism", "Politics"),
    ("capitalism", "Economics"),
    ("economic", "Economics"),
    ("sociology", "Sociology"),
    ("social science", "Sociology"),
    ("anthropology", "Anthropology"),
    ("cognitive psychology", "Psychology"),
    ("computer", "Computers"),
    ("programming", "Computers"),
    ("algorithms", "Computers"),
    ("software", "Computers"),
    ("database", "Computers"),
    ("mathematics", "Mathematics"),
    ("physics", "Science"),
    ("optics", "Science"),
    ("astronomy", "Science"),
    ("biology", "Science"),
    ("climat", "Environment"),
    ("environment", "Environment"),
    ("photography", "Photography"),
    ("motion pictures", "Film"),
    ("music", "Music"),
    ("art, ", "Art"),
    ("religio", "Religion"),
    ("meditation", "Spirituality"),
    ("study skills", "Education"),
    ("education", "Education"),
    ("history", "History"),
    ("business", "Business"),
];

/// A few genres from many subjects, which librarians and shops have each added in their own way.
pub(crate) fn genres(subjects: &[String]) -> Vec<String> {
    let subjects: Vec<String> = subjects.iter().map(|s| s.to_lowercase()).collect();
    let is_fiction = subjects.iter().any(|s| {
        (s == "fiction" || s.starts_with("fiction") || s.contains(" fiction") || s == "form:novel")
            && !s.contains("nonfiction")
    });
    let table: &[(&str, &str)] = if is_fiction { &FICTION } else { &FACT };
    let mut out: Vec<String> = Vec::new();
    for (sign, genre) in table {
        // "Fiction (fictional works by one author)", "New York Times", "History and criticism".
        let is_sign = |s: &&String| s.contains(sign) && !s.contains("nyt:") && !s.contains("criticism");
        // One mention can be anybody's; short lists have no more.
        let count = subjects.iter().filter(is_sign).count();
        if count > 0 && !out.iter().any(|g| g == genre) {
            out.push((*genre).to_owned());
        }
    }
    if out.is_empty() && is_fiction {
        out.push("Fiction".into());
    }
    out.truncate(3);
    out
}

/// A title its file gives, without what a shop or a publisher added to it, now that the book is known.
pub(crate) fn tidied(title: &str, film: &Film) -> Option<String> {
    let known = [&film.title, &film.original_title].map(|t| key(t));
    // Neither "MAKE IT STICK" nor "on photography" is how it's written.
    let is_plain = !title.chars().any(char::is_uppercase) || !title.chars().any(char::is_lowercase);
    if is_plain && title.contains(' ') && known.contains(&key(title)) {
        return Some(film.title.clone());
    }
    let mut out = title.to_owned();
    if let Some((before, aside)) = title.strip_suffix(')').and_then(|t| t.rsplit_once(" ("))
        && !key(&film.title).contains(&key(aside))
    {
        out = before.to_owned();
    }
    if let Some((before, after)) = out.split_once(": ") {
        let after = after.to_lowercase();
        let praise = ["winner of", "longlisted", "shortlisted", "the ", "from the"];
        let is_praise =
            praise.iter().any(|p| after.starts_with(p)) && (after.contains("prize") || after.contains("bestsell"));
        if is_praise || ["a novel", "a memoir", "stories", "a story"].contains(&after.as_str()) {
            out = before.to_owned();
        }
    }
    (out != title).then_some(out)
}

/// The subjects that say what a book is about, and not where it was sold or how it was catalogued.
/// Libraries everywhere add their own, so the ones that aren't in English are left out.
fn worthwhile(subjects: &[String]) -> Vec<String> {
    let noise = [
        "fiction",
        "new york times",
        "bestseller",
        "reviewed",
        "electronic book",
        "large type",
        "accessible book",
        "daisy",
        "in library",
        "general",
        "literary",
        "syllabus",
        "translations into",
        "award",
        "long now",
        "literature",
        "textbook",
        "new titles",
        "language and languages",
        "contemporary",
        "novel",
        "performing arts",
        "autobiography",
        "customers",
        "crimes against",
        "social life and customs",
        "manners and customs",
    ];
    let foreign_words = [
        "de",
        "du",
        "des",
        "la",
        "le",
        "les",
        "et",
        "da",
        "und",
        "avec",
        "vie",
        "jeunes",
        "femmes",
        "romans",
        "lernen",
        "geschichte",
        "histoire",
        "affichage",
        "bild",
        "homem",
        "usuario",
        "dimensao",
    ];
    let foreign_ends = ["isme", "ismus", "ique", "iques", "phie", "schaft", "teknik", "cultuur", "ung", "ien", "aire"];
    let mut out: Vec<String> = Vec::new();
    for subject in subjects {
        let lower = subject.to_lowercase();
        let is_plain =
            subject.is_ascii() && subject.len() <= 40 && !subject.contains([':', '=', '/', '_', '(', '.', '\'']);
        let has = |is: fn(char) -> bool| subject.contains(is);
        let is_word = is_plain && !has(|c| c.is_ascii_digit()) && has(char::is_uppercase) && has(char::is_lowercase);
        let mut words = lower.split(|c: char| !c.is_alphanumeric());
        let is_foreign =
            words.any(|w| foreign_words.contains(&w) || w.len() > 5 && foreign_ends.iter().any(|e| w.ends_with(e)));
        let is_noise = is_foreign || noise.iter().any(|n| lower.contains(n));
        if is_word && !is_noise && !out.iter().any(|s| text_key(s) == text_key(subject)) {
            out.push(subject.clone());
        }
    }
    out.truncate(6);
    out
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::super::tmdb::tests::Server;
    use super::*;
    use crate::item::ItemId;
    use crate::property::ItemType;

    fn book(title: &str, authors: &[&str], isbns: &[&str]) -> Lookup {
        let strings = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        Lookup {
            title: title.into(),
            directors: strings(authors),
            isbns: strings(isbns),
            ..Lookup::empty(ItemId::new(), ItemType::Book)
        }
    }

    fn doc(edition: u32, title: &str, work: &str, author: &str, isbn: &str, count: u32) -> Json {
        serde_json::json!({
            "key": format!("/works/OL{edition}W"), "title": work, "author_name": [author], "author_key": ["OL7A"],
            "first_publish_year": 1995, "edition_count": count, "cover_i": 12, "subject": ["Fiction", "Women"],
            "description": "A long story of a woman who is underground with the others, and what she sees.\n\n([source][1])\n\n[1]: https://example.org\n----------\nAlso in: something",
            "editions": { "docs": [{ "key": format!("/books/OL{edition}M"), "title": title, "isbn": [isbn],
                "publisher": ["Vintage"], "publish_date": ["2019"], "number_of_pages": 188 }] },
        })
    }

    #[test]
    fn many_books_are_asked_about_at_once_and_the_rest_by_name() {
        let docs = |docs: Vec<Json>| serde_json::json!({ "docs": docs }).to_string();
        let men = doc(
            1,
            "I Who Have Never Known Men",
            "Moi qui n'ai pas connu les hommes",
            "Jacqueline Harpman",
            "9781473570801",
            40,
        );
        let server = Server::start(vec![
            ("/search.json?q=isbn%3A(9781473570801%20OR%209780525559740)", 200, docs(vec![men])),
            (
                "/search.json?q=(title%3A%22Convenience%20Store%20Woman%22%20AND%20(author%3A%22Sayaka%20Murata%22%20OR%20author_alternative_name%3A%22Sayaka%20Murata%22))%20OR%20(title%3A%22Bunny%22%20AND%20(author%3A%22Mona%20Awad%22%20OR%20author_alternative_name%3A%22Mona%20Awad%22))",
                200,
                docs(vec![
                    doc(3, "Bunny", "Bunny", "Mona Awad", "1", 1),
                    doc(2, "Bunny", "Bunny", "Mona Awad", "2", 15),
                    doc(4, "We Love You, Bunny", "We Love You, Bunny", "Mona Awad", "3", 90),
                ]),
            ),
            (
                "/search.json?q=title%3A%22Heaven%22%20OR%20title%3A%22Convenience%20Store%20Woman%22",
                200,
                docs(vec![
                    doc(5, "Convenience Store Woman", "コンビニ人間", "村田沙耶香", "5", 30),
                    doc(6, "Heaven", "Heaven", "Someone", "6", 9),
                    doc(7, "Heaven", "Heaven", "Another", "7", 8),
                ]),
            ),
        ]);
        let items = vec![
            book("I Who Have Never Known Men", &["Jacqueline Harpman"], &["9781473570801"]),
            book("Bunny", &["Mona Awad"], &["9780525559740"]),
            book("Convenience Store Woman", &["Sayaka Murata"], &[]),
            book("Heaven", &[], &[]),
        ];
        // By title with an author, two are asked about together.
        let heard = RefCell::new(Vec::new());
        let library = OpenLibrary::at(&server.address);
        let result = look_up_all(&library, items, &|item: Lookup, answer| {
            heard.borrow_mut().push((item.title, answer));
            true
        });
        assert_eq!(result, Ok(()));
        let asked = server.asked.lock().unwrap().len();
        let heard = heard.into_inner();
        let get =
            |title: &str| &heard.iter().find(|(t, _)| t == title).unwrap_or_else(|| panic!("{title}: {heard:?}")).1;
        let Answer::Sure(men) = get("I Who Have Never Known Men") else { panic!() };
        assert_eq!((men.id, men.original_title.as_str()), (1, "Moi qui n'ai pas connu les hommes"));
        assert_eq!(
            (men.overview.as_str(), men.released.as_deref()),
            ("A long story of a woman who is underground with the others, and what she sees.", Some("1995"))
        );
        assert_eq!(men.url(), "https://openlibrary.org/works/OL1W");
        let Answer::Sure(bunny) = get("Bunny") else { panic!() };
        assert_eq!(bunny.id, 2, "of one that's there twice, the one with more editions");
        assert!(
            matches!(get("Convenience Store Woman"), Answer::Sure(f) if f.id == 5),
            "its author is in another script"
        );
        assert!(matches!(get("Heaven"), Answer::Unsure(films) if films.len() == 2), "it could be anyone's");
        assert_eq!(asked, 3);
    }

    #[test]
    fn titles_are_compared_without_what_shops_add() {
        for (title, main) in [
            ("Non-Things: Upheaval in the Lifeworld", "Non-Things"),
            ("Territory of Light (Penguin Classics)", "Territory of Light"),
            ("Introduction to Algorithms, Third Edition", "Introduction to Algorithms"),
            ("Fundamentals of Database Systems Seventh Edition", "Fundamentals of Database Systems"),
            ("Introduction to the Theory of Computation, 3rd ed.", "Introduction to the Theory of Computation"),
            ("Digital Design, EBook, Global Edition", "Digital Design"),
            ("2666", "2666"),
            ("Make It Stick - the Science of Successful Learning", "Make It Stick"),
        ] {
            assert_eq!(main_title(title), main, "{title}");
        }
    }

    #[test]
    fn a_known_book_is_called_what_it_is() {
        let known = |title: &str| Film { title: title.into(), ..Film::default() };
        for (said, title, want) in [
            ("MAKE IT STICK", "Make It Stick", Some("Make It Stick")),
            ("Territory of Light (Penguin Classics)", "Territory of Light", Some("Territory of Light")),
            ("On the Calculation of Volume (Book I)", "On the Calculation of Volume (Book I)", None),
            ("The Land in Winter: Winner of the Walter Scott Prize", "The Land in Winter", Some("The Land in Winter")),
            ("Flesh: A Novel", "Flesh", Some("Flesh")),
            ("Introduction to Algorithms, Third Edition", "Introduction to Algorithms", None),
            ("Mao: The Real Story", "Mao", None),
        ] {
            assert_eq!(tidied(said, &known(title)).as_deref(), want, "{said}");
        }
    }

    #[test]
    fn a_description_is_one_and_in_a_language_someone_reads() {
        let german = "Sein Name ist Charles Render. Man nennt ihn den Schöpfer, denn er ist einer der wenigen, und das ist mit Gefahr verbunden.";
        assert_eq!(described(german, &["eng".into()]), "");
        assert_eq!(described(german, &["ger".into()]), german);
        assert_eq!(described("Eleventh edition", &[]), "");
        let english = "The story of a man who has to choose, and of the people he lives with, in **1940**.";
        assert_eq!(described(&format!("\"{english}\"--Provided by publisher."), &[]), english.replace("**", ""));
    }

    #[test]
    fn subjects_come_down_to_a_few_genres() {
        let of = |subjects: &[&str]| {
            let subjects: Vec<String> = subjects.iter().map(|s| s.to_string()).collect();
            (genres(&subjects).join("+"), worthwhile(&subjects).join("+"))
        };
        assert_eq!(
            of(&[
                "form:novel",
                "genre:fantasy",
                "nyt:fiction=2020-10-04",
                "New York Times bestseller",
                "Labyrinths",
                "Fiction"
            ]),
            ("Fantasy".into(), "Labyrinths".into())
        );
        assert_eq!(
            of(&[
                "Fiction, science fiction, general",
                "Artificial intelligence",
                "Robots",
                "FICTION / Literary",
                "Amitié"
            ]),
            ("Science Fiction+Literary Fiction".into(), "Artificial intelligence+Robots".into())
        );
        assert_eq!(
            of(&["Algorithms", "Computer programming", "open_syllabus_project", "COMPUTERS"]),
            ("Computers".into(), "Algorithms+Computer programming".into())
        );
        assert_eq!(
            of(&["History", "Capitalism", "Capitalisme", "Kapitalismus", "Jeunes hommes", "Young men", "zlo"]),
            ("Economics+History".into(), "History+Capitalism+Young men".into())
        );
        assert_eq!(of(&["Fiction", "Tennis"]), ("Fiction".into(), "Tennis".into()));
        assert_eq!(of(&[]), (String::new(), String::new()));
    }
}
