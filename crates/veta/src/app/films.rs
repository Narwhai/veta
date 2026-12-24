//! Which films the library's movies are: asking TMDB on threads of its own, and what a person says
//! about its answers. Nothing is asked until someone turns it on.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use rune::{TextEdit, Tx};
use veta_core::item::{Item, ItemId};
use veta_core::online::{self, Answer, Film, Lookup, Match, Titles, Tmdb, Trouble};
use veta_core::property::ItemType;

use super::{App, Page, selected_text};

/// The key official builds are made with. It's never in the source.
const BUILT_IN_KEY: Option<&str> = option_env!("VETA_TMDB_KEY");
/// Where someone gets a key of their own.
pub const KEY_PAGE: &str = "https://www.themoviedb.org/settings/api";
/// How often answers are put in the library, which lays the view out again.
const KEEP_EVERY: Duration = Duration::from_millis(700);

/// Whether this build has a key, so nobody needs their own.
pub fn has_built_in_key() -> bool {
    BUILT_IN_KEY.is_some_and(|k| !k.trim().is_empty())
}

#[derive(Default)]
pub struct Films {
    /// There when lookups are on and there's a key.
    tmdb: Option<Arc<Tmdb>>,
    pub run: Option<Run>,
    /// Something changed while it was running, so another has to follow.
    again: bool,
    /// Why the last one stopped early.
    pub trouble: Option<Trouble>,
    pub finder: Option<Finder>,
    /// The key as it's being typed in settings.
    pub key: TextEdit,
}

/// Films being looked up.
pub struct Run {
    messages: Receiver<Message>,
    stop: Arc<AtomicBool>,
    pub done: usize,
    pub total: usize,
    /// Answered, and not in the library yet.
    arrived: Vec<(Lookup, Answer)>,
    kept: Instant,
}

enum Message {
    Answer(Lookup, Answer),
    /// Why it gave up.
    Stopped(Trouble),
}

impl Drop for Run {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// A search for the film an item is, by a person.
pub struct Finder {
    pub item: ItemId,
    pub input: TextEdit,
    /// What the last search found.
    pub films: Option<Vec<Arc<Film>>>,
    waiting: Option<Receiver<Result<Vec<Film>, Trouble>>>,
    pub error: Option<String>,
}

impl Finder {
    pub fn is_searching(&self) -> bool {
        self.waiting.is_some()
    }
}

impl App {
    /// Makes the connection the preferences ask for, or drops it.
    pub(super) fn connect(&mut self) {
        let own = self.prefs.tmdb_key.trim();
        let key = if own.is_empty() { BUILT_IN_KEY.unwrap_or_default().trim() } else { own };
        let is_on = self.prefs.films == Some(true) && !key.is_empty();
        self.films.tmdb = is_on.then(|| Arc::new(Tmdb::new(key)));
        self.films.run = None;
        self.films.trouble = None;
        if let Some(art) = &self.art {
            art.set_tmdb(self.films.tmdb.clone());
        }
    }

    pub fn can_look_up(&self) -> bool {
        self.films.tmdb.is_some()
    }

    /// Whether to offer looking films up: there are some, and nobody has said yet.
    pub fn offers_films(&self) -> bool {
        self.prefs.films.is_none() && self.movies().next().is_some()
    }

    /// Movies and shows.
    fn movies(&self) -> impl Iterator<Item = &Item> {
        self.library.items().iter().filter(|i| i.item_type.is_on_tmdb())
    }

    /// What the things to check are called.
    pub fn to_check_word(&self) -> &'static str {
        let has = |t: ItemType| self.to_check().any(|i| i.item_type == t);
        match (has(ItemType::Movie), has(ItemType::Show)) {
            (true, true) => "films and shows",
            (false, true) => "shows",
            _ => "films",
        }
    }

    /// The ones that could be one of several.
    pub fn to_check(&self) -> impl Iterator<Item = &Item> {
        self.movies().filter(|i| matches!(i.matched, Match::Unsure(_)))
    }

