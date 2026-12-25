//! Playing what's heard: an album from start to finish, and a book from where it was left.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use rune::{Live, Tx, WakeKey};
use serde::{Deserialize, Serialize};
use veta_core::has_status;
use veta_core::item::{File, FileId, Item, ItemId, Place};

use super::home::{FINISHED, IN_PROGRESS};
use super::{App, Notice, Undo};
use crate::player::audio::{Engine, can_play, gain};
use crate::player::queue::{Queue, Repeat, Rng};

/// Seconds the arrow keys go.
pub const STEP: f64 = 5.0;
/// Seconds a book goes back and on.
pub const BACK: f64 = 15.0;
pub const ON: f64 = 30.0;
/// Seconds into a song from which Previous goes to its start.
const RESTART_AFTER: f64 = 3.0;
/// How often the position is read.
const TICK: Duration = Duration::from_millis(200);
const TICK_WAKE: WakeKey = WakeKey::new(1);
/// How many seconds of a book make it begun. Less is only a look at it.
const BEGUN: f64 = 60.0;
/// How often a book's place is kept while it plays.
const KEEP_EVERY: Duration = Duration::from_secs(10);
/// The next song is made ready this many seconds before it's needed.
const READY: f64 = 5.0;
pub const QUEUE_LIST: &str = "queue-list";
pub const QUEUE_ROW: f32 = 52.0;
/// The queue's file, beside the library.
const QUEUE_FILE: &str = "queue.json";

enum Output {
    /// Not opened until something plays.
    Closed,
    Open(Engine),
    /// Tests and snapshots make no sound.
    Silent,
}

/// What comes after the song that plays.
#[derive(Clone, Copy, PartialEq)]
enum Next {
    /// It's not time yet.
    Later,
    /// Waiting behind it, so there's no gap.
    Ready(FileId),
    /// It has to be loaded when it's its turn.
    Unready,
}

/// How the queue's list moves when what plays changes.
#[derive(Clone, Copy, PartialEq)]
enum Scroll {
    /// There at once, as it opens.
    Jump,
    /// Only if it would be out of sight.
    Follow,
}

pub struct Player {
    output: Output,
    pub queue: Option<Queue<FileId>>,
    pub playing: bool,
    /// Seconds into the song.
    pub position: f64,
    /// Whether its file has yet to be loaded: it was restored, or played to the end.
    is_cold: bool,
    next: Next,
    /// What was last noted as opened, so its next song isn't noted again.
    noted: Option<ItemId>,
    kept_at: Instant,
    pub volume: f32,
    pub is_muted: bool,
    /// What a drag of the volume started from.
    pub volume_before: Option<(f32, bool)>,
    /// Where a drag of the seek bar is, from 0 to 1.
    pub seeking: Option<f32>,
    pub shuffle: bool,
    pub repeat: Repeat,
    pub is_queue_shown: bool,
    /// How far the queue's list is scrolled, and its height.
    pub queue_scroll: Live<[f32; 2]>,
    scroll_due: Option<Scroll>,
    rng: Rng,
}

impl Player {
    pub(super) fn new(volume: f32) -> Player {
        Player {
            output: Output::Closed,
            queue: None,
            playing: false,
            position: 0.0,
            is_cold: false,
            next: Next::Later,
            noted: None,
            kept_at: Instant::now(),
            volume,
            is_muted: false,
            volume_before: None,
            seeking: None,
            shuffle: false,
            repeat: Repeat::Off,
            is_queue_shown: false,
            queue_scroll: Live::new([0.0; 2]),
            scroll_due: None,
            rng: Rng::from_time(),
        }
    }

    pub(super) fn silence(&mut self) {
        self.output = Output::Silent;
    }

    #[cfg(test)]
    pub fn play_through(&mut self, engine: Engine) {
        self.output = Output::Open(engine);
    }

    pub fn current(&self) -> Option<FileId> {
        self.queue.as_ref().map(Queue::current)
    }

    fn engine(&self) -> Option<&Engine> {
        match &self.output {
            Output::Open(engine) => Some(engine),
            Output::Closed | Output::Silent => None,
        }
    }

    fn apply_gain(&self) {
        self.engine().iter().for_each(|e| e.set_gain(gain(self.volume, self.is_muted)));
    }
}

