//! Reading a book in Veta. Which one is open follows from the page that's shown, so every way to it and
//! from it keeps the place.

use std::path::Path;
use std::time::{Duration, Instant};

use rune::{Drag, Key, KeyEvent, Phase, TextEdit, Tx};
use veta_core::has_status;
use veta_core::item::{File, FileId, Item, ItemId, Place};

use super::home::{FINISHED, IN_PROGRESS};
use super::{App, Page};
use crate::palette::Palette;
use crate::reader::{Look, Reader, SIZES};

/// So many pages turned make a book begun. Fewer are only a look at it.
const BEGUN: usize = 3;
/// The next part is laid out once a page has been looked at for this long.
const SETTLED: Duration = Duration::from_millis(400);
/// After the window changed size, pages wait this long for more of that.
const RESIZED: Duration = Duration::from_millis(90);
/// How far a wheel or two fingers go for a page, in points.
const WHEEL: f32 = 60.0;
/// A press that moves less than this is one.
const SLIP: f32 = 4.0;

/// What shows beside the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Contents,
    Search,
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
        if reader.is_at_end() {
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
        let Some(reader) = self.reading.open.as_ref().filter(|r| !r.is_at_end()) else { return };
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

    /// A press on the pages turns them near an edge, follows a link, or else lets go of the selection.
    /// Dragging selects, and pressing twice selects a word.
    pub fn page_drag(&mut self, d: &mut Drag, tx: &mut Tx) {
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
                let had = reader.unselect();
                if let Some(link) = reader.link_at(to) {
                    return self.follow_link(&link, tx);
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
            Key::Escape if reader.unselect() => {}
            Key::Escape if self.reading.side.is_some() => self.reading.side = None,
            Key::Left if m.alt => _ = reader.go_back() || self.leave(tx),
            Key::Command('c') if reader.selected().is_some() => tx.copy(reader.selected().unwrap_or_default()),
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

    fn leave(&mut self, tx: &mut Tx) -> bool {
        self.go_back(tx);
        true
    }
}
