//! A book that's open for reading. Chapbook lays it out and paints its pages; this decides how large
//! they are and how they look, turns them, one or two at a time, and says where they are.

mod marks;

use std::collections::HashMap;
use std::path::Path;
use std::time::Instant;

use chapbook_reader::chapbook_core::{
    EdgeSizes, Faces, FontSource, GenericFamilies, Generics, LayeredLocator, Locator, PageMetrics, Quote,
    ReadingSettings, Rgba, Size, Theme, TocEntry,
};
use chapbook_reader::{SearchHit, Session, SessionConfig, SettingsScope};
use rune::{Color, Pixels, TextEdit};
use serde::{Deserialize, Serialize};
use veta_core::item::{FileId, ItemId};

use crate::palette::Palette;
pub use marks::{Card, Spot, color_of};

/// The faces that come with Veta, so a page looks right on a machine without good ones.
const SERIF: &str = "Literata";
const FACES: [&[u8]; 2] =
    [include_bytes!("../assets/fonts/Literata.ttf"), include_bytes!("../assets/fonts/Literata-Italic.ttf")];
/// Typefaces for reading, offered where they're installed.
const READING_FACES: [&str; 31] = [
    "Atkinson Hyperlegible",
    "Baskerville",
    "Bookerly",
    "Cardo",
    "Charis SIL",
    "Charter",
    "Crimson Pro",
    "Crimson Text",
    "DejaVu Serif",
    "EB Garamond",
    "Georgia",
    "Gentium Book Plus",
    "Helvetica Neue",
    "Hoefler Text",
    "IBM Plex Serif",
    "Inter",
    "Iowan Old Style",
    "Libertinus Serif",
    "Libre Baskerville",
    "Libre Caslon Text",
    "Liberation Serif",
    "Lora",
    "Merriweather",
    "Noto Sans",
    "Noto Serif",
    "OpenDyslexic",
    "PT Serif",
    "Palatino",
    "Segoe UI",
    "Source Serif 4",
    "Times New Roman",
];
/// What books take the text's size for, in their own pixels.
const BASE: f32 = 16.0;
/// Around a page's text, in points: over and under it, at its sides, and between two pages.
const MARGIN_Y: f32 = 30.0;
const MARGIN_X: f32 = 36.0;
/// Two pages face each other from this width on, in points.
const FACING_FROM: f32 = 1060.0;
/// A search stops after so many.
const MOST_HITS: usize = 500;

/// How pages look, in every book.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    /// How large everything is, against how the book has it.
    pub size: f32,
    /// A typeface, or the book's own.
    pub font: Option<String>,
    /// The height of a line in font sizes, or the book's own.
    pub spacing: Option<f32>,
    pub width: Width,
    pub facing: Facing,
    pub paper: Paper,
    pub is_justified: bool,
    pub has_book_styles: bool,
}

impl Default for Look {
    fn default() -> Look {
        Look {
            size: 1.15,
            font: None,
            spacing: None,
            width: Width::default(),
            facing: Facing::default(),
            paper: Paper::default(),
            is_justified: false,
            has_book_styles: true,
        }
    }
}

pub const SIZES: std::ops::RangeInclusive<f32> = 0.7..=2.5;

/// How long lines get.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Width {
    Narrow,
    #[default]
    Medium,
    Wide,
}

impl Width {
    /// In font sizes. About 33 has 65 to 75 letters.
    fn measure(self) -> f32 {
        match self {
            Width::Narrow => 27.0,
            Width::Medium => 34.0,
            Width::Wide => 46.0,
        }
    }
}

/// How many pages show side by side.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Facing {
    /// Two where there's room.
    #[default]
    Auto,
    One,
    Two,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Paper {
    /// Veta's own colors, light or dark.
    #[default]
    Veta,
    White,
    Sepia,
    Night,
}

impl Paper {
    pub const ALL: [Paper; 4] = [Paper::Veta, Paper::White, Paper::Sepia, Paper::Night];