/// The queue as it was, to go on with later.
#[derive(Clone, Serialize, Deserialize)]
pub struct Paused {
    queue: Queue<FileId>,
    shuffle: bool,
    position: f64,
}

/// What of an item plays, in order: what's there, and in a format Veta plays.
fn playable(item: &Item) -> Vec<FileId> {
    let is_there = |f: &&File| f.missing_since.is_none() && can_play(&f.path);
    item.played().into_iter().filter(is_there).map(|f| f.id).collect()
}

impl App {
    /// What plays or is paused, and which file of it.
    pub fn now_playing(&self) -> Option<(&Item, &File)> {
        self.library.file(self.player.current()?)
    }

    /// Whether this is what plays or is paused.
    pub fn is_current(&self, id: ItemId) -> bool {
        self.now_playing().is_some_and(|(item, _)| item.id == id)
    }

    pub fn is_playing(&self, id: ItemId) -> bool {
        self.player.playing && self.is_current(id)
    }

    /// Whether Veta plays it itself.
    pub fn plays(&self, item: &Item) -> bool {
        item.item_type.is_heard() && self.library.is_available(item) && !playable(item).is_empty()
    }

    /// Whether what plays goes on where it's left, which rules out shuffling and repeating it.
    pub fn is_reading_aloud(&self) -> bool {
        self.now_playing().is_some_and(|(item, _)| item.keeps_place())
    }

    fn repeat(&self) -> Repeat {
        if self.is_reading_aloud() { Repeat::Off } else { self.player.repeat }
    }

    // Starting

    /// Plays an album from its start, and a book from where it was left. Pauses it if it's what
    /// plays, and goes on with it if it's paused.
    pub fn play_or_pause(&mut self, id: ItemId) {
        if self.is_current(id) { self.toggle_playing() } else { self.play(id, None) }
    }

    /// Plays all of an item, from one of its files or from where it was left.
    pub fn play(&mut self, id: ItemId, from: Option<FileId>) {
        let Some(item) = self.library.item(id) else { return };
        let files = playable(item);
        let place = item.place.filter(|p| from.is_none() && files.contains(&p.file));
        let Some(start) = from.or(place.map(|p| p.file)).or(files.first().copied()) else { return };
        let shuffle = self.player.shuffle && !item.keeps_place();
        let queue = Queue::new(files, start, shuffle, &mut self.player.rng);
        self.start(queue, place.map_or(0.0, |p| p.at));
    }

    pub fn play_again(&mut self, id: ItemId) {
        let first = self.library.item(id).and_then(|i| playable(i).first().copied());
        self.play(id, first);
    }

    /// Plays an album in no order.
    pub fn play_shuffled(&mut self, id: ItemId) {
        let files = self.library.item(id).map(playable).unwrap_or_default();
        if files.is_empty() {
            return;
        }
        let start = files[self.player.rng.below(files.len())];
        self.player.shuffle = true;
        let queue = Queue::new(files, start, true, &mut self.player.rng);
        self.start(queue, 0.0);
    }

    fn start(&mut self, queue: Queue<FileId>, at: f64) {
        self.keep_place();
        // Songs someone put there are worth more than the rest of an album.
        let lost = self.paused().filter(|p| p.queue.has_added());
        self.player.queue = Some(queue);
        self.load(at);
        if let Some(lost) = lost.filter(|_| self.player.playing) {
            let text = "This replaced the songs you had queued.".to_owned();
            self.notice = Some(Notice { text, undo: Some(Undo::Queue(Box::new(lost))), since: Instant::now() });
        }
    }

    /// Goes back to a queue as it was.
    pub(super) fn bring_back_queue(&mut self, before: Paused) {
        self.keep_place();
        self.player.queue = Some(before.queue);
        self.player.shuffle = before.shuffle;
        self.load(before.position);
    }

    /// Puts an item's songs, or one of them, right after what plays or at the very end. With
    /// nothing playing they start.
    pub fn queue_up(&mut self, id: ItemId, only: Option<FileId>, is_next: bool) {
        let Some(item) = self.library.item(id) else { return };
        // A book goes on from its place, whenever it's its turn.
        let from = item.place.filter(|_| only.is_none()).map(|p| p.file);
        let mut files = playable(item);
        files.drain(..files.iter().position(|f| Some(*f) == from).unwrap_or(0));
        files.retain(|f| only.is_none_or(|only| *f == only));
        match &mut self.player.queue {
            None => {
                let Some(&first) = files.first() else { return };
                let queue = Queue::new(files, first, false, &mut self.player.rng);
                self.start(queue, self.start_of(first));
            }
            Some(queue) => {
                if is_next {
                    queue.play_next(&files)
                } else {
                    queue.play_after(&files)
                }
                self.queue_changed();
            }
        }
    }