    /// How many films are matched, to check, and not found.
    pub fn film_counts(&self) -> [usize; 3] {
        let mut counts = [0; 3];
        for item in self.movies() {
            match item.matched {
                Match::Film { .. } => counts[0] += 1,
                Match::Unsure(_) => counts[1] += 1,
                Match::NotFound => counts[2] += 1,
                Match::Unknown | Match::Refused => {}
            }
        }
        counts
    }

    /// Turns lookups on or off. What was found stays either way.
    pub fn turn_films(&mut self, on: bool) {
        self.prefs.films = Some(on);
        self.prefs.save();
        self.connect();
        self.look_up();
    }

    /// Turns lookups on from the offer. Without a key, settings is where one goes.
    pub fn accept_films(&mut self, tx: &mut Tx) {
        self.turn_films(true);
        if !self.can_look_up() {
            self.show_settings();
            tx.scroll_into_view("settings-films");
            tx.focus("tmdb-key", true);
        }
    }

    pub fn set_titles(&mut self, titles: Titles) {
        self.prefs.titles = titles;
        self.prefs.save();
        self.keep(|l| l.set_titles(titles));
        self.library_changed();
    }

    pub fn save_key(&mut self) {
        let key = self.films.key.text.trim().to_owned();
        if key != self.prefs.tmdb_key {
            self.prefs.tmdb_key = key;
            // Someone who pastes a key wants it used.
            self.turn_films(true);
        }
    }

    /// Looks up the films that are due, unless it's off or already doing so.
    pub fn look_up(&mut self) {
        if self.films.run.is_some() {
            self.films.again = true;
            return;
        }
        let (Some(tmdb), Some(waker)) = (self.films.tmdb.clone(), self.waker.clone()) else { return };
        if self.headless {
            return;
        }
        let Some(due) = self.keep(|l| l.due()).filter(|due| !due.is_empty()) else { return };
        self.films.trouble = None;
        let (tx, messages) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let (stopped, total) = (stop.clone(), due.len());
        let work = move || {
            let ended = online::look_up_all(&tmdb, due, |lookup, answer| {
                let is_heard = tx.send(Message::Answer(lookup, answer)).is_ok();
                waker();
                is_heard && !stopped.load(Ordering::Relaxed)
            });
            if let Err(trouble) = ended {
                let _ = tx.send(Message::Stopped(trouble));
            }
            drop(tx);
            waker();
        };
        match std::thread::Builder::new().name("films".into()).spawn(work) {
            Ok(_) => {
                self.films.run = Some(Run { messages, stop, done: 0, total, arrived: Vec::new(), kept: Instant::now() })
            }
            Err(e) => self.say(format!("Couldn't look your films up: {e}")),
        }
    }

    /// Takes the answers that are in. Says whether anything changed.
    pub(super) fn drain_films(&mut self, tx: &mut Tx) -> bool {
        self.drain_finder() | self.drain_run(tx)
    }

    fn drain_run(&mut self, tx: &mut Tx) -> bool {
        let Some(run) = &mut self.films.run else { return false };
        let before = run.done;
        let is_over = loop {
            match run.messages.try_recv() {
                Ok(Message::Answer(lookup, answer)) => {
                    run.done += 1;
                    run.arrived.push((lookup, answer));
                }
                Ok(Message::Stopped(trouble)) => self.films.trouble = Some(trouble),
                Err(TryRecvError::Empty) => break false,
                Err(TryRecvError::Disconnected) => break true,
            }
        };
        let changed = is_over || run.done != before;
        let wait = KEEP_EVERY.saturating_sub(run.kept.elapsed());
        if !run.arrived.is_empty() && !is_over && !wait.is_zero() {
            tx.wake_after(wait);
            return changed;
        }
        run.kept = Instant::now();
        let arrived = std::mem::take(&mut run.arrived);
        if is_over {
            self.films.run = None;
        }
        if !arrived.is_empty() {
            self.keep(|l| l.answer(&arrived));
            self.library_changed();
        }
        if is_over && std::mem::take(&mut self.films.again) {
            self.look_up();
        }
        changed
    }

    // What a person says

