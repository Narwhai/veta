//! PDFs: how many pages they have, what they and their names say they are, and the ISBN on the
//! copyright page. What a PDF says about itself is often left over from the program that made it,
//! so only what reads like a title or a person's name is taken.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::mpsc::channel;
use std::time::Duration;

use hayro::hayro_interpret::font::Glyph;
use hayro::hayro_interpret::font::GlyphRun;
use hayro::hayro_interpret::hayro_cmap::BfString;
use hayro::hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps, InterpreterCache,
    InterpreterSettings, SoftMask, interpret_page,
};
use hayro::hayro_syntax::{LoadPdfError, Pdf};
use hayro::kurbo::{Affine, BezPath, Rect};
use hayro::{PixmapSettings, RenderCache, RenderSettings, vello_cpu::color::palette::css::WHITE};

use super::{Failure, isbn, letters, names, push};
use crate::item::Metadata;
use crate::property::{ItemType, id};

/// The copyright page is one of the first.
const FRONT: usize = 10;
/// Something shorter without an ISBN is a paper, an article or a letter. A book is longer.
const BOOK_PAGES: usize = 60;
/// More than any book, so that nothing fills the memory.
const LARGEST: u64 = 2 * 1024 * 1024 * 1024;
/// How long reading one may take. A damaged one could go on for ever.
const PATIENCE: Duration = Duration::from_secs(30);

/// Runs something that reads a file nobody checked: it may panic, or never end.
fn guarded<T: Send + 'static>(work: impl FnOnce() -> Result<T, Failure> + Send + 'static) -> Result<T, Failure> {
    let (tx, rx) = channel();
    let run = move || {
        let broken = |_| Err(Failure::File("The PDF is damaged.".into()));
        let _ = tx.send(catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(broken));
    };
    let started = std::thread::Builder::new().name("pdf".into()).spawn(run);
    started.map_err(|e| Failure::Tool(e.to_string()))?;
    // One that goes on is left to itself. Its thread is all it costs.
    rx.recv_timeout(PATIENCE).unwrap_or_else(|_| Err(Failure::File("The PDF takes too long to read.".into())))
}

fn open(path: &Path) -> Result<Pdf, Failure> {
    let size = std::fs::metadata(path).map_err(|e| Failure::File(e.to_string()))?.len();
    if size > LARGEST {
        return Err(Failure::File("The PDF is too large.".into()));
    }
    let bytes = std::fs::read(path).map_err(|e| Failure::File(e.to_string()))?;
    Pdf::new(bytes).map_err(|e| {
        Failure::File(match e {
            LoadPdfError::Decryption(_) => "The PDF needs a password.".into(),
            LoadPdfError::Invalid => "Not a readable PDF.".into(),
        })
    })
}

pub fn read(path: &Path) -> Result<Metadata, Failure> {
    let path = path.to_owned();
    guarded(move || {
        let pdf = open(&path)?;
        let about = pdf.metadata();
        let said = |bytes: &Option<Box<[u8]>>| decode(bytes.as_deref().unwrap_or_default());
        let front = front_matter(&pdf);
        let mut out = metadata(&said(&about.title), &said(&about.author), pdf.pages().len(), &front);
        let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let (title, author) = confirmed(&name, &front);
        for (id, found) in [(id::TITLE, title), (id::AUTHOR, author)] {
            if !out.contains_key(id) {
                push(&mut out, id, found.unwrap_or_default());
            }
        }
        Ok(out)
    })
}

/// The first page as RGBA, fitted into this many pixels.
pub fn cover(path: &Path, fit: (u32, u32)) -> Result<Option<image::RgbaImage>, Failure> {
    let path = path.to_owned();
    guarded(move || {
        let pdf = open(&path)?;
        let Some(page) = pdf.pages().iter().next() else { return Ok(None) };
        let (w, h) = page.render_dimensions();
        if !(w >= 1.0 && h >= 1.0) {
            return Ok(None);
        }
        let scale = (fit.0 as f32 / w).min(fit.1 as f32 / h);
        let size = PixmapSettings { x_scale: scale, y_scale: scale, bg_color: WHITE };
        let settings = (InterpreterSettings::default(), RenderSettings::default());
        let drawn = hayro::render(page, &RenderCache::new(), &settings.0, &settings.1, &size);
        // It's on white, so there's no transparency to undo.
        let bytes = drawn.data_as_u8_slice().to_vec();
        Ok(image::RgbaImage::from_raw(u32::from(drawn.width()), u32::from(drawn.height()), bytes))
    })
}