    // Moving through it

    /// Where a file starts when it's its turn: a book's goes on where it was left.
    fn start_of(&self, file: FileId) -> f64 {
        let place = self.library.file(file).and_then(|(item, _)| item.place).filter(|p| p.file == file);
        place.map_or(0.0, |p| p.at)
    }

    /// Plays the queue's current song from `at` seconds into it.
    fn load(&mut self, at: f64) {
        let Some((item, file)) = self.now_playing() else { return self.stop_playing() };
        let (id, path) = (item.id, file.path.clone());
        let player = &mut self.player;
        (player.position, player.is_cold, player.seeking, player.next) = (at, false, None, Next::Later);
        let gain = gain(player.volume, player.is_muted);
        let loaded = match &mut player.output {
            Output::Silent => Ok(()),
            Output::Open(engine) => engine.load(&path, gain, at),
            Output::Closed => Engine::open().and_then(|mut engine| {
                let loaded = engine.load(&path, gain, at);
                player.output = Output::Open(engine);
                loaded
            }),
        };
        player.playing = loaded.is_ok();
        match loaded {
            Ok(()) => self.song_started(id),
            Err(e) => {
                player.is_cold = true;
                if let Output::Open(engine) = &mut player.output {
                    engine.stop();
                }
                self.say(e);
            }
        }
        self.queue_changed();
    }

    fn song_started(&mut self, id: ItemId) {
        self.player.kept_at = Instant::now();
        self.player.scroll_due = self.player.scroll_due.or(Some(Scroll::Follow));
        if self.player.noted.replace(id) != Some(id) {
            self.keep(|l| l.mark_opened(id));
            self.library_changed();
        }
    }

    pub fn toggle_playing(&mut self) {
        if self.player.queue.is_none() {
            return;
        }
        if self.player.is_cold {
            return self.load(self.player.position);
        }
        self.player.playing = !self.player.playing;
        self.version += 1;
        if let Some(engine) = self.player.engine() {
            if self.player.playing { engine.play() } else { engine.pause() }
        }
        if !self.player.playing {
            self.keep_place();
            self.save_queue();
        }
    }

    /// To the next song, even when one is repeated.
    pub fn play_next(&mut self) {
        let repeat = if self.repeat() == Repeat::One { Repeat::All } else { self.repeat() };
        self.keep_place();
        match self.player.queue.as_mut().and_then(|q| q.next(repeat)) {
            Some(file) => self.load(self.start_of(file)),
            None => self.rest(),
        }
    }

    /// To the song's start, or to the one before when it has only begun.
    pub fn play_previous(&mut self) {
        let repeat = if self.repeat() == Repeat::One { Repeat::All } else { self.repeat() };
        let is_begun = self.player.position > RESTART_AFTER;
        match self.player.queue.as_mut().filter(|_| !is_begun).and_then(|q| q.prev(repeat)) {
            Some(_) => self.load(0.0),
            None => self.seek(0.0),
        }
    }

    pub fn play_entry(&mut self, index: usize) {
        self.keep_place();
        if self.player.queue.as_mut().and_then(|q| q.jump(index)).is_some() {
            self.load(0.0);
        }
    }

    /// A song played to its end. `ready` is what already follows it.
    fn song_ended(&mut self, ready: Option<FileId>) {
        let ended = self.now_playing().filter(|(item, _)| item.keeps_place());
        let is_last = |item: &Item, file: &File| item.played().last().is_some_and(|last| last.id == file.id);
        if let Some(book) = ended.filter(|(item, file)| is_last(item, file)).map(|(item, _)| item.id) {
            self.finish_book(book);
        }
        let repeat = self.repeat();
        let next = match repeat {
            Repeat::One => self.player.current(),
            _ => self.player.queue.as_mut().and_then(|q| q.next(repeat)),
        };
        match next {
            None => self.rest(),
            Some(file) if ready == Some(file) => {
                (self.player.position, self.player.next) = (0.0, Next::Later);
                if let Some(id) = self.library.file(file).map(|(item, _)| item.id) {
                    self.song_started(id);
                }
                self.queue_changed();
            }
            Some(file) => {
                let at = if repeat == Repeat::One { 0.0 } else { self.start_of(file) };
                self.load(at);
            }
        }
    }