    pub fn show_matches(&mut self) {
        self.go_to(Page::Matches);
    }

    pub fn choose_film(&mut self, item: ItemId, film: &Film) {
        self.films.finder = None;
        self.keep(|l| l.choose(item, film));
        self.library_changed();
        // A show's seasons come once it's known which it is.
        self.look_up();
    }

    pub fn refuse_films(&mut self, item: ItemId) {
        self.films.finder = None;
        self.keep(|l| l.refuse(item));
        self.library_changed();
    }

    /// Drops what was decided about an item and looks it up again.
    pub fn look_up_again(&mut self, item: ItemId) {
        self.films.finder = None;
        self.keep(|l| l.forget_match(item));
        self.library_changed();
        self.look_up();
    }

    /// Opens the search for an item's film, with its title to start from.
    pub fn start_finding(&mut self, item: ItemId, tx: &mut Tx) {
        let Some(found) = self.library.item(item) else { return };
        let input = selected_text(found.title());
        self.films.finder = Some(Finder { item, input, films: None, waiting: None, error: None });
        tx.focus("film-search", true);
    }

    /// A field can outlive the finder by one event, like the editor's.
    pub fn finder_input(&mut self) -> &mut TextEdit {
        self.films.finder.as_mut().map_or(&mut self.closed_input, |f| &mut f.input)
    }

    /// Searches for what's typed.
    pub fn find_films(&mut self) {
        let (Some(tmdb), Some(waker)) = (self.films.tmdb.clone(), self.waker.clone()) else { return };
        let Some(finder) = self.films.finder.as_mut().filter(|f| !f.input.text.trim().is_empty()) else { return };
        if self.headless {
            return;
        }
        let typed = finder.input.text.clone();
        let kind = self.library.item(finder.item).map_or(ItemType::Movie, |i| i.item_type);
        let (tx, waiting) = channel();
        let work = move || {
            let _ = tx.send(tmdb.find(&typed, kind));
            waker();
        };
        match std::thread::Builder::new().name("film-search".into()).spawn(work) {
            Ok(_) => (finder.waiting, finder.error) = (Some(waiting), None),
            Err(e) => finder.error = Some(format!("Couldn't search: {e}")),
        }
    }

    fn drain_finder(&mut self) -> bool {
        let Some(finder) = &mut self.films.finder else { return false };
        let Some(answer) = finder.waiting.as_ref().map(Receiver::try_recv) else { return false };
        match answer {
            Ok(Ok(films)) => finder.films = Some(films.into_iter().map(Arc::new).collect()),
            Ok(Err(trouble)) => finder.error = Some(trouble.to_string()),
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => finder.error = Some("The search stopped unexpectedly.".into()),
        }
        finder.waiting = None;
        true
    }

    /// The films to choose from for an item: what was searched for, else what it could be.
    pub fn candidates<'a>(&'a self, item: &'a Item) -> &'a [Arc<Film>] {
        let found = self.films.finder.as_ref().filter(|f| f.item == item.id).and_then(|f| f.films.as_deref());
        match (&item.matched, found) {
            (_, Some(found)) => found,
            (Match::Unsure(films), None) => films,
            _ => &[],
        }
    }

    /// Whether most of what the view lists has a poster, which is portrait where stills are wide.
    pub(super) fn has_posters(&self) -> bool {
        let items = self.library.items();
        let with = self.shown.order.iter().filter(|&&i| items[i].film().is_some_and(|f| f.poster.is_some())).count();
        with * 2 > self.shown.order.len()
    }
}

/// Shows the app as it is with lookups on. For headless runs and tests, which stay offline.
pub fn connect_for_show(s: &mut App) {
    s.prefs.films = Some(true);
    s.films.tmdb = Some(Arc::new(Tmdb::new("for show")));
}

/// Looks films up at a stand-in for TMDB.
#[cfg(test)]
pub fn connect_to(s: &mut App, address: &str) {
    s.headless = false;
    s.prefs.films = Some(true);
    s.films.tmdb = Some(Arc::new(Tmdb::at("k", address, address)));
    s.look_up();
}
