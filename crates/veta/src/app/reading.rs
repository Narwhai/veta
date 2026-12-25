//! Reading a book in Veta. Which one is open follows from the page that's shown, so every way to it and
//! from it keeps the place.

use std::path::Path;
use std::time::{Duration, Instant};

use rune::{Drag, Key, KeyEvent, Phase, TextEdit, Tx};
use veta_core::item::{File, FileId, Item, ItemId, Place};
use veta_core::property::id;
use veta_core::query::{Direction, Layout, Sort, View};
use veta_core::{Change, has_status, property::ItemType};

use super::editor::{Cell, Target};
use super::home::{FINISHED, IN_PROGRESS};
use super::{App, Page};
use crate::palette::Palette;
use crate::reader::{Card, Look, Reader, SIZES};

/// So many pages turned make a book begun. Fewer are only a look at it.
const BEGUN: usize = 3;
/// The next part is laid out once a page has been looked at for this long.
const SETTLED: Duration = Duration::from_millis(400);
/// After the window changed size, pages wait this long for more of that.
const RESIZED: Duration = Duration::from_millis(90);
/// How far a wheel or two fingers go for a page, in points.
const WHEEL: f32 = 60.0;
/// How wide cards of quotes are at first, in points.
const QUOTE_W: f32 = 250.0;
/// A press that moves less than this is one.
const SLIP: f32 = 4.0;

/// What shows beside the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Contents,
    Search,
    Highlights,
}

#[derive(Default)]
pub struct Reading {
    pub open: Option<Reader>,
    pub side: Option<Side>,
    /// The palette its pages were last painted with.
    palette: Option<Palette>,
    /// When the room for pages last changed, until they fit it.
    resized: Option<Instant>,
    /// How far a wheel has gone towards a page.
    wheel: f32,
    /// The place that was kept last, to not keep it again.
    kept: Option<f64>,
}

/// Whether Veta reads a file itself.
pub fn can_read(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("epub"))
}

impl App {
    /// The file Veta would read of an item: the one with the place in it, else the first.
    pub fn readable(&self, item: &Item) -> Option<FileId> {
        if !item.item_type.is_read() || !self.library.is_available(item) {
            return None;
        }
        let mut files = item.files.iter().filter(|f| f.missing_since.is_none() && can_read(&f.path));
        let first = files.next()?;
        let place = item.place.map(|p| p.file);
        Some(files.find(|f: &&File| Some(f.id) == place).unwrap_or(first).id)
    }

    /// Opens a book on the page it was left at.
    pub fn read(&mut self, id: ItemId) {
        self.go_to(Page::Reading(id));
        self.sync_book();
    }

    /// The same from its first page.
    pub fn read_again(&mut self, id: ItemId) {
        self.keep(|l| l.forget_place(id));
        self.library_changed();
        self.read(id);
    }

    /// Opens and closes books as the page says. Says whether it had to.
    fn sync_book(&mut self) -> bool {
        let wanted = match self.page {
            Page::Reading(id) => Some(id),
            _ => None,
        };
        if self.reading.open.as_ref().map(|r| r.item) == wanted {
            return false;
        }
        self.close_book();
        wanted.into_iter().for_each(|id| self.open_book(id));
        true
    }

    /// Paints the pages if they aren't how they should be. Says whether they weren't.
    fn draw_book(&mut self) -> bool {
        let Reading { open: Some(reader), palette: Some(p), .. } = &mut self.reading else { return false };
        // They can have changed anywhere in the app, so the pages follow the library.
        reader.set_highlights(self.library.highlights_in(reader.item));
        if !reader.is_stale(&self.prefs.look, p) {
            return false;
        }
        reader.draw(&self.prefs.look, p);
        self.page_turned();
        true
    }

    /// The room for pages, and the colors around them.
    pub fn set_book_area(&mut self, size: [f32; 2], scale: f32, p: Palette, tx: &mut Tx) {
        self.reading.palette = Some(p);
        let Some(reader) = &mut self.reading.open else { return };
        let is_first = !reader.has_area();
        // A window that's being dragged wider lays out once it's let be.
        if reader.set_area(size, scale) && !is_first {
            self.reading.resized = Some(Instant::now());
            tx.wake_after(RESIZED);
        }
        if self.reading.resized.is_none() {
            self.draw_book();
        }
    }

    /// Paints what has to be, and gets on with what can wait. Says whether anything on screen
    /// changed.
    pub(super) fn poll_reader(&mut self, tx: &mut Tx) -> bool {
        let mut changed = self.sync_book();
        match self.reading.resized.map(|at| RESIZED.checked_sub(at.elapsed())) {
            Some(Some(left)) => tx.wake_after(left),
            _ => {
                self.reading.resized = None;
                changed |= self.draw_book();
            }
        }
        let Some(reader) = &mut self.reading.open else { return changed };
        if reader.search_on() {
            tx.wake_after(Duration::from_millis(1));
            return true;
        }
        match SETTLED.checked_sub(reader.drawn_at.elapsed()) {
            Some(left) => tx.wake_after(left),
            None => _ = reader.prepare(),
        }
        changed
    }