    /// Everything has played: back to the first song, waiting.
    fn rest(&mut self) {
        let player = &mut self.player;
        if let Output::Open(engine) = &mut player.output {
            engine.stop();
        }
        player.queue.as_mut().and_then(|q| q.jump(0));
        (player.playing, player.is_cold, player.position) = (false, true, 0.0);
        (player.seeking, player.noted, player.next) = (None, None, Next::Later);
        player.scroll_due = Some(Scroll::Follow);
        self.queue_changed();
    }

    /// Stops and puts the player away.
    pub fn stop_playing(&mut self) {
        self.keep_place();
        let player = &mut self.player;
        if let Output::Open(_) = player.output {
            // Gives the device back.
            player.output = Output::Closed;
        }
        (player.queue, player.playing, player.is_cold, player.position) = (None, false, false, 0.0);
        (player.seeking, player.noted, player.next) = (None, None, Next::Later);
        self.queue_changed();
    }

    /// How long the file is, in seconds.
    fn file_length(&self) -> Option<f64> {
        self.now_playing().and_then(|(_, file)| file.seconds).filter(|s| *s > 0.0)
    }

    /// How far along it is and how long, in seconds: of a song, but of all of a book, whose parts
    /// can be a minute each.
    pub fn reach(&self) -> (f64, Option<f64>) {
        let at = self.player.position;
        let book = self.now_playing().filter(|(item, _)| item.keeps_place());
        match book.and_then(|(item, file)| item.heard(Place { file: file.id, at })) {
            Some((behind, all)) => (behind, Some(all)),
            None => (at, self.file_length()),
        }
    }

    /// Goes to a second of what [`App::reach`] measures.
    pub fn seek(&mut self, seconds: f64) {
        let Some((item, file)) = self.now_playing() else { return };
        let (current, mut to, mut part) = (file.id, seconds.max(0.0), None);
        if item.keeps_place() && self.reach().1 != self.file_length() {
            for file in item.played() {
                let length = file.seconds.unwrap_or_default();
                part = Some(file.id);
                if to < length {
                    break;
                }
                to -= length;
            }
        }
        let part = part.unwrap_or(current);
        // Past the end of the last part is its end.
        let length = self.library.file(part).and_then(|(_, f)| f.seconds).unwrap_or(f64::MAX);
        let to = if to >= length || seconds >= self.reach().1.unwrap_or(f64::MAX) { length } else { to };
        if part != current {
            return self.go_to_part(part, to);
        }
        if !self.player.is_cold
            && let Some(Err(e)) = self.player.engine().map(|e| e.seek(to))
        {
            return self.say(e);
        }
        self.player.position = to;
        self.keep_place();
    }

    /// To another part of the book, still paused if it was.
    fn go_to_part(&mut self, part: FileId, at: f64) {
        let Some(queue) = &mut self.player.queue else { return };
        let Some(index) = queue.entries().iter().position(|e| e.track == part) else { return };
        queue.jump(index);
        if self.player.playing {
            return self.load(at);
        }
        if let Output::Open(engine) = &mut self.player.output {
            engine.stop();
        }
        (self.player.position, self.player.is_cold, self.player.next) = (at, true, Next::Later);
        self.keep_place();
        self.queue_changed();
    }

    pub fn seek_by(&mut self, seconds: f64) {
        self.seek(self.reach().0 + seconds);
    }

    // Places

    /// Keeps where a book is, once enough of it was heard, and says it's in progress.
    fn keep_place(&mut self) {
        self.player.kept_at = Instant::now();
        let Some((item, file)) = self.now_playing().filter(|(item, _)| item.keeps_place()) else { return };
        let place = Place { file: file.id, at: self.player.position.floor() };
        if item.place == Some(place) || item.heard(place).map_or(place.at, |(behind, _)| behind) < BEGUN {
            return;
        }
        let id = item.id;
        let is_new = item.place.is_none();
        let begins = !has_status(item, IN_PROGRESS) && !has_status(item, FINISHED);
        self.keep(|l| l.set_place(place));
        if begins && let Err(e) = self.change_status(&[id], Some(IN_PROGRESS)) {
            self.say(e.to_string());
        }
        if is_new || begins {
            self.library_changed();
        }
    }

