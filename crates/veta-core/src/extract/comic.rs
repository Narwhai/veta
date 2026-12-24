//! Comics and manga: pictures in a zip file (CBZ), what their names say, and the ComicInfo.xml
//! some programs put beside the pictures.

use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

use quick_xml::events::Event;
use zip::ZipArchive;

use super::{Failure, language, push};
use crate::item::Metadata;
use crate::property::{ItemType, id};
use crate::value::natural;

/// No page is larger, so nothing pretending to be one fills the memory.
const LARGEST_PAGE: u64 = 64 * 1024 * 1024;
/// Nor is a ComicInfo.xml, which can list every page.
const LARGEST_INFO: u64 = 4 * 1024 * 1024;

type Archive = ZipArchive<BufReader<File>>;

fn open(path: &Path) -> Result<Archive, Failure> {
    let file = File::open(path).map_err(|e| Failure::File(e.to_string()))?;
    ZipArchive::new(BufReader::new(file)).map_err(|e| Failure::File(format!("Not a readable CBZ: {e}")))
}

/// What's in it. Names that aren't text are left out.
fn names(archive: &Archive) -> impl Iterator<Item = String> {
    archive.file_names().flatten().map(|name| name.into_owned())
}

/// Its pages' names, in reading order.
fn pages(archive: &Archive) -> Vec<String> {
    let is_page = |name: &String| {
        let lower = name.to_lowercase();
        let is_picture = [".jpg", ".jpeg", ".png", ".webp", ".gif"].iter().any(|e| lower.ends_with(e));
        // macOS puts a stand-in beside every file it zips.
        is_picture && !lower.contains("__macosx") && !lower.rsplit('/').next().unwrap_or_default().starts_with('.')
    };
    let mut pages: Vec<String> = names(archive).filter(is_page).collect();
    pages.sort_by(|a, b| natural(&a.to_lowercase(), &b.to_lowercase()));
    pages
}

pub fn read(path: &Path) -> Result<Metadata, Failure> {
    let mut archive = open(path)?;
    let pages = pages(&archive);
    if pages.is_empty() {
        return Err(Failure::File("There are no pictures in it.".into()));
    }
    let info = names(&archive).find(|n| n.to_lowercase().ends_with("comicinfo.xml"));
    let mut out = Metadata::new();
    if let Some(name) = info {
        let mut text = Vec::new();
        let entry = archive.by_name(&name).map_err(|e| Failure::File(e.to_string()))?;
        // One that can't be read only means knowing less.
        if entry.take(LARGEST_INFO).read_to_end(&mut text).is_ok() {
            out = metadata(&fields(&text));
        }
    }
    push(&mut out, id::PAGES, pages.len().to_string());
    Ok(out)
}

/// The first page.
pub fn cover(path: &Path) -> Result<Option<Vec<u8>>, Failure> {
    let mut archive = open(path)?;
    let Some(first) = pages(&archive).into_iter().next() else { return Ok(None) };
    let page = archive.by_name(&first).map_err(|e| Failure::File(e.to_string()))?;
    let mut bytes = Vec::new();
    page.take(LARGEST_PAGE).read_to_end(&mut bytes).map_err(|e| Failure::File(e.to_string()))?;
    Ok(Some(bytes))
}