    pub fn name(self) -> &'static str {
        match self {
            Paper::Veta => "As Veta",
            Paper::White => "White",
            Paper::Sepia => "Sepia",
            Paper::Night => "Night",
        }
    }

    /// The page and its text.
    pub fn colors(self, p: &Palette) -> (Color, Color) {
        let theme = self.theme(p);
        (color(theme.background()), color(theme.foreground()))
    }

    fn theme(self, p: &Palette) -> Theme {
        match self {
            // Text as dark or light as it gets is tiring over hours. Mixing is by light, of which a
            // little shows more in the dark ink of a light page.
            Paper::Veta => Theme::Own {
                background: rgba(p.bg),
                foreground: rgba(p.tx.mix(p.bg, if p.dark { 0.1 } else { 0.008 })),
                link: rgba(p.accent),
                dark: p.dark,
            },
            Paper::White => Theme::Own {
                background: Rgba::WHITE,
                foreground: Rgba::new(20, 20, 20, 255),
                link: Rgba::new(21, 95, 202, 255),
                dark: false,
            },
            Paper::Sepia => Theme::Sepia,
            Paper::Night => Theme::Own {
                background: Rgba::new(0, 0, 0, 255),
                foreground: Rgba::new(176, 176, 176, 255),
                link: Rgba::new(122, 162, 220, 255),
                dark: true,
            },
        }
    }
}

fn rgba(c: Color) -> Rgba {
    let byte = |v: f32| (rune::color::srgb_encode(v.clamp(0.0, 1.0)) * 255.0).round() as u8;
    Rgba::new(byte(c.r), byte(c.g), byte(c.b), 255)
}

fn color(c: Rgba) -> Color {
    let channel = |v: u8| rune::color::srgb_decode(f32::from(v) / 255.0);
    Color { r: channel(c.r), g: channel(c.g), b: channel(c.b), a: 1.0 }
}

/// A line of the contents.
pub struct Heading {
    pub title: String,
    pub depth: usize,
    entry: TocEntry,
}

/// A page on screen: where it is in the area for them, in points.
pub struct Sheet {
    pub pixels: Pixels,
    pub x: f32,
    pub size: [f32; 2],
}

#[derive(Default)]
pub struct Search {
    pub input: TextEdit,
    /// What was looked for last.
    query: String,
    pub hits: Vec<SearchHit>,
    /// The part of the book to look through next, while it's running.
    next: Option<usize>,
    /// The one that was gone to.
    pub at: Option<usize>,
}

impl Search {
    pub fn is_running(&self) -> bool {
        self.next.is_some()
    }

    pub fn has_asked(&self) -> bool {
        !self.query.is_empty()
    }
}

/// What a place is kept as: which part of the book, how far into it, and the words around it, by which
/// it's found again in another edition.
#[derive(Serialize, Deserialize)]
struct Words {
    /// The very file, by its content. In that, characters are counted alike.
    file: String,
    part: String,
    part_index: usize,
    at: u32,
    counted: u32,
    before: String,
    after: String,
    in_part: f64,
    in_book: f64,
    /// The character a highlight ends at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    end: Option<u32>,
}

impl Words {
    fn locator(self) -> LayeredLocator {
        LayeredLocator {
            spine_href: self.part,
            spine_index: self.part_index,
            char_offset: self.at,
            locator_version: self.counted,
            quote: Quote { prefix: self.before, exact: String::new(), suffix: self.after },
            spine_fraction: self.in_part,
            book_progression: self.in_book,
        }
    }
}

/// What the pages were last laid out for.
#[derive(Clone, PartialEq)]
struct Laid {
    area: [f32; 2],
    scale: f32,
    look: Look,
    theme: Theme,
}

pub struct Reader {
    pub item: ItemId,
    pub file: FileId,
    content: String,
    session: Session,
    pub contents: Vec<Heading>,
    /// The line of the contents the page is under.
    pub heading: Option<usize>,
    /// The room there is for pages, in points, and pixels to a point.
    area: Option<([f32; 2], f32)>,
    laid: Option<Laid>,
    pub sheets: Vec<Sheet>,
    is_stale: bool,
    /// Pages turned since it was opened.
    pub turned: usize,
    /// How many had been when it went somewhere for a look: a note, a highlight.
    looked: Option<usize>,
    /// Whether the last thing done was turning a page on, and not going somewhere.
    pub is_turning: bool,
    pub search: Search,
    /// The part that was laid out ahead, so it's done once.
    prepared: Option<usize>,
    pub drawn_at: Instant,
    /// The link under the pointer.
    pub link: Option<String>,
    /// Where the selected text is, once it's all selected.
    pub selection: Option<Spot>,
    pub is_selecting: bool,
    highlights: Vec<marks::Shown>,
    /// Where each highlight is in this copy, or none if it isn't.
    found: HashMap<ItemId, Option<marks::Stretch>>,
    /// Highlights on screen that have a note, and where in the area to say so.
    pub notes: Vec<(ItemId, [f32; 2])>,
    card: Option<Card>,
    card_spot: Option<Spot>,
}