/// A string in a PDF is UTF-16 with a mark, or one byte a letter.
fn decode(bytes: &[u8]) -> String {
    let wide = |rest: &[u8], read: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = rest.as_chunks::<2>().0.iter().map(|b| read(*b)).collect();
        String::from_utf16_lossy(&units)
    };
    let text = match bytes {
        [0xfe, 0xff, rest @ ..] => wide(rest, u16::from_be_bytes),
        [0xff, 0xfe, rest @ ..] => wide(rest, u16::from_le_bytes),
        [0xef, 0xbb, 0xbf, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => match std::str::from_utf8(bytes) {
            Ok(text) => text.to_owned(),
            Err(_) => bytes.iter().map(|b| char::from(*b)).collect(),
        },
    };
    let text = text.replace("&amp;", "&").replace("&#39;", "'").replace("&quot;", "\"");
    text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>().trim().to_owned()
}

fn metadata(title: &str, author: &str, pages: usize, front: &[String]) -> Metadata {
    let mut out = Metadata::new();
    push(&mut out, id::TITLE, title_of(title).unwrap_or_default());
    people(author).into_iter().for_each(|a| push(&mut out, id::AUTHOR, a));
    push(&mut out, id::PAGES, pages.to_string());
    // The first page with one: later ones can be other books by the same people.
    let numbers = front.iter().map(|page| (page, isbns(page))).find(|(_, found)| !found.is_empty());
    // The copyright year is with it, or on the page before.
    let with_number = numbers.as_ref().map(|(page, _)| *page);
    // Without a number, a year can be anything's: of an article in a reader, or of a picture.
    let year = with_number.and_then(|page| [page].into_iter().chain(front).find_map(|p| copyright_year(p)));
    push(&mut out, id::YEAR, year.map(|y| y.to_string()).unwrap_or_default());
    numbers.into_iter().flat_map(|(_, found)| found).take(4).for_each(|n| push(&mut out, id::ISBN, n));
    out
}

/// Whether it's a book, going by what was read.
pub fn item_type(said: &Metadata) -> ItemType {
    let pages = said.get(id::PAGES).and_then(|p| p.first()?.parse().ok()).unwrap_or(0);
    let is_book = said.contains_key(id::ISBN) || pages >= BOOK_PAGES;
    if is_book { ItemType::Book } else { ItemType::Document }
}

// What it says about itself

/// Words that only addresses have.
fn is_address(text: &str) -> bool {
    let lower = text.to_lowercase();
    let hosts = ["www.", "http", ".com", ".net", ".org", ".edu", ".ru", ".cn", ".io"];
    hosts.iter().any(|h| lower.contains(h))
}

/// The title a PDF gives, unless it's a file's name or a program's.
fn title_of(said: &str) -> Option<String> {
    // "Make It Stick: The Science - kupdf.net_make-it-stick".
    let said = match said.rsplit_once(" - ") {
        Some((title, site)) if is_address(site) => title,
        _ => said,
    };
    let title = said.split_whitespace().collect::<Vec<_>>().join(" ");
    let lower = title.to_lowercase();
    let files = [".doc", ".docx", ".indd", ".qxd", ".qxp", ".pdf", ".tex", ".dvi", ".ps", ".ppt", ".pptx", ".rtf"];
    let names = ["untitled", "microsoft word", "microsoft powerpoint", "layout 1", "title", "cover", "document"];
    // "phk_front_chapter", "Make-it-Stick".
    let is_joined = !title.contains(' ') && (title.contains('_') || title.matches('-').count() > 1);
    let is_file = is_joined || files.iter().any(|f| lower.ends_with(f));
    let is_made_up = names.iter().any(|n| lower == *n || (n.contains(' ') && lower.starts_with(n)));
    let is_title = title.chars().filter(|c| c.is_alphabetic()).count() >= 3;
    (is_title && !is_file && !is_made_up && !is_address(&title)).then_some(title)
}