    pub(super) fn finish_book(&mut self, id: ItemId) {
        self.keep(|l| l.forget_place(id));
        let Some(item) = self.library.item(id).filter(|i| !has_status(i, FINISHED)) else { return };
        let text = format!("You finished “{}”.", item.title());
        match self.change_status(&[id], Some(FINISHED)) {
            Ok(before) => {
                self.notice = Some(Notice { text, undo: Some(Undo::Change(before)), since: Instant::now() });
            }
            Err(e) => self.say(e.to_string()),
        }
        self.library_changed();
    }

    // The queue

    pub fn toggle_queue(&mut self) {
        self.player.is_queue_shown = !self.player.is_queue_shown;
        self.player.scroll_due = Some(Scroll::Jump);
    }

    /// Whether the queue's list is on screen.
    pub fn shows_queue(&self) -> bool {
        self.player.is_queue_shown && self.player.queue.is_some()
    }

    pub fn pin_queue(&mut self, pinned: bool) {
        self.prefs.is_queue_pinned = pinned;
        self.prefs.save();
        self.player.scroll_due = Some(Scroll::Jump);
    }

    pub fn unqueue(&mut self, index: usize) {
        self.player.queue.as_mut().map(|q| q.remove(index));
        self.queue_changed();
    }

    pub fn clear_queue(&mut self) {
        self.player.queue.as_mut().map(Queue::clear);
        self.queue_changed();
    }

    pub(super) fn move_in_queue(&mut self, from: usize, to: usize) {
        self.player.queue.as_mut().map(|q| q.move_entry(from, to));
        self.queue_changed();
    }

    fn queue_changed(&mut self) {
        self.drop_ready();
        self.version += 1;
        self.save_queue();
    }

    /// Lets go of the song that waits when it isn't next any more. It can't be taken from behind the
    /// one that plays, so that one is loaded again where it is.
    fn drop_ready(&mut self) {
        let Next::Ready(waiting) = self.player.next else { return };
        if self.next_file() == Some(waiting) {
            return;
        }
        self.player.next = Next::Later;
        let gain = gain(self.player.volume, self.player.is_muted);
        let Some(path) = self.now_playing().map(|(_, file)| file.path.clone()) else { return };
        if let Output::Open(engine) = &mut self.player.output {
            let at = engine.position().unwrap_or(self.player.position);
            let loaded = engine.load(&path, gain, at);
            if !self.player.playing {
                engine.pause();
            }
            if let Err(e) = loaded {
                self.say(e);
            }
        }
    }

    /// What plays once this song is over.
    fn next_file(&self) -> Option<FileId> {
        match self.repeat() {
            Repeat::One => self.player.current(),
            repeat => self.player.queue.as_ref()?.peek(repeat),
        }
    }

    /// Leaves out what isn't in the library any more, and stops if that's what plays.
    pub(super) fn check_queue(&mut self) {
        let Some(queue) = &self.player.queue else { return };
        match queue.retain(|file| self.library.file(file).is_some()) {
            Some(kept) => self.player.queue = Some(kept),
            None => self.stop_playing(),
        }
    }

    pub(crate) fn paused(&self) -> Option<Paused> {
        let queue = self.player.queue.clone()?;
        Some(Paused { queue, shuffle: self.player.shuffle, position: self.player.position })
    }

    fn queue_file(&self) -> Option<PathBuf> {
        self.library.dir().filter(|_| !self.headless).map(|dir| dir.join(QUEUE_FILE))
    }

    fn save_queue(&mut self) {
        let Some(file) = self.queue_file() else { return };
        let saved = match self.paused().map(|p| serde_json::to_vec(&p)) {
            Some(Ok(json)) => {
                let half = file.with_extension("tmp");
                std::fs::write(&half, json).and_then(|()| std::fs::rename(&half, &file))
            }
            Some(Err(e)) => Err(e.into()),
            None => std::fs::remove_file(&file).or_else(|e| match e.kind() {
                std::io::ErrorKind::NotFound => Ok(()),
                _ => Err(e),
            }),
        };
        if let Err(e) = saved {
            eprintln!("Couldn't save the queue: {e}");
        }
    }