impl Reader {
    pub fn open(item: ItemId, file: FileId, content: String, path: &Path) -> Result<Reader, String> {
        let session = Session::open_with(path.to_owned(), SessionConfig::new(fonts()))
            .map_err(|e| format!("Can't open {}: {e}", path.file_name().unwrap_or_default().to_string_lossy()))?;
        let mut contents = Vec::new();
        flatten(session.toc(), 0, &mut contents);
        Ok(Reader {
            item,
            file,
            content,
            session,
            contents,
            heading: None,
            area: None,
            laid: None,
            sheets: Vec::new(),
            is_stale: true,
            turned: 0,
            looked: None,
            is_turning: false,
            search: Search::default(),
            prepared: None,
            drawn_at: Instant::now(),
            link: None,
            selection: None,
            is_selecting: false,
            highlights: Vec::new(),
            found: HashMap::new(),
            notes: Vec::new(),
            card: None,
            card_spot: None,
        })
    }

    /// The typefaces to choose from.
    pub fn faces(&self) -> Vec<String> {
        let installed = self.session.font_families();
        let mut faces = vec![SERIF.to_owned()];
        faces.extend(READING_FACES.iter().filter(|f| installed.iter().any(|i| i == *f)).map(|f| (*f).to_owned()));
        faces
    }

    // Drawing

    /// Takes the room there is for pages. Says whether that changed.
    pub fn set_area(&mut self, size: [f32; 2], scale: f32) -> bool {
        let area = ([size[0].round(), size[1].round()], scale);
        self.area.replace(area) != Some(area)
    }

    pub fn has_area(&self) -> bool {
        self.area.is_some()
    }

    /// The room there is, in points.
    pub fn size(&self) -> [f32; 2] {
        self.area.map_or([0.0; 2], |(size, _)| size)
    }

    /// Whether what's on screen isn't how it should be.
    pub fn is_stale(&self, look: &Look, p: &Palette) -> bool {
        self.is_stale || self.wanted(look, p).is_some_and(|wanted| self.laid.as_ref() != Some(&wanted))
    }

    fn wanted(&self, look: &Look, p: &Palette) -> Option<Laid> {
        let (area, scale) = self.area?;
        Some(Laid { area, scale, look: look.clone(), theme: look.paper.theme(p) })
    }

    /// Lays the pages out if they have to be, and paints those that show.
    pub fn draw(&mut self, look: &Look, p: &Palette) {
        let Some(wanted) = self.wanted(look, p) else { return };
        let ([w, h], scale) = (wanted.area, wanted.scale);
        let facing = match look.facing {
            Facing::One => 1,
            Facing::Two => 2,
            Facing::Auto if w >= FACING_FROM && w > h => 2,
            Facing::Auto => 1,
        };
        // Everything is as many times larger, so a book that says its sizes in points follows too.
        let zoom = look.size.clamp(*SIZES.start(), *SIZES.end());
        let page_w = (w / facing as f32).min(look.width.measure() * BASE * zoom + 2.0 * MARGIN_X).floor();
        if page_w < 60.0 || h < 60.0 {
            return;
        }
        if self.laid.as_ref() != Some(&wanted) {
            let settings = ReadingSettings {
                base_font_px: BASE,
                line_height: look.spacing.unwrap_or(1.5),
                force_line_height: look.spacing.is_some(),
                hyphenate: look.is_justified,
                justify: look.is_justified,
                publisher_styles: look.has_book_styles,
                font_family: look.font.clone(),
                theme: wanted.theme,
            };
            self.session.set_settings(settings, SettingsScope::Global);
            let margins = EdgeSizes {
                top: MARGIN_Y / zoom,
                bottom: MARGIN_Y / zoom,
                left: MARGIN_X / zoom,
                right: MARGIN_X / zoom,
            };
            let size = Size::new(page_w / zoom, h / zoom);
            self.session.set_metrics(PageMetrics::new(size, margins, scale * zoom));
            self.laid = Some(wanted);
            self.prepared = None;
        }
        self.paint_highlights(look.paper.theme(p).background());
        // The first look at it settles where a jump led.
        let _ = self.session.frame();
        if facing == 2 && self.session.page() % 2 == 1 {
            // Turning lets go of what's selected, which can be on the right one.
            let selected = self.session.selected_range();
            self.session.prev_page();
            selected.into_iter().for_each(|(start, end)| self.session.select_range(start, end));
        }
        let left = ((w - page_w * facing as f32) / 2.0).floor();
        let mut sheets = Vec::new();
        for n in 0..facing {
            let Some(Some(page)) = self.session.on_page(n, |s| s.render()) else { continue };
            let (pw, ph) = (page.width(), page.height());
            let pixels = Pixels::from_rgba(pw, ph, page.take());
            let x = left + page_w * n as f32;
            sheets.push(Sheet { pixels, x, size: [pw as f32 / scale, ph as f32 / scale] });
        }
        self.sheets = sheets;
        self.is_stale = false;
        self.drawn_at = Instant::now();
        self.heading = self.find_heading();
        let selected = self.session.selected_range().filter(|_| !self.is_selecting);
        self.selection = selected.and_then(|(start, end)| self.spot_of(start, end));
        self.place_marks();
    }

