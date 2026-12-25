//! What's marked in the book that's open: highlights, the notes on them, and the footnotes its own
//! text leads to. One of them at a time can have a card beside it.

use chapbook_reader::chapbook_core::{LOCATOR_VERSION, Locator, Rgba};
use chapbook_reader::{Mark, Note};
use veta_core::item::{Highlight, Item, ItemId};
use veta_core::property::id;
use veta_core::{COLORS, Marked};

use super::{MARGIN_X, Reader, SIZES, Sheet, Words};
use crate::palette;

/// Where something is on the pages, for putting what's about it beside it: its middle, its top and
/// its foot, in points of the area.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub x: f32,
    pub top: f32,
    pub foot: f32,
}

/// What there's a card of.
#[derive(Clone, Debug, PartialEq)]
pub enum Card {
    Highlight(ItemId),
    /// A footnote, shown where it's referred to.
    Note(Note),
}

/// Some characters of a part of the book.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Stretch {
    part: usize,
    start: u32,
    end: u32,
}

/// A highlight as the pages show it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Shown {
    id: ItemId,
    at: Stretch,
    color: usize,
    has_note: bool,
}

/// Which of the colors a highlight has.
pub fn color_of(item: &Item) -> usize {
    let name = item.value(id::COLOR).texts().first();
    COLORS.iter().position(|c| name.is_some_and(|n| n == c)).unwrap_or(0)
}