    fn open_book(&mut self, id: ItemId) {
        let Some(item) = self.library.item(id) else { return };
        let opened = match self.readable(item).and_then(|file| item.files.iter().find(|f| f.id == file)) {
            Some(file) => Reader::open(id, file.id, file.content.to_string(), &file.path),
            None => Err(format!("{} isn't there to read. Is its drive connected?", item.title())),
        };
        match opened {
            Ok(mut reader) => {
                let place = item.place.filter(|p| p.file == reader.file).map(|p| p.at);
                match self.keep(|l| l.words_at_place(reader.file)).flatten().zip(place) {
                    Some((words, _)) => reader.restore(&words),
                    None => place.into_iter().for_each(|at| reader.start_at(at)),
                }
                (self.reading.open, self.reading.kept) = (Some(reader), place);
                self.keep(|l| l.mark_opened(id));
                self.library_changed();
            }
            Err(e) => {
                self.say(e);
                self.page = self.history.pop().unwrap_or(Page::View);
            }
        }
    }

    pub(super) fn close_book(&mut self) {
        self.keep_reading_place();
        if self.reading.open.is_some() {
            self.reading = Reading::default();
        }
    }

    /// After other pages came on screen.
    fn page_turned(&mut self) {
        let Some(reader) = self.reading.open.as_ref().filter(|r| r.turned > 0) else { return };
        if reader.is_at_end() && reader.is_turning {
            let id = reader.item;
            // Its last page isn't a place to come back to.
            self.reading.kept = Some(1.0);
            let is_done = self.library.item(id).is_none_or(|i| has_status(i, FINISHED) && i.place.is_none());
            if !is_done {
                self.finish_book(id);
            }
        } else {
            self.keep_reading_place();
        }
    }

    /// Keeps where a book is, once enough of it was read, and says it's in progress.
    fn keep_reading_place(&mut self) {
        // What someone only had a look at isn't where they are.
        let is_place = |r: &&Reader| !r.is_at_end() && !r.is_looking(BEGUN);
        let Some(reader) = self.reading.open.as_ref().filter(is_place) else { return };
        let Some(item) = self.library.item(reader.item) else { return };
        if reader.turned < BEGUN && item.place.is_none() {
            return;
        }
        let Some((at, words)) = reader.place().filter(|(at, _)| self.reading.kept != Some(*at)) else { return };
        let (id, file, is_new) = (reader.item, reader.file, item.place.is_none());
        let begins = !has_status(item, IN_PROGRESS) && !has_status(item, FINISHED);
        self.reading.kept = Some(at);
        self.keep(|l| l.set_place_in_text(Place { file, at }, &words));
        if begins && let Err(e) = self.change_status(&[id], Some(IN_PROGRESS)) {
            self.say(e.to_string());
        }
        if is_new || begins {
            self.library_changed();
        }
    }

    /// Does something with the book that's open.
    pub fn with_book(&mut self, act: impl FnOnce(&mut Reader)) {
        if let Some(reader) = &mut self.reading.open {
            act(reader);
        }
    }

    pub fn turn_page(&mut self, forward: bool) {
        self.close_card();
        self.with_book(|r| {
            r.unselect();
            r.turn(forward);
        });
    }

    pub fn change_look(&mut self, change: impl FnOnce(&mut Look)) {
        change(&mut self.prefs.look);
        self.prefs.save();
    }

    pub fn resize_text(&mut self, by: f32) {
        self.change_look(|look| {
            let size = ((look.size + by) * 100.0).round() / 100.0;
            look.size = size.clamp(*SIZES.start(), *SIZES.end());
        });
    }

    pub fn show_side(&mut self, side: Option<Side>) {
        self.reading.side = side;
        if side == Some(Side::Search)
            && let Some(reader) = &mut self.reading.open
        {
            reader.search.input = super::selected_text(&reader.search.input.text);
        }
    }

    pub fn follow_link(&mut self, link: &str, tx: &mut Tx) {
        if link.contains("://") || link.starts_with("mailto:") {
            if let Err(e) = tx.open_url(link) {
                self.say(format!("Couldn't open that link: {e:?}"));
            }
            return;
        }
        let Some(reader) = &mut self.reading.open else { return };
        if !reader.follow(link) {
            self.say("That link leads nowhere in this book.");
        }
    }