/// The people a PDF names. Anything that isn't a full name is left out: it's mostly whoever's
/// computer it was.
fn people(said: &str) -> Vec<String> {
    if is_address(said) {
        return Vec::new();
    }
    let programs = ["download", "calibre", "adobe", "microsoft", "administrator", "scanner", "user", "publisher"];
    let is_person = |name: &String| {
        let lower = name.to_lowercase();
        let words = name.split_whitespace().count();
        (2..=6).contains(&words)
            && !programs.iter().any(|p| lower.contains(p))
            && name.chars().all(|c| c.is_alphabetic() || " .'’-".contains(c))
            && name.chars().any(char::is_uppercase)
    };
    names(said).into_iter().filter(is_person).collect()
}

/// The title and the author on the first pages, if the file's name has them run together:
/// "planethongkong-davidbordwell" is "Planet Hong Kong" by "David Bordwell".
fn confirmed(name: &str, front: &[String]) -> (Option<String>, Option<String>) {
    let runs: Vec<String> = name.split(|c: char| !c.is_alphanumeric()).map(letters).collect();
    let lines: Vec<&str> = front.iter().take(3).flat_map(|page| page.lines()).map(str::trim).collect();
    let find = |run: &String| {
        // A title can go over a few lines.
        let starts = (0..lines.len().min(60)).flat_map(|at| (1..=3).map(move |count| at..at + count));
        let texts = starts.filter_map(|range| Some(lines.get(range)?.join(" ")));
        texts.map(|t| t.split_whitespace().collect::<Vec<_>>().join(" ")).find(|text| {
            let words: Vec<&str> = text.split(' ').collect();
            // Letters set apart say nothing of where the words are.
            let is_words =
                words.len() > 1 && words.iter().filter(|w| w.chars().count() == 1).count() * 3 <= words.len();
            is_words && letters(text) == *run
        })
    };
    let mut found = runs.iter().filter(|run| run.len() >= 8).filter_map(find);
    let title = found.next();
    (title, found.find(|t| !people(t).is_empty()))
}

/// A title in capitals as the file's name writes it, if it does.
pub fn uncapitalized(title: &str, path: &Path) -> Option<String> {
    let name = path.file_stem()?.to_str()?;
    let is_shouted = title.contains(' ') && !title.chars().any(char::is_lowercase);
    // Byte for byte the same length, or the place in one isn't the place in the other.
    let at = name.to_lowercase().find(&title.to_lowercase()).filter(|_| is_shouted && name.is_ascii())?;
    let written = name.get(at..at + title.len())?;
    written.chars().any(char::is_lowercase).then(|| written.to_owned())
}

/// The ISBNs a page names, each checked.
fn isbns(page: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let upper = page.to_uppercase();
    for (at, word) in upper.match_indices("ISBN") {
        // "ISBN-13: 978-0-26-..." has a number that isn't part of it.
        let rest: String = upper[at + word.len()..].chars().take(40).collect();
        let rest = ["-13", "-10", " 13", " 10", "13", "10"].iter().find_map(|p| rest.strip_prefix(p)).unwrap_or(&rest);
        let rest = rest.trim_start_matches(|c: char| !c.is_ascii_digit());
        let number: String = rest
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == 'X' || "-–—‐ \u{a0}".contains(*c))
            .filter(|c| c.is_ascii_digit() || *c == 'X')
            .collect();
        // Another number can follow it directly.
        let found = [13, 10].iter().filter_map(|n| isbn(number.get(..*n)?)).next();
        out.extend(found.filter(|n| !out.contains(n)));
    }
    out
}

/// "Copyright © 2012, 2007 by".
fn copyright_year(page: &str) -> Option<u32> {
    let lower = page.to_lowercase();
    let year_after = |at: usize| {
        let near: String = lower[at..].chars().take(60).collect();
        near.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse().ok()).find(|y| (1800..=2100).contains(y))
    };
    // The first can be a picture's, without one.
    let signs = ["©", "copyright", "(c)"].iter().flat_map(|s| lower.match_indices(s).map(|(at, s)| at + s.len()));
    let mut signs: Vec<usize> = signs.collect();
    signs.sort_unstable();
    signs.into_iter().find_map(year_after)
}