    /// Brings back what was playing when the app closed, paused. One that can't be read is let go:
    /// it's only a queue.
    pub(super) fn restore_queue(&mut self) {
        let Some(json) = self.queue_file().and_then(|f| std::fs::read(f).ok()) else { return };
        if let Ok(paused) = serde_json::from_slice::<Paused>(&json) {
            self.put_back(paused);
        }
    }

    pub(crate) fn put_back(&mut self, paused: Paused) {
        if !paused.queue.is_whole() {
            return;
        }
        self.player.queue = Some(paused.queue);
        (self.player.shuffle, self.player.is_cold) = (paused.shuffle, true);
        self.player.position = paused.position.max(0.0);
        self.check_queue();
    }

    pub fn toggle_shuffle(&mut self) {
        let player = &mut self.player;
        player.shuffle = !player.shuffle;
        if let Some(queue) = &mut player.queue {
            if player.shuffle { queue.shuffle(&mut player.rng) } else { queue.unshuffle() }
        }
        self.queue_changed();
    }

    pub fn cycle_repeat(&mut self) {
        self.player.repeat = self.player.repeat.cycle();
        self.queue_changed();
    }

    // Loudness

    pub fn set_volume(&mut self, volume: f32, is_muted: bool) {
        (self.player.volume, self.player.is_muted) = (volume.clamp(0.0, 1.0), is_muted);
        self.player.apply_gain();
    }

    pub fn toggle_mute(&mut self) {
        self.set_volume(self.player.volume, !self.player.is_muted);
    }

    /// Once it's been let go of, not at each point along the way.
    pub fn keep_volume(&mut self) {
        self.prefs.volume = self.player.volume;
        self.prefs.save();
    }

    // Following it

    /// Follows the sound. Says whether anything on screen changed.
    pub(super) fn poll_player(&mut self, tx: &mut Tx) -> bool {
        if let Some(scroll) = self.player.scroll_due.take().filter(|_| self.shows_queue()) {
            self.scroll_queue(scroll, tx);
        }
        if !self.player.playing {
            return false;
        }
        let Some(engine) = self.player.engine() else { return false };
        let (left, position) = (engine.left(), engine.position().unwrap_or_default());
        let ready = match self.player.next {
            Next::Ready(file) => Some(file),
            _ => None,
        };
        let mut changed = false;
        if left == 0 || (ready.is_some() && left == 1) {
            self.song_ended(ready.filter(|_| left == 1));
            changed = true;
        } else {
            if (position - self.player.position).abs() > 0.05 {
                self.player.position = position;
                changed = true;
            }
            if self.file_length().is_some_and(|length| length - position < READY) {
                self.make_ready();
            }
        }
        if self.player.playing {
            if self.player.kept_at.elapsed() >= KEEP_EVERY {
                self.keep_place();
            }
            tx.wake_after_key(TICK_WAKE, TICK);
        }
        changed
    }

    /// Has the next song wait behind this one.
    fn make_ready(&mut self) {
        if self.player.next != Next::Later {
            return;
        }
        let next = self.next_file();
        // One that doesn't start at its beginning can't wait, and one that can't be read says so
        // when it's its turn.
        let path = next.filter(|f| self.start_of(*f) == 0.0).and_then(|f| self.library.file(f));
        let lined = path.zip(self.player.engine()).map(|((_, file), engine)| engine.line_up(&file.path));
        self.player.next = match (next, lined) {
            (Some(file), Some(Ok(()))) => Next::Ready(file),
            _ => Next::Unready,
        };
    }

    /// Brings what plays into the queue's list, one row down so what came before shows too.
    fn scroll_queue(&self, scroll: Scroll, tx: &mut Tx) {
        let Some(queue) = &self.player.queue else { return };
        let top = queue.pos().saturating_sub(1) as f32 * QUEUE_ROW;
        let [offset, height] = self.player.queue_scroll.get();
        let is_seen = top >= offset - 0.5 && (queue.pos() + 1) as f32 * QUEUE_ROW <= offset + height + 0.5;
        match scroll {
            Scroll::Jump => tx.scroll_to_instant(QUEUE_LIST, 0.0, top),
            Scroll::Follow if !is_seen => tx.scroll_to(QUEUE_LIST, 0.0, top),
            Scroll::Follow => {}
        }
    }

    /// The window is closing.
    pub(super) fn put_away(&mut self) {
        self.keep_place();
        self.save_queue();
        self.keep_volume();
    }
}