    /// A press on the pages turns them near an edge, follows a link, shows what's highlighted there or a
    /// footnote, or else lets go of what's selected. Dragging selects, and pressing twice selects a word.
    pub fn page_drag(&mut self, d: &mut Drag, tx: &mut Tx) {
        let starts = d.phase == Phase::Move && d.data == 0.0 && (d.dx.abs() >= SLIP || d.dy.abs() >= SLIP);
        let had_card = (starts || d.phase == Phase::Up).then(|| self.close_card()).flatten();
        let Some(reader) = &mut self.reading.open else { return };
        let (from, to) = ([d.start_x, d.start_y], [d.x, d.y]);
        let is_press = d.dx.abs() < SLIP && d.dy.abs() < SLIP;
        match d.phase {
            Phase::Down => d.data = 0.0,
            Phase::Move if is_press && d.data == 0.0 => {}
            Phase::Move => {
                if d.data == 0.0 {
                    d.data = 1.0;
                    reader.start_selecting(from);
                }
                reader.select_to(to);
            }
            Phase::Up if d.cancelled() => _ = reader.unselect(),
            Phase::Up if d.data != 0.0 => reader.stop_selecting(),
            Phase::Up if d.clicks >= 2 => reader.select_word(to),
            Phase::Up => {
                let had = reader.unselect() || had_card.is_some();
                if let Some(link) = reader.link_at(to) {
                    let Some(note) = reader.note_at(to) else { return self.follow_link(&link, tx) };
                    // Pressed again, it's put away.
                    let card = Card::Note(note);
                    return reader.set_card((had_card.as_ref() != Some(&card)).then_some(card));
                }
                if let Some(id) = reader.highlight_at(to) {
                    let card = Card::Highlight(id);
                    return reader.set_card((had_card.as_ref() != Some(&card)).then_some(card));
                }
                // The outer sixths turn the page, and so does whatever is beside it.
                let part = d.x / d.w.max(1.0);
                if !had && !(0.17..=0.83).contains(&part) {
                    self.turn_page(part > 0.5);
                }
            }
        }
    }

    pub fn page_wheel(&mut self, by: f32, is_precise: bool) {
        if !is_precise {
            // A notch is a page.
            return self.turn_page(by < 0.0);
        }
        if self.reading.wheel.signum() != by.signum() {
            self.reading.wheel = 0.0;
        }
        self.reading.wheel += by;
        if self.reading.wheel.abs() >= WHEEL {
            self.turn_page(self.reading.wheel < 0.0);
            self.reading.wheel = 0.0;
        }
    }

    /// The keys while a book is open.
    pub(super) fn reader_key(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        let (m, is_command) = (ev.mods, ev.mods.cmd || ev.mods.ctrl);
        let Some(reader) = &mut self.reading.open else { return false };
        match &ev.key {
            Key::Escape if reader.card().is_some() => _ = self.close_card(),
            Key::Escape if reader.unselect() => {}
            Key::Escape if self.reading.side.is_some() => self.reading.side = None,
            Key::Left if m.alt => _ = reader.go_back() || self.leave(tx),
            Key::Command('c') if reader.has_selected() => tx.copy(reader.selected().unwrap_or_default()),
            Key::Command('f') => self.show_side(Some(Side::Search)),
            Key::Command('g') => reader.step_hit(!m.shift),
            Key::Command('=' | '+') => self.resize_text(0.05),
            Key::Command('-') => self.resize_text(-0.05),
            Key::Command('0') => self.change_look(|look| look.size = Look::default().size),
            Key::Home if is_command => reader.go_to_progress(0.0),
            Key::End if is_command => reader.go_to_progress(1.0),
            _ if is_command || m.alt => return false,
            Key::Right | Key::Down | Key::PageDown => self.turn_page(true),
            Key::Left | Key::Up | Key::PageUp => self.turn_page(false),
            Key::Home => reader.go_to_chapter(false),
            Key::End => reader.go_to_chapter(true),
            Key::Text(key) => match key.as_str() {
                " " => self.turn_page(!m.shift),
                "/" => self.show_side(Some(Side::Search)),
                "t" => self.toggle_contents(),
                "h" if reader.has_selected() => _ = self.highlight_selected(None),
                "h" => self.toggle_highlights(),
                "n" if reader.has_selected() => self.note_down(tx),
                _ => return false,
            },
            _ => return false,
        }
        true
    }

    /// A field can outlive the book by one event, like the editor's.
    pub fn search_input(&mut self) -> &mut TextEdit {
        self.reading.open.as_mut().map_or(&mut self.closed_input, |r| &mut r.search.input)
    }

    pub fn toggle_contents(&mut self) {
        self.reading.side = (self.reading.side != Some(Side::Contents)).then_some(Side::Contents);
    }