impl Reader {
    /// Takes the book's highlights as they are now.
    pub fn set_highlights<'a>(&mut self, items: impl Iterator<Item = &'a Item>) {
        let mut shown = Vec::new();
        for item in items {
            let Some(highlight) = &item.highlight else { continue };
            // Where one is never changes, and can take a while to find out.
            let at = match self.found.get(&item.id) {
                Some(at) => *at,
                None => {
                    let at = self.find(highlight);
                    self.found.insert(item.id, at);
                    at
                }
            };
            let (color, has_note) = (color_of(item), !item.value(id::NOTE).is_none());
            shown.extend(at.map(|at| Shown { id: item.id, at, color, has_note }));
        }
        if shown != self.highlights {
            self.highlights = shown;
            self.is_stale = true;
        }
    }

    /// Where a highlight is in this file, which may be another copy than it was made in.
    fn find(&self, highlight: &Highlight) -> Option<Stretch> {
        let words = serde_json::from_str::<Words>(&highlight.place).ok()?;
        let is_same = words.file == self.content;
        if let Some(end) = words.end.filter(|_| is_same && words.counted == LOCATOR_VERSION) {
            return Some(Stretch { part: words.part_index, start: words.at, end });
        }
        let near = self.session.find_place(&words.locator(), is_same);
        let (part, start, end) = self.session.find_words(&highlight.text, near)?;
        Some(Stretch { part, start, end })
    }

    /// Whether a highlight is in this copy of the book.
    pub fn has_highlight(&self, id: ItemId) -> bool {
        self.stretch(id).is_some()
    }

    fn stretch(&self, id: ItemId) -> Option<Stretch> {
        self.highlights.iter().find(|h| h.id == id).map(|h| h.at)
    }

    pub fn go_to_highlight(&mut self, id: ItemId) {
        if let Some(at) = self.stretch(id) {
            self.look_at(Locator::new(at.part, at.start));
        }
    }

    /// Goes to some words and selects them, for scenes and tests. Says whether they're there.
    pub fn select_words(&mut self, words: &str) -> bool {
        let Some((part, start, end)) = self.session.find_words(words, self.session.locator()) else { return false };
        self.look_at(Locator::new(part, start));
        // It's selected once it's known which page that is.
        let _ = self.session.frame();
        self.session.select_range(start, end);
        true
    }

    /// What's selected, with all of the words it cuts.
    fn selected_words(&self) -> Option<Stretch> {
        let (start, end) = self.session.selected_range()?;
        let part = self.session.spine();
        let (start, end) = self.session.whole_words(part, start, end);
        (start < end).then_some(Stretch { part, start, end })
    }

    /// The highlight that's selected again, word for word.
    pub fn selected_highlight(&self) -> Option<ItemId> {
        let at = self.selected_words()?;
        self.highlights.iter().find(|h| h.at == at).map(|h| h.id)
    }

    /// What's selected, as something to keep.
    pub fn to_mark(&self, color: &str) -> Option<Marked> {
        let Stretch { part, start, end } = self.selected_words()?;
        let place = self.session.place_of(Locator::new(part, start))?;
        let at = place.book_progression;
        Some(Marked {
            text: self.session.text_between(part, start, end),
            chapter: self.chapter_at(part, start),
            at,
            place: serde_json::to_string(&self.words(place, Some(end))).ok()?,
            color: color.to_owned(),
        })
    }

    /// The heading a character is under.
    fn chapter_at(&self, part: usize, at: u32) -> Option<String> {
        let here: Vec<usize> =
            (0..self.contents.len()).filter(|&n| self.contents[n].entry.spine_index == Some(part)).collect();
        let ids: Vec<&str> =
            here.iter().map(|&n| self.contents[n].entry.fragment.as_deref().unwrap_or_default()).collect();
        let starts = self.session.offsets_of_anchors(part, &ids);
        // One that says nothing of where is at the start.
        let before =
            here.iter().zip(starts).map(|(n, start)| (start.unwrap_or(0), *n)).filter(|(start, _)| *start <= at);
        let own = before.max().map(|(_, n)| self.contents[n].title.clone());
        own.or_else(|| self.chapter_of(Locator::new(part.checked_sub(1)?, 0)).map(str::to_owned))
    }

    /// Paints highlights under the text, on paper of this color.
    pub(super) fn paint_highlights(&mut self, paper: Rgba) {
        let marks = self.highlights.iter().map(|h| Mark {
            spine: h.at.part,
            start: h.at.start,
            end: h.at.end,
            color: on_paper(palette::HIGHLIGHTS[h.color], paper),
        });
        self.session.set_marks(marks.collect());
    }

    /// Finds where the card goes and where highlights with notes are, now that the pages are laid out.
    pub(super) fn place_marks(&mut self) {
        self.card_spot = match &self.card {
            Some(Card::Note(note)) => self.spot_of(note.start, note.end),
            Some(Card::Highlight(id)) => self
                .stretch(*id)
                .filter(|at| at.part == self.session.spine())
                .and_then(|at| self.spot_of(at.start, at.end)),
            None => None,
        };
        // What it's about is on another page now.
        if self.card_spot.is_none() {
            self.card = None;
        }
        let Some(zoom) = self.zoom() else { return };
        let (part, first) = (self.session.spine(), self.session.page());
        let noted = self.highlights.iter().filter(|h| h.has_note && h.at.part == part);
        let noted: Vec<(ItemId, usize, Stretch)> =
            noted.filter_map(|h| Some((h.id, self.session.page_of(h.at.start)?, h.at))).collect();
        self.notes.clear();
        for (id, page, at) in noted {
            let Some(sheet) = page.checked_sub(first).filter(|n| *n < self.sheets.len()) else { continue };
            let rects = self.session.on_page(sheet, |s| s.range_rects(at.start, at.end));
            let Some(line) = rects.and_then(|r| r.first().copied()) else { continue };
            // In the margin, at the height of its first line.
            let Sheet { x, size, .. } = &self.sheets[sheet];
            let y = (line.origin.y + line.size.h / 2.0) * zoom;
            self.notes.push((id, [x + size[0] - MARGIN_X / 2.0, y]));
        }
    }

    pub(super) fn zoom(&self) -> Option<f32> {
        Some(self.laid.as_ref()?.look.size.clamp(*SIZES.start(), *SIZES.end()))
    }

    /// Where some characters of this part are. Of a stretch over two pages it's the end.
    pub(super) fn spot_of(&mut self, start: u32, end: u32) -> Option<Spot> {
        let zoom = self.zoom()?;
        (0..self.sheets.len()).rev().find_map(|n| {
            let rects = self.session.on_page(n, |s| s.range_rects(start, end))?;
            let (first, last) = (rects.first()?, rects.last()?);
            Some(Spot {
                x: self.sheets[n].x + (last.origin.x + last.size.w / 2.0) * zoom,
                top: first.origin.y * zoom,
                foot: (last.origin.y + last.size.h) * zoom,
            })
        })
    }

    /// The highlight under a point of the area. Of several it's the shortest, which couldn't be
    /// pressed otherwise.
    pub fn highlight_at(&mut self, at: [f32; 2]) -> Option<ItemId> {
        let char = self.at_point(at, |s, x, y| s.char_at(x, y)).flatten()?;
        let part = self.session.spine();
        let holds = |h: &&Shown| h.at.part == part && (h.at.start..h.at.end).contains(&char);
        self.highlights.iter().filter(holds).min_by_key(|h| h.at.end - h.at.start).map(|h| h.id)
    }

    /// The footnote a link under a point leads to.
    pub fn note_at(&mut self, at: [f32; 2]) -> Option<Note> {
        self.at_point(at, |s, x, y| s.note_at(x, y)).flatten()
    }

    pub fn set_card(&mut self, card: Option<Card>) {
        if self.card != card {
            self.card = card;
            self.is_stale = true;
        }
    }

    pub fn card(&self) -> Option<(&Card, Spot)> {
        self.card.as_ref().zip(self.card_spot)
    }
}

/// A highlight's color, let into the paper so that text on it reads as well as beside it.
fn on_paper(hue: u32, paper: Rgba) -> Rgba {
    let light = 0.299 * f32::from(paper.r) + 0.587 * f32::from(paper.g) + 0.114 * f32::from(paper.b);
    let part = if light < 128.0 { 0.36 } else { 0.42 };
    let mix = |shift: u32, under: u8| {
        let over = ((hue >> shift) & 0xff) as f32;
        (over * part + f32::from(under) * (1.0 - part)).round() as u8
    };
    Rgba::new(mix(16, paper.r), mix(8, paper.g), mix(0, paper.b), 255)
}