/// The text of the first pages.
fn front_matter(pdf: &Pdf) -> Vec<String> {
    let (cache, settings) = (InterpreterCache::new(), InterpreterSettings::default());
    let read = |page| {
        let mut text = Text::default();
        let (w, h) = hayro::hayro_syntax::page::Page::render_dimensions(page);
        let bounds = Rect::new(0.0, 0.0, f64::from(w), f64::from(h));
        let mut context = Context::new(Affine::IDENTITY, bounds, &cache, page.xref(), settings.clone());
        interpret_page(page, &mut context, &mut text);
        text.text
    };
    pdf.pages().iter().take(FRONT).map(read).collect()
}

/// Takes the letters a page draws, with a space or a new line where they're apart.
#[derive(Default)]
struct Text {
    text: String,
    /// Where the last letter ended.
    last: Option<(f64, f64)>,
}

impl<'a> Device<'a> for Text {
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, _: &DrawMode) {
        for glyph in run.glyphs() {
            let [a, b, .., x, y] = (props.transform * glyph.transform()).as_coeffs();
            if let Some((last_x, last_y)) = self.last {
                // Along the line and across it, whichever way that runs: a page can be on its side.
                let (dx, dy, length) = (x - last_x, y - last_y, a.hypot(b).max(f64::MIN_POSITIVE));
                let (along, across) = ((dx * a + dy * b) / length, (dy * a - dx * b) / length);
                // Letters are drawn in thousandths of their size.
                let gap = match (across.abs() / length > 400.0, along / length) {
                    (true, _) => Some('\n'),
                    (_, along) if !(-1000.0..=160.0).contains(&along) => Some(' '),
                    _ => None,
                };
                self.text.extend(gap);
            }
            // Some files don't say how wide their letters are. Most are no wider than this.
            let wide = match &**glyph {
                Glyph::Outline(outline) => outline.advance_width().filter(|w| *w > 0.0).map_or(750.0, f64::from),
                Glyph::Type3(_) => 0.0,
            };
            self.last = Some((x + a * wide, y + b * wide));
            match glyph.as_unicode() {
                Some(BfString::Char(c)) => self.text.push(c),
                Some(BfString::String(s)) => self.text.push_str(&s),
                None => {}
            }
        }
    }

    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'a>>, _: BlendMode, _: bool, _: bool) {}
    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}

// What its name says

/// "Title (Author) (Z-Library)", "Author - 2017 - Title", "Author - Title-Publisher (2017)", or a
/// title with dashes for spaces.
pub fn guess(path: &Path) -> Metadata {
    let mut out = Metadata::new();
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    // An underscore is mostly a colon that a file's name can't have, or a space.
    let mut name = stem.replace("_ ", ": ").replace('_', " ");
    if !stem.contains(' ') {
        for number in name.split("-97").skip(1).map(|n| format!("97{n}")) {
            push(&mut out, id::ISBN, isbn(&number).unwrap_or_default());
        }
        name = name.replace("---", " ").replace(['-', '+'], " ");
        // What's left of numbers and dates says nothing.
        let is_number = |w: &&str| *w == "978" || (w.len() >= 6 && w.bytes().all(|b| b.is_ascii_digit() || b == b'x'));
        let words: Vec<&str> = name.split_whitespace().filter(|w| !is_number(w)).collect();
        name = words.join(" ");
        let mut chars = name.chars();
        name = chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default();
    }
    // "Title - eBook", "Title OCR".
    for word in ["ebook", "ocr", "pdf", "compress", "compressed", "scan", "scanned"] {
        let cut = name.len().saturating_sub(word.len());
        if name.is_char_boundary(cut) && name[cut..].eq_ignore_ascii_case(word) && name[..cut].ends_with([' ', '-']) {
            name = name[..cut].trim_end_matches([' ', '-']).to_owned();
        }
    }
    let (mut title, asides) = asides_at_end(&name);
    for aside in &asides {
        let year = aside.parse::<u32>().ok().filter(|y| (1800..=2100).contains(y));
        push(&mut out, id::YEAR, year.map(|y| y.to_string()).unwrap_or_default());
        let is_site = is_address(aside)
            || ["z-lib", "libgen", "1lib", "gnv64", "zlib"].iter().any(|s| aside.to_lowercase().contains(s));
        let named = if is_site { Vec::new() } else { people(aside.trim_end_matches(" etc.")) };
        if named.is_empty() && !is_site && year.is_none() {
            // Part of the title: "Digital Design (2nd Ed)".
            title = format!("{title} ({aside})");
        }
        named.into_iter().for_each(|a| push(&mut out, id::AUTHOR, a));
    }
    if let Some((before, rest)) = title.clone().split_once(" - ") {
        let year = rest.split_once(" - ").and_then(|(y, t)| Some((y.trim().parse::<u32>().ok()?, t)));
        let named = people(before);
        if let Some((year, rest)) = year.filter(|(y, _)| (1800..=2100).contains(y)) {
            push(&mut out, id::YEAR, year.to_string());
            // Often only family names, which is still more than nothing.
            let all: Vec<String> =
                before.trim_end_matches(" et al.").split(" and ").map(|n| n.trim().to_owned()).collect();
            let names = if named.len() < all.len() { all } else { named };
            names.into_iter().for_each(|a| push(&mut out, id::AUTHOR, a));
            title = rest.to_owned();
        } else if !named.is_empty() && !out.contains_key(id::AUTHOR) {
            named.into_iter().for_each(|a| push(&mut out, id::AUTHOR, a));
            title = rest.to_owned();
            // "…Computing Technology-Pearson".
            if let Some((rest, publisher)) = title.clone().rsplit_once('-')
                && asides.iter().any(|a| a.len() == 4)
                && !publisher.contains(' ')
            {
                push(&mut out, id::PUBLISHER, publisher);
                title = rest.to_owned();
            }
        }
    }
    push(&mut out, id::TITLE, title.split_whitespace().collect::<Vec<_>>().join(" "));
    out
}