    pub fn toggle_highlights(&mut self) {
        self.reading.side = (self.reading.side != Some(Side::Highlights)).then_some(Side::Highlights);
    }

    // Highlights

    /// Highlights what's selected, in the color used last unless there's one said. The same words again
    /// only get the color.
    pub fn highlight_selected(&mut self, color: Option<&str>) -> Option<ItemId> {
        if let Some(color) = color.filter(|c| *c != self.prefs.color) {
            self.prefs.color = color.to_owned();
            self.prefs.save();
        }
        let reader = self.reading.open.as_mut()?;
        let (again, marked, file) = (reader.selected_highlight(), reader.to_mark(&self.prefs.color)?, reader.file);
        reader.unselect();
        if let Some(id) = again {
            color.into_iter().for_each(|color| self.recolor(id, color));
            return Some(id);
        }
        let (id, _) = self.keep(|l| l.highlight(file, marked))?;
        self.library_changed();
        Some(id)
    }

    /// Highlights what's selected and opens its note.
    pub fn note_down(&mut self, tx: &mut Tx) {
        if let Some(id) = self.highlight_selected(None) {
            self.edit_note(id, tx);
        }
    }

    pub fn edit_note(&mut self, highlight: ItemId, tx: &mut Tx) {
        self.with_book(|r| r.set_card(Some(Card::Highlight(highlight))));
        self.edit_cell(Target::Item(highlight), Cell::Value(id::NOTE.into()));
        tx.focus("property-input", true);
    }

    pub fn recolor(&mut self, highlight: ItemId, color: &str) {
        self.prefs.color = color.to_owned();
        self.prefs.save();
        self.write(Target::Item(highlight), &id::COLOR.into(), Change::Set(&[color.to_owned()]));
    }

    /// Puts the card beside the page away, keeping what was typed on it. Gives back what it was of.
    pub fn close_card(&mut self) -> Option<Card> {
        let card = self.reading.open.as_ref()?.card()?.0.clone();
        if let Card::Highlight(id) = card
            && self.editor.as_ref().is_some_and(|e| e.target == Target::Item(id))
        {
            self.close_editor();
        }
        self.with_book(|r| r.set_card(None));
        Some(card)
    }

    pub fn remove_highlights(&mut self, items: &[ItemId]) {
        self.close_card();
        let Some(before) = self.keep(|l| l.remove_highlights(items)) else { return };
        let text = match before.items {
            0 => return,
            1 => "Removed the highlight.".to_owned(),
            n => format!("Removed {n} highlights."),
        };
        self.library_changed();
        self.offer_undo(text, vec![before]);
    }

    /// Goes to a highlight in its book, opening that if it isn't. Where someone was in it stays.
    pub fn read_at(&mut self, highlight: ItemId) {
        let Some(book) = self.library.item(highlight).and_then(|h| Some(h.highlight.as_ref()?.book)) else { return };
        if self.page != Page::Reading(book) {
            self.read(book);
        }
        self.close_card();
        let Some(reader) = self.reading.open.as_mut().filter(|r| r.item == book) else { return };
        reader.set_highlights(self.library.highlights_in(book));
        if reader.has_highlight(highlight) {
            reader.go_to_highlight(highlight);
        } else {
            self.say("Those words aren't in this copy of the book.");
        }
    }

    /// Opens a book with its highlights beside it.
    pub fn read_highlights(&mut self, book: ItemId) {
        self.read(book);
        if self.reading.open.is_some() {
            self.reading.side = Some(Side::Highlights);
        }
    }

    /// Copies a book's highlights with their notes, as Markdown.
    pub fn copy_highlights(&mut self, book: ItemId, tx: &mut Tx) {
        let count = self.library.highlights_in(book).count();
        tx.copy(self.library.highlights_as_markdown(book));
        self.say(format!("Copied {count} highlight{} as Markdown.", if count == 1 { "" } else { "s" }));
    }

    /// Makes a view of all highlights with the first one, once.
    pub(super) fn welcome_highlights(&mut self) {
        if self.prefs.highlights || self.library.highlights().is_empty() {
            return;
        }
        self.prefs.highlights = true;
        self.prefs.save();
        if self.views.iter().any(|v| v.types == [ItemType::Highlight]) {
            return;
        }
        let view = View {
            layout: Layout::Grid,
            card_size: Some(QUOTE_W),
            sorts: vec![Sort { property: id::ADDED.into(), direction: Direction::Desc }],
            ..View::new(ItemType::Highlight.plural(), [ItemType::Highlight])
        };
        self.keep(|l| l.save_view(view.clone()));
        self.views.push(view);
    }

    fn leave(&mut self, tx: &mut Tx) -> bool {
        self.go_back(tx);
        true
    }
}