/// The top-level fields of a ComicInfo.xml that hold text.
fn fields(xml: &[u8]) -> Vec<(String, String)> {
    let mut reader = quick_xml::Reader::from_reader(xml);
    let (mut out, mut depth, mut name, mut text) = (Vec::new(), 0, String::new(), String::new());
    let mut buffer = Vec::new();
    loop {
        match reader.read_event_into(&mut buffer) {
            Ok(Event::Start(tag)) => {
                depth += 1;
                if depth == 2 {
                    name = tag.local_name().as_ref().to_owned();
                    text.clear();
                }
            }
            Ok(Event::Text(part)) if depth == 2 => text.push_str(&part),
            Ok(Event::GeneralRef(part)) if depth == 2 => {
                let part: &str = &part;
                let number = part.strip_prefix('#').and_then(|n| match n.strip_prefix('x') {
                    Some(hex) => u32::from_str_radix(hex, 16).ok(),
                    None => n.parse().ok(),
                });
                let known = [("amp", '&'), ("lt", '<'), ("gt", '>'), ("quot", '"'), ("apos", '\'')];
                let named = known.iter().find(|(name, _)| *name == part).map(|(_, c)| *c);
                text.extend(number.and_then(char::from_u32).or(named));
            }
            Ok(Event::End(_)) => {
                if depth == 2 && !text.trim().is_empty() {
                    out.push((name.clone(), text.trim().to_owned()));
                }
                depth -= 1;
            }
            Ok(Event::Eof) | Err(_) => return out,
            _ => {}
        }
        buffer.clear();
    }
}

fn metadata(fields: &[(String, String)]) -> Metadata {
    let get = |name: &str| fields.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str()).unwrap_or_default();
    let mut out = Metadata::new();
    for (field, property) in
        [("Title", id::TITLE), ("Series", id::SERIES), ("Publisher", id::PUBLISHER), ("Summary", id::DESCRIPTION)]
    {
        push(&mut out, property, get(field));
    }
    for (field, property) in
        [("Writer", id::AUTHOR), ("Penciller", id::ARTIST), ("Translator", id::TRANSLATOR), ("Genre", id::GENRE)]
    {
        get(field).split(',').for_each(|v| push(&mut out, property, v));
    }
    push(&mut out, id::LANGUAGE, language::name(get("LanguageISO")).unwrap_or_default());
    let number = |field: &str| get(field).parse::<f64>().ok().filter(|n| *n >= 0.0);
    if let Some(year) = number("Year").filter(|y| (1800.0..2200.0).contains(y)) {
        let more: Vec<String> = ["Month", "Day"]
            .iter()
            .map_while(|f| number(f).filter(|n| *n >= 1.0))
            .map(|n| format!("-{n:02}"))
            .collect();
        push(&mut out, id::PUBLISHED, format!("{year}{}", more.concat()));
    }
    // An American series' volume is often the year it began, and its number the issue. A manga's
    // number is the chapter.
    let volume = number("Volume").filter(|v| *v < 1000.0);
    match (number("Number"), volume) {
        (Some(n), _) if get("Manga").starts_with("Yes") => push(&mut out, id::CHAPTER, n.to_string()),
        (Some(n), _) | (None, Some(n)) => push(&mut out, id::SERIES_NUMBER, n.to_string()),
        (None, None) => {}
    }
    out
}