/// Splits off what's in brackets at the end of a name, in order.
fn asides_at_end(name: &str) -> (String, Vec<String>) {
    let mut rest = name.trim();
    let mut asides = Vec::new();
    while let Some(inside) = rest.strip_suffix([')', ']']) {
        let Some(open) = inside.rfind(['(', '[']).filter(|at| *at > 0) else { break };
        asides.insert(0, inside[open + 1..].trim().to_owned());
        rest = inside[..open].trim_end();
    }
    (rest.to_owned(), asides)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn get(meta: &Metadata, id: &str) -> String {
        meta.get(id).map(|v| v.join("+")).unwrap_or_default()
    }

    #[test]
    fn only_what_reads_like_a_title_is_one() {
        for (said, title) in [
            ("Color and light in nature ", Some("Color and light in nature")),
            ("Make It Stick: The Science of It - kupdf.net_make-it-stick", Some("Make It Stick: The Science of It")),
            ("Digital Design (2nd Ed)", Some("Digital Design (2nd Ed)")),
            ("phk_front_PHK_chapter", None),
            ("Make-it-Stick", None),
            ("Catch-22", Some("Catch-22")),
            ("Microsoft Word - thesis final.doc", None),
            ("untitled", None),
            ("report.pdf", None),
            ("www.example.com", None),
            ("", None),
        ] {
            assert_eq!(title_of(said).as_deref(), title, "{said}");
        }
    }

    #[test]
    fn people_are_told_from_whoever_had_the_computer() {
        for (said, names) in [
            ("Lynch, David K., 1946-", &["David K. Lynch"][..]),
            ("Mano, M. Morris; Ciletti, Michael; ", &["M. Morris Mano", "Michael Ciletti"]),
            (
                "Abraham Silberschatz, Peter Baer Galvin and Greg Gagne",
                &["Abraham Silberschatz", "Peter Baer Galvin", "Greg Gagne"],
            ),
            (
                "LaViola, Joseph J., Jr. & Ernst Kruijff & Doug Bowman",
                &["Joseph J. LaViola", "Ernst Kruijff", "Doug Bowman"],
            ),
            ("Dan Allosso & S.J. Allosso", &["Dan Allosso", "S.J. Allosso"]),
            ("reed", &[]),
            ("Meg", &[]),
            ("Vitalsource Download", &[]),
            ("Www.Yutou.Org", &[]),
        ] {
            assert_eq!(people(said), names, "{said}");
        }
    }

    #[test]
    fn names_say_who_wrote_what() {
        for (path, want) in [
            (
                "Operating System Concepts (Abraham Silberschatz, Peter B. Galvin etc.) (Z-Library).pdf",
                "Operating System Concepts | Abraham Silberschatz+Peter B. Galvin |  | ",
            ),
            (
                "Oyserman and Lewis Jr. - 2017 - Seeing the Destination AND the Path.pdf",
                "Seeing the Destination AND the Path | Oyserman+Lewis Jr. | 2017 | ",
            ),
            (
                "Sara Baase, Timothy M. Henry - A Gift of Fire_ Social, Legal Issues-Pearson (2017).pdf",
                "A Gift of Fire: Social, Legal Issues | Sara Baase+Timothy M. Henry | 2017 | ",
            ),
            (
                "Digital Design and Computer Architecture (2nd Ed)(gnv64).pdf",
                "Digital Design and Computer Architecture (2nd Ed) |  |  | ",
            ),
            ("introduction-to-algorithms-3rd-edition.pdf", "Introduction to algorithms 3rd edition |  |  | "),
            (
                "3d-user-interfaces-2nd-ed-0134034325-978-0134034324.pdf",
                "3d user interfaces 2nd ed |  |  | 9780134034324",
            ),
            ("The Tunnel Reader - eBook.pdf", "The Tunnel Reader |  |  | "),
            ("the-ultimate-guide-to-it_compress.pdf", "The ultimate guide to it |  |  | "),
            ("Make-it-Stick-OCR.pdf", "Make it Stick |  |  | "),
            ("planethongkong-davidbordwell-110111.pdf", "Planethongkong davidbordwell |  |  | "),
            ("Make_It_Stick.pdf", "Make It Stick |  |  | "),
        ] {
            let meta = guess(Path::new(path));
            let shown = [id::TITLE, id::AUTHOR, id::YEAR, id::ISBN].map(|id| get(&meta, id)).join(" | ");
            assert_eq!(shown, want, "{path}");
        }
    }

    #[test]
    fn the_copyright_page_says_which_book_it_is() {
        let page = "First published 2012\nCopyright © 2013, 2007 Elsevier\nISBN: 978-0-12-394424-5\nISBN-13: 978–0–07–352333–0\nISBN 0 521 77284 2 - ISBN\nISBN 978-0-12-394424-6";
        assert_eq!(isbns(page), ["9780123944245", "9780073523330", "9780521772846"], "the last has a digit wrong");
        assert_eq!(copyright_year(page), Some(2013));
        assert_eq!(copyright_year("Cover © someone/Shutterstock\nCopyright © 2018, 2013 John Wiley"), Some(2018));
        let path = Path::new("Fall 2020 Concepts of Programming Languages 12th Edition .pdf");
        let shouted = uncapitalized("CONCEPTS OF PROGRAMMING LANGUAGES", path);
        assert_eq!(shouted.as_deref(), Some("Concepts of Programming Languages"));
        assert_eq!(uncapitalized("Concepts of Programming", path), None);
        let more = "Also by them\nISBN 978-1-119-32091-3".to_owned();
        let meta = metadata("", "", 721, &["A title".into(), page.into(), more]);
        assert_eq!((meta[id::ISBN].len(), get(&meta, id::YEAR), item_type(&meta)), (3, "2013".into(), ItemType::Book));
        assert_eq!(item_type(&metadata("A Paper", "", 18, &[])), ItemType::Document);
    }

    #[test]
    fn the_first_pages_put_the_spaces_back_in_a_name() {
        let front = ["Planet\nHong Kong\nPopular Cinema and the\nArt of Entertainment\n\nDavid Bordwell".to_owned()];
        let (title, author) = confirmed("planethongkong-davidbordwell-110111", &front);
        assert_eq!((title.as_deref(), author.as_deref()), (Some("Planet Hong Kong"), Some("David Bordwell")));
        assert_eq!(confirmed("scan0001", &front), (None, None));
    }

    #[test]
    fn text_is_decoded_and_a_damaged_file_is_only_a_failure() {
        assert_eq!(decode(b"\xfe\xff\x00H\x00\xe9"), "Hé");
        assert_eq!(decode(b"Caf\xe9 &amp; bar\0"), "Café & bar");
        let failed: Result<(), Failure> = guarded(|| panic!("in the middle of it"));
        assert_eq!(failed, Err(Failure::File("The PDF is damaged.".into())));
    }
}