    /// Lays the next part out while nothing else is going on, so turning into it takes no time. Says
    /// whether there was something to do.
    pub fn prepare(&mut self) -> bool {
        let next = self.session.spine() + 1;
        if self.prepared == Some(next) || self.laid.is_none() {
            return false;
        }
        self.prepared = Some(next);
        self.session.prepare(next)
    }

    // Moving

    fn facing(&self) -> usize {
        // The last page of a part can be alone.
        match self.laid.as_ref().map(|l| (l.look.facing, l.area)) {
            Some((Facing::Two, _)) => 2,
            Some((Facing::Auto, [w, h])) if w >= FACING_FROM && w > h => 2,
            _ => 1,
        }
    }

    /// To the next pages or those before. Says whether there were any.
    pub fn turn(&mut self, forward: bool) -> bool {
        let part = self.session.spine();
        let step = |s: &mut Session| if forward { s.next_page() } else { s.prev_page() };
        if !step(&mut self.session) {
            return false;
        }
        // A part starts on a left page, as a chapter does. `draw` sees to it going back.
        if forward && self.facing() == 2 && self.session.spine() == part {
            step(&mut self.session);
        }
        self.turned += 1;
        (self.is_turning, self.is_stale) = (forward, true);
        true
    }

    fn go_to(&mut self, at: Locator) {
        self.session.goto(at);
        self.has_gone(false);
    }

    /// Goes somewhere for a look, which isn't where someone is in the book.
    fn look_at(&mut self, at: Locator) {
        self.session.goto(at);
        self.has_gone(true);
    }

    /// After going anywhere but to the next page or the one before.
    fn has_gone(&mut self, is_look: bool) {
        self.looked = is_look.then_some(self.turned);
        (self.is_turning, self.is_stale) = (false, true);
    }

    /// Whether it's only at what it went to have a look at. Reading on from there makes it the place.
    pub fn is_looking(&self, begun: usize) -> bool {
        self.looked.is_some_and(|since| self.turned < since + begun)
    }

    pub fn go_to_heading(&mut self, n: usize) {
        if let Some(heading) = self.contents.get(n) {
            self.session.goto_toc(&heading.entry);
            self.has_gone(false);
        }
    }

    /// To the start of the chapter, or of the one before when it's there already.
    pub fn go_to_chapter(&mut self, forward: bool) {
        let at = self.heading.map_or(0, |n| n as isize);
        let to = if forward { at + isize::from(self.heading.is_some()) } else { at - 1 };
        if (0..self.contents.len() as isize).contains(&to) {
            self.go_to_heading(to as usize);
        }
    }

    /// Opens so far through the book.
    pub fn start_at(&mut self, progress: f64) {
        self.session.start_at(self.session.at_progress(progress));
        self.is_stale = true;
    }

    /// So far through the book, from 0 to 1.
    pub fn go_to_progress(&mut self, progress: f32) {
        self.go_to(self.session.at_progress(f64::from(progress)));
    }

    /// Back to where a link or the contents were followed from.
    pub fn go_back(&mut self) -> bool {
        if !self.session.back() {
            return false;
        }
        self.has_gone(self.session.can_go_back());
        true
    }