/// What a comic's name says: "Series v01 (2000) [Group]", "Series #12", "Series ch. 5", or a title
/// alone. One that's only a number is named by its folder.
pub fn guess(path: &Path) -> (ItemType, Metadata) {
    let text = |s: Option<&std::ffi::OsStr>| s.map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let name = Name::read(&text(path.file_stem()));
    let folder = || Name::read(&text(path.parent().and_then(Path::file_name)));
    let mut out = Metadata::new();
    push(&mut out, id::YEAR, name.year.map(|y| y.to_string()).unwrap_or_default());
    let Some((unit, number)) = name.number else {
        push(&mut out, id::TITLE, &name.series);
        return (ItemType::Comic, out);
    };
    let series = if name.series.is_empty() { folder().series } else { name.series };
    let (property, word) = match unit {
        Unit::Chapter => (id::CHAPTER, "ch."),
        Unit::Volume => (id::SERIES_NUMBER, "vol."),
        Unit::Issue => (id::SERIES_NUMBER, "#"),
    };
    push(&mut out, property, number.to_string());
    let space = if unit == Unit::Issue { "" } else { " " };
    let title = if name.title.is_empty() { format!("{series} {word}{space}{number}") } else { name.title };
    push(&mut out, id::TITLE, title.trim());
    push(&mut out, id::SERIES, series);
    (ItemType::Volume, out)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unit {
    Volume,
    Issue,
    Chapter,
}

#[derive(Debug, Default)]
struct Name {
    series: String,
    /// The volume's own.
    title: String,
    number: Option<(Unit, f64)>,
    year: Option<u32>,
}

impl Name {
    fn read(raw: &str) -> Name {
        let mut raw = raw.to_owned();
        if !raw.contains(' ') {
            raw = raw.replace(['_', '+'], " ");
        }
        let (text, asides) = without_asides(&raw);
        let year = asides.iter().find_map(|a| a.trim().parse().ok().filter(|y| (1900..=2099).contains(y)));
        let words: Vec<&str> = text.split_whitespace().collect();
        let mut name = Name { year, ..Name::default() };
        for at in 0..words.len() {
            if let Some((unit, number, used)) = numbered(&words[at..], at == 0) {
                name.number = Some((unit, number));
                name.series = tidy(&words[..at]);
                name.title = tidy(&words[at + used..]);
                return name;
            }
        }
        name.series = tidy(&words);
        name
    }
}

/// The number that words begin with, and how many of them it takes: "v01", "vol. 3", "#12",
/// "ch 5", or a bare number at the end.
fn numbered(words: &[&str], is_first: bool) -> Option<(Unit, f64, usize)> {
    let clean = |w: &str| w.trim_matches(|c: char| ",;:".contains(c)).to_lowercase();
    let number = |s: &str| {
        // "c001-010" is the first of them.
        let s = s.trim_start_matches('.').split('-').next().unwrap_or_default();
        let is_number =
            s.starts_with(|c: char| c.is_ascii_digit()) && s.chars().all(|c| c.is_ascii_digit() || c == '.');
        s.parse::<f64>().ok().filter(|_| is_number)
    };
    let first = clean(words.first()?);
    if let Some(n) = first.strip_prefix('#').and_then(number) {
        return Some((Unit::Issue, n, 1));
    }
    let prefixes = [
        ("volume", Unit::Volume),
        ("vol", Unit::Volume),
        ("v", Unit::Volume),
        ("chapter", Unit::Chapter),
        ("chap", Unit::Chapter),
        ("ch", Unit::Chapter),
        ("c", Unit::Chapter),
        ("issue", Unit::Issue),
    ];
    for (prefix, unit) in prefixes {
        let Some(rest) = first.strip_prefix(prefix) else { continue };
        if let Some(n) = number(rest) {
            return Some((unit, n, 1));
        }
        if matches!(rest, "" | ".")
            && prefix.len() > 1
            && let Some(n) = words.get(1).and_then(|w| number(&clean(w)))
        {
            return Some((unit, n, 2));
        }
    }
    // "Saga 001", and "01" in a folder called Saga. A year is more likely when it was made.
    let is_plain = words.len() == 1 && first.len() <= 4 && first.chars().all(|c| c.is_ascii_digit());
    let is_year = !is_first && first.len() == 4;
    number(&first).filter(|_| is_plain && !is_year).map(|n| (Unit::Volume, n, 1))
}

/// Splits off what's in brackets. One that's never closed runs to the end.
fn without_asides(text: &str) -> (String, Vec<String>) {
    let (mut out, mut asides, mut depth) = (String::new(), Vec::new(), 0usize);
    for c in text.chars() {
        match c {
            '(' | '[' | '{' => {
                if depth == 0 {
                    asides.push(String::new());
                    out.push(' ');
                }
                depth += 1;
            }
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(c),
            _ => asides.last_mut().expect("pushed when it opened").push(c),
        }
    }
    (out, asides)
}

fn tidy(words: &[&str]) -> String {
    words.join(" ").trim_matches(|c: char| c.is_whitespace() || "-–,:;".contains(c)).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_say_which_volume_of_what() {
        for (path, want) in [
            (
                "20th Century Boys, v01 (2000) [Band of the Hawks].cbz",
                "volume | 20th Century Boys | 1 |  | 20th Century Boys vol. 1 | 2000",
            ),
            (
                "21st Century Boys v02, (2007) [Obxist].cbz",
                "volume | 21st Century Boys | 2 |  | 21st Century Boys vol. 2 | 2007",
            ),
            // Calibre cuts long names short.
            (
                "20th Century Boys, v18 (2005) [Manga-H - Unknown.cbz",
                "volume | 20th Century Boys | 18 |  | 20th Century Boys vol. 18 | 2005",
            ),
            ("Akira Vol. 3 - Akira's Return.cbz", "volume | Akira | 3 |  | Akira's Return | "),
            ("Saga #012 (2013) (Digital).cbz", "volume | Saga | 12 |  | Saga #12 | 2013"),
            ("Saga 007.cbz", "volume | Saga | 7 |  | Saga vol. 7 | "),
            ("Berserk_c364.5.cbz", "volume | Berserk |  | 364.5 | Berserk ch. 364.5 | "),
            ("One Piece Chapter 1001.cbz", "volume | One Piece |  | 1001 | One Piece ch. 1001 | "),
            ("Monster [Viz]/Volume 04.cbz", "volume | Monster | 4 |  | Monster vol. 4 | "),
            ("Monster/05.cbz", "volume | Monster | 5 |  | Monster vol. 5 | "),
            ("Blankets (2003).cbz", "comic |  |  |  | Blankets | 2003"),
            ("Persepolis.cbz", "comic |  |  |  | Persepolis | "),
            ("Batman Year One.cbz", "comic |  |  |  | Batman Year One | "),
        ] {
            let (item_type, meta) = guess(Path::new(path));
            let shown = [id::SERIES, id::SERIES_NUMBER, id::CHAPTER, id::TITLE, id::YEAR]
                .map(|id| meta.get(id).map(|v| v.join("+")).unwrap_or_default());
            assert_eq!(format!("{} | {}", item_type.code(), shown.join(" | ")), want, "{path}");
        }
    }

    #[test]
    fn comic_info_is_read_by_what_kind_of_comic_it_is() {
        let read = |inside: &str| {
            let xml = format!(
                "<?xml version=\"1.0\"?><ComicInfo xmlns:xsi=\"x\">{inside}<Pages><Page Image=\"0\"/></Pages></ComicInfo>"
            );
            metadata(&fields(xml.as_bytes()))
        };
        let get = |m: &Metadata, id: &str| m.get(id).map(|v| v.join("+")).unwrap_or_default();
        let issue = read(
            "<Series>Saga</Series><Number>12</Number><Volume>2012</Volume><Writer>Brian K. Vaughan, Someone</Writer>
            <Penciller>Fiona Staples</Penciller><Year>2013</Year><Month>4</Month><LanguageISO>en</LanguageISO>
            <Summary>War &amp; peace &#8212; again</Summary>",
        );
        assert_eq!((get(&issue, id::SERIES_NUMBER), get(&issue, id::CHAPTER)), ("12".into(), String::new()));
        assert_eq!(get(&issue, id::AUTHOR), "Brian K. Vaughan+Someone");
        assert_eq!((get(&issue, id::ARTIST), get(&issue, id::PUBLISHED)), ("Fiona Staples".into(), "2013-04".into()));
        assert_eq!(
            (get(&issue, id::LANGUAGE), get(&issue, id::DESCRIPTION)),
            ("English".into(), "War & peace — again".into())
        );
        let chapter =
            read("<Series>Berserk</Series><Number>364</Number><Volume>41</Volume><Manga>YesAndRightToLeft</Manga>");
        assert_eq!((get(&chapter, id::SERIES_NUMBER), get(&chapter, id::CHAPTER)), (String::new(), "364".into()));
        let volume = read("<Series>Monster</Series><Volume>4</Volume><Manga>Yes</Manga>");
        assert_eq!(get(&volume, id::SERIES_NUMBER), "4");
    }
}