    pub fn can_go_back(&self) -> bool {
        self.session.can_go_back()
    }

    pub fn follow(&mut self, link: &str) -> bool {
        let is_there = self.session.follow_link(link);
        if is_there {
            self.has_gone(true);
        }
        is_there
    }

    // Where it is

    pub fn progress(&self) -> f64 {
        if self.is_at_end() { 1.0 } else { self.session.progress() }
    }

    pub fn is_at_end(&self) -> bool {
        !self.sheets.is_empty() && self.session.spine() + 1 == self.session.spine_len() && self.pages_left() == Some(0)
    }

    /// Pages after those on screen, in this part of the book.
    pub fn pages_left(&self) -> Option<usize> {
        let count = self.session.laid_pages()?;
        Some(count.saturating_sub(self.session.page() + self.sheets.len().max(1)))
    }

    /// Where each part starts, from 0 to 1, for those the contents name.
    pub fn starts(&self) -> Vec<f32> {
        let mut parts: Vec<usize> = self.contents.iter().filter_map(|h| h.entry.spine_index).collect();
        parts.dedup();
        parts.into_iter().map(|part| self.session.progress_of(Locator::new(part, 0)) as f32).collect()
    }

    fn find_heading(&self) -> Option<usize> {
        let (part, page) = (self.session.spine(), self.session.page() + self.sheets.len().saturating_sub(1));
        let is_behind = |entry: &TocEntry| match entry.spine_index {
            Some(at) if at == part => {
                let on = entry.fragment.as_deref().and_then(|id| self.session.page_of_anchor(id));
                on.is_none_or(|on| on <= page)
            }
            Some(at) => at < part,
            None => false,
        };
        // Contents aren't always in the book's order, so it's the one furthest on.
        let place = |n: usize| {
            let entry = &self.contents[n].entry;
            let on = entry.fragment.as_deref().and_then(|id| self.session.page_of_anchor(id));
            (entry.spine_index, on.filter(|_| entry.spine_index == Some(part)), n)
        };
        (0..self.contents.len()).filter(|&n| is_behind(&self.contents[n].entry)).max_by_key(|&n| place(n))
    }

    /// The chapter something is in.
    pub fn chapter_of(&self, at: Locator) -> Option<&str> {
        let before = self.contents.iter().filter(|h| h.entry.spine_index.is_some_and(|part| part <= at.spine_index));
        before.max_by_key(|h| h.entry.spine_index).map(|h| h.title.as_str())
    }

    /// How far through the book it is, and what finds this page again.
    pub fn place(&self) -> Option<(f64, String)> {
        let place = self.session.place_of(self.session.locator())?;
        let at = place.book_progression;
        Some((at, serde_json::to_string(&self.words(place, None)).ok()?))
    }

    fn words(&self, place: LayeredLocator, end: Option<u32>) -> Words {
        Words {
            file: self.content.clone(),
            part: place.spine_href,
            part_index: place.spine_index,
            at: place.char_offset,
            counted: place.locator_version,
            before: place.quote.prefix,
            after: place.quote.suffix,
            in_part: place.spine_fraction,
            in_book: place.book_progression,
            end,
        }
    }

    /// Goes to a place that was kept, without a way back from it.
    pub fn restore(&mut self, words: &str) {
        let Ok(words) = serde_json::from_str::<Words>(words) else { return };
        let is_same = words.file == self.content;
        let at = self.session.find_place(&words.locator(), is_same);
        self.session.start_at(at);
        self.is_stale = true;
    }

    // The text

    /// The page under a point of the area, and the point on it, in the book's own pixels.
    fn on_sheet(&self, at: [f32; 2]) -> Option<(usize, f32, f32)> {
        let zoom = self.zoom()?;
        let from = |s: &Sheet| (at[0] - s.x - s.size[0] / 2.0).abs();
        let nearest =
            (0..self.sheets.len()).min_by(|a, b| from(&self.sheets[*a]).total_cmp(&from(&self.sheets[*b])))?;
        Some((nearest, (at[0] - self.sheets[nearest].x) / zoom, at[1] / zoom))
    }

    fn at_point<T>(&mut self, at: [f32; 2], f: impl FnOnce(&mut Session, f32, f32) -> T) -> Option<T> {
        let (sheet, x, y) = self.on_sheet(at)?;
        self.session.on_page(sheet, |s| f(s, x, y))
    }

    pub fn link_at(&mut self, at: [f32; 2]) -> Option<String> {
        self.at_point(at, |s, x, y| s.link_at(x, y)).flatten()
    }

    pub fn start_selecting(&mut self, at: [f32; 2]) {
        self.is_selecting = true;
        self.at_point(at, |s, x, y| s.selection_begin(x, y));
        self.is_stale = true;
    }

    pub fn select_to(&mut self, at: [f32; 2]) {
        self.at_point(at, |s, x, y| s.selection_drag(x, y));
        self.is_stale = true;
    }

    pub fn stop_selecting(&mut self) {
        self.is_selecting = false;
        self.is_stale = true;
    }

    pub fn select_word(&mut self, at: [f32; 2]) {
        self.at_point(at, |s, x, y| s.select_word_at(x, y));
        self.is_stale = true;
    }

    pub fn has_selected(&self) -> bool {
        self.session.selected_range().is_some()
    }

    /// The selected text, with a blank line between paragraphs.
    pub fn selected(&self) -> Option<String> {
        let (start, end) = self.session.selected_range()?;
        Some(self.session.text_between(self.session.spine(), start, end)).filter(|t| !t.is_empty())
    }

    pub fn unselect(&mut self) -> bool {
        let had = self.session.selected_range().is_some();
        self.session.selection_clear();
        self.is_selecting = false;
        self.is_stale |= had;
        had
    }

    // Searching

    /// Starts looking for what's typed, from the beginning.
    pub fn start_search(&mut self) {
        let query = self.search.input.text.trim().to_owned();
        if query == self.search.query {
            return;
        }
        self.search.hits.clear();
        (self.search.at, self.search.next) = (None, (query.chars().count() >= 2).then_some(0));
        self.search.query = query;
    }

    /// Looks through a few more parts of the book. Says whether it did.
    pub fn search_on(&mut self) -> bool {
        let Some(mut part) = self.search.next else { return false };
        let since = Instant::now();
        while part < self.session.spine_len() && since.elapsed().as_millis() < 8 {
            let hits = self.session.search_unit(part, &self.search.query);
            self.search.hits.extend(hits);
            part += 1;
        }
        self.search.hits.truncate(MOST_HITS);
        let is_done = part >= self.session.spine_len() || self.search.hits.len() >= MOST_HITS;
        self.search.next = (!is_done).then_some(part);
        true
    }

    pub fn go_to_hit(&mut self, n: usize) {
        let Some((at, end)) = self.search.hits.get(n).map(|h| (h.locator, h.end)) else { return };
        self.search.at = Some(n);
        self.look_at(at);
        // Selected once it's known which page that is.
        let _ = self.session.frame();
        self.session.select_range(at.char_offset, end);
    }

    /// To the next thing found or the one before. The first time it's the first from here on.
    pub fn step_hit(&mut self, forward: bool) {
        let count = self.search.hits.len();
        if count == 0 {
            return;
        }
        let here = self.session.locator();
        let to = match self.search.at {
            Some(at) if forward => (at + 1) % count,
            Some(at) => (at + count - 1) % count,
            None => self.search.hits.iter().position(|h| h.locator >= here).unwrap_or(0),
        };
        self.go_to_hit(to);
    }
}

fn flatten(entries: &[TocEntry], depth: usize, into: &mut Vec<Heading>) {
    for entry in entries {
        let title = entry.label.split_whitespace().collect::<Vec<_>>().join(" ");
        if !title.is_empty() {
            let own = TocEntry { children: Vec::new(), ..entry.clone() };
            into.push(Heading { title, depth, entry: own });
        }
        flatten(&entry.children, depth + 1, into);
    }
}

fn fonts() -> FontSource {
    let bytes = FACES.iter().map(|face| Faces::Bytes((*face).into()));
    let families = GenericFamilies {
        serif: SERIF.into(),
        sans_serif: "Inter, Noto Sans, Helvetica Neue, Segoe UI, DejaVu Sans, Liberation Sans, Arial".into(),
        monospace: "JetBrains Mono, DejaVu Sans Mono, Menlo, Consolas, Noto Sans Mono, Liberation Mono".into(),
        cursive: SERIF.into(),
        fantasy: SERIF.into(),
    };
    FontSource {
        faces: std::iter::once(Faces::Host).chain(bytes).collect(),
        generics: Generics::Explicit(families),
        ..FontSource::host()
    }
}
