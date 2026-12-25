//! The app's state and everything that changes it. Drawing it is `view`'s.

mod editor;
pub mod films;
pub mod graph;
pub mod home;
mod keys;
mod managing;
mod merging;
mod people;
mod picking;
pub mod playing;
pub mod reading;
pub mod series;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use rune::{FileDialogOptions, Live, PointerPress, TextEdit, Tx, Waker};
use veta_core::item::{FileId, Item, ItemId};
use veta_core::property::{self, ItemType, Property, PropertyId};
use veta_core::query::{Evaluated, Layout, Sort, View, ViewId, evaluate};
use veta_core::scan::{self, Found, Stage};
use veta_core::{Before, Library, Merged, RootId};

use crate::art::Art;
use crate::files;
use crate::graph::state::Graph;
use crate::palette::{Appearance, Theme};
use crate::prefs::{CARD_SIZE, CARD_SIZES, Prefs};

pub use editor::{Cell, Editor, Target};
pub use keys::on_key;
pub use managing::Manager;
pub use merging::Merger;
pub use picking::Shared;
use playing::Player;
use reading::Reading;

/// How long after the last change a view is saved. Dragging a slider or typing a filter changes
/// it many times a second.
const SAVE_AFTER: Duration = Duration::from_millis(500);
/// How long a message that can be undone stays.
const UNDO_FOR: Duration = Duration::from_secs(8);
/// A wide card for films, against a portrait one for books, at the same setting.
const WIDE_CARD: f32 = 1.5;

/// The tabs along the top.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Home,
    Library,
    Graph,
}

impl Tab {
    pub const ALL: [Tab; 3] = [Tab::Home, Tab::Library, Tab::Graph];

    /// The value saved in the preferences.
    pub fn id(self) -> &'static str {
        match self {
            Tab::Home => "home",
            Tab::Library => "library",
            Tab::Graph => "graph",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Page {
    Home,
    /// The active view.
    View,
    Item(ItemId),
    /// A book, open.
    Reading(ItemId),
    /// Who had a part in what.
    Graph,
    /// Everything with something in common.
    Shelf(home::Shelf),
    /// Films that could be one of several.
    Matches,
    /// Changing everything that's picked.
    Picked,
    /// A property's name, kind and values.
    Property(PropertyId),
    Settings,
}

/// How the cards of a view are cut.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shape {
    /// As covers and posters are.
    #[default]
    Portrait,
    /// As albums are.
    Square,
    /// As film stills are.
    Wide,
}

impl Shape {
    /// Its width by its height.
    pub fn ratio(self) -> f32 {
        match self {
            Shape::Portrait => 2.0 / 3.0,
            Shape::Square => 1.0,
            Shape::Wide => 16.0 / 9.0,
        }
    }
}

/// The toolbar's popovers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    Types,
    Filter,
    Sort,
    Group,
    Columns,
    /// How a book's pages look.
    Look,
    /// What else can be done with the open book.
    Book,
}

/// Right-click menus.
#[derive(Clone, Debug, PartialEq)]
pub enum Menu {
    Item(ItemId),
    View(ViewId),
    Column(PropertyId),
    /// A group of the view, by index into its sections.
    Section(usize),
    /// Something on the page of someone it names.
    Work {
        person: ItemId,
        item: ItemId,
    },
    /// A value of a property that holds names.
    Value(PropertyId, String),
    /// A song of an album, or a part of a book.
    Song(ItemId, FileId),
}

/// A row of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    /// A group's header, by index into the sections.
    Header(usize),
    /// Up to `App::columns` cards, from `start` in the section's items (or in all of them).
    Grid { start: usize, section: Option<usize> },
    /// One item of a table, by index into the library's.
    Item { index: usize, section: Option<usize> },
}

/// Lists whose rows can be dragged into another order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reorderable {
    Views,
    Sorts,
    Columns,
    Queue,
}

/// A drag of one row: which, and how far it has gone.
#[derive(Clone, Copy, Debug)]
pub struct Reorder {
    pub list: Reorderable,
    pub from: usize,
    pub dy: f32,
}

pub struct Scan {
    messages: Receiver<Message>,
    /// What it's doing, and how many files of how many it's done with.
    pub progress: (Stage, usize, usize),
}

enum Message {
    Progress(Stage, usize, usize),
    Done(Found),
}

/// Something to say at the bottom of the window.
pub struct Notice {
    pub text: String,
    /// The notice goes by itself.
    pub undo: Option<Undo>,
    since: Instant,
}

/// What a notice can take back.
pub enum Undo {
    /// A deleted view, with where it was.
    View(Box<View>, usize),
    Merge(Box<Merged>),
    /// Changes to many items, in the order they were made.
    Change(Vec<Before>),
    /// A queue that another took the place of.
    Queue(Box<playing::Paused>),
}

pub struct App {
    pub library: Library,
    pub prefs: Prefs,
    pub art: Option<Art>,
    waker: Option<Waker>,
    /// Peri, which knows more about music.
    pub peri: Option<files::Peri>,
    /// Without a window, so nothing goes online either.
    headless: bool,
    pub films: films::Films,

    pub scan: Option<Scan>,
    /// Folders changed while one was running, so another has to follow.
    scan_again: bool,
    /// What the last scan couldn't read.
    pub problems: Vec<String>,
    pub notice: Option<Notice>,

    /// The library's views as they are on screen, which may not be saved yet.
    pub views: Vec<View>,
    pub active: usize,
    unsaved: Vec<ViewId>,
    unsaved_since: Option<Instant>,

    pub page: Page,
    /// Pages to go back to, the last last. The view isn't on it: it's under all of them, unless
    /// the first is Home.
    history: Vec<Page>,
    pub home: home::Home,
    pub graph: Graph,
    pub player: Player,
    pub reading: Reading,
    /// What comes next in the series that's open.
    pub next_part: Option<ItemId>,
    /// Whether something else looks like what's open.
    pub has_copies: bool,
    /// Seasons that aren't folded or open as they would be, by their series.
    toggled_seasons: Vec<(ItemId, usize)>,
    pub search: TextEdit,
    pub merger: Option<Merger>,
    /// What's being asked about whoever's page is open.
    asked_about: Option<Receiver<people::Said>>,
    /// What the active view lists, and how many items each view has without a search.
    pub shown: Evaluated,
    pub counts: Vec<usize>,
    pub rows: Vec<Row>,
    /// Cards in a grid's row, and the width they share.
    pub columns: usize,
    grid_width: f32,
    pub shape: Shape,
    /// Goes up when the rows or anything in them changes.
    pub version: u64,
    /// Groups that are folded, by title.
    pub collapsed: Vec<String>,
    /// The one the keyboard is on.
    pub selected: Option<ItemId>,
    pub picked: BTreeSet<ItemId>,
    /// The last one picked, where a Shift-press ranges from.
    pick_anchor: Option<ItemId>,
    /// What the picked ones have in common, while their page shows.
    shared: Vec<(PropertyId, Shared)>,
    /// The properties on that page that show all their names.
    pub unfolded: Vec<PropertyId>,
    pub manager: Manager,
    pub scroll: Live<[f32; 2]>,

    pub panel: Option<Panel>,
    pub open_select: Option<String>,
    pub menu: Option<(Menu, PointerPress)>,
    pub reorder: Option<Reorder>,
    /// The view being renamed.
    pub renaming: Option<(ViewId, TextEdit)>,
    /// The property being renamed in settings.
    pub naming: Option<(PropertyId, TextEdit)>,
    /// Text fields of the filter's conditions, by path.
    pub filter_edits: HashMap<Vec<usize>, TextEdit>,
    pub editor: Option<Editor>,
    /// A field can outlive what it edits by one event; this takes it.
    pub closed_input: TextEdit,
    /// Where column widths start when dragged: as they were last laid out.
    pub laid_out: HashMap<PropertyId, f32>,
    /// What each column needs to show its rows whole, for one `version`.
    pub fits: RefCell<Option<(u64, Rc<Widths>)>>,
}

/// Column widths in points.
pub type Widths = BTreeMap<PropertyId, f32>;

impl App {
    pub fn new(library: Library, warnings: Vec<String>, prefs: Prefs) -> App {
        let views = library.views().to_vec();
        let active = views.iter().position(|v| Some(v.id) == prefs.view).unwrap_or(0);
        let graph = Graph::new(prefs.graph.camera, prefs.graph.scope.clone());
        let player = Player::new(prefs.volume);
        let mut app = App {
            library,
            prefs,
            art: None,
            waker: None,
            peri: None,
            headless: false,
            films: films::Films::default(),
            scan: None,
            scan_again: false,
            problems: Vec::new(),
            notice: None,
            views,
            active,
            unsaved: Vec::new(),
            unsaved_since: None,
            page: Page::View,
            history: Vec::new(),
            home: home::Home::new(),
            graph,
            player,
            reading: Reading::default(),
            next_part: None,
            has_copies: false,
            toggled_seasons: Vec::new(),
            search: TextEdit::new(""),
            merger: None,
            asked_about: None,
            shown: Evaluated::default(),
            counts: Vec::new(),
            rows: Vec::new(),
            columns: 4,
            // What the window opens with, so the first frame is close.
            grid_width: 928.0,
            shape: Shape::Portrait,
            version: 0,
            collapsed: Vec::new(),
            selected: None,
            picked: BTreeSet::new(),
            pick_anchor: None,
            shared: Vec::new(),
            unfolded: Vec::new(),
            manager: Manager::default(),
            scroll: Live::new([0.0, 0.0]),
            panel: None,
            open_select: None,
            menu: None,
            reorder: None,
            renaming: None,
            naming: None,
            filter_edits: HashMap::new(),
            editor: None,
            closed_input: TextEdit::new(""),
            laid_out: HashMap::new(),
            fits: RefCell::new(None),
        };
        if app.views.is_empty() {
            // A view can't be read, or a person deleted the last with another version.
            let view = View::new("Everything", []);
            app.views.push(view.clone());
            app.keep(|l| l.save_view(view));
        }
        if let Some(warning) = warnings.first() {
            app.say(warning.clone());
        }
        let titles = app.prefs.titles;
        app.keep(|l| l.set_titles(titles));
        match app.prefs.tab {
            Tab::Home => app.page = Page::Home,
            Tab::Library => {}
            Tab::Graph => app.page = Page::Graph,
        }
        app.films.key = TextEdit::new(app.prefs.tmdb_key.clone());
        app.library_changed();
        app
    }

    /// Starts what needs the window: pictures, and a look through the folders.
    pub fn setup(&mut self, waker: Waker, headless: bool) {
        let open = if headless { Art::synchronous } else { Art::new };
        match open(&self.library, waker.clone()) {
            Ok(art) => self.art = Some(art),
            Err(e) => self.say(format!("Covers aren't available: {e}")),
        }
        self.waker = Some(waker);
        self.headless = headless;
        // It waited for the thread that lays it out.
        self.refresh_graph();
        self.peri = files::Peri::find();
        if headless {
            self.player.silence();
        } else {
            self.restore_queue();
            self.shuffle_picks();
            self.connect();
            self.rescan();
        }
    }

    // Messages

    pub fn say(&mut self, text: impl Into<String>) {
        self.notice = Some(Notice { text: text.into(), undo: None, since: Instant::now() });
    }

    /// Runs a change to the library, saying so when it fails. Gives its result if it worked.
    fn keep<T>(&mut self, change: impl FnOnce(&mut Library) -> veta_core::Result<T>) -> Option<T> {
        match change(&mut self.library) {
            Ok(result) => Some(result),
            Err(e) => {
                self.say(e.to_string());
                None
            }
        }
    }

    // Folders

    /// Looks through the folders on a thread of its own.
    pub fn rescan(&mut self) {
        if self.scan.is_some() {
            self.scan_again = true;
            return;
        }
        let Some(waker) = self.waker.clone().filter(|_| !self.library.roots().is_empty()) else { return };
        let Some(known) = self.keep(|l| l.known()) else { return };
        let (tx, messages) = channel();
        let work = move || {
            let found = scan::scan(&known, |stage, done, total| {
                let worth_saying = done == total || done % 8 == 0;
                let heard = !worth_saying || tx.send(Message::Progress(stage, done, total)).is_ok();
                if worth_saying {
                    waker();
                }
                heard
            });
            if let Some(found) = found {
                let _ = tx.send(Message::Done(found));
                waker();
            }
        };
        match std::thread::Builder::new().name("scan".into()).spawn(work) {
            Ok(_) => self.scan = Some(Scan { messages, progress: (Stage::Comparing, 0, 0) }),
            Err(e) => self.say(format!("Couldn't look through the folders: {e}")),
        }
    }

    /// Takes what the scan has to say. Says whether anything changed.
    fn drain_scan(&mut self) -> bool {
        let Some(scan) = &mut self.scan else { return false };
        let mut changed = false;
        loop {
            match scan.messages.try_recv() {
                Ok(Message::Progress(stage, done, total)) => scan.progress = (stage, done, total),
                Ok(Message::Done(found)) => {
                    self.scan = None;
                    if let Some(report) = self.keep(|l| l.apply(found)) {
                        self.problems = report.problems;
                    }
                    self.library_changed();
                    if std::mem::take(&mut self.scan_again) {
                        self.rescan();
                    } else {
                        self.look_up();
                    }
                    return true;
                }
                Err(TryRecvError::Empty) => return changed,
                Err(TryRecvError::Disconnected) => {
                    self.scan = None;
                    self.say("Looking through the folders stopped unexpectedly.");
                    return true;
                }
            }
            changed = true;
        }
    }

    pub fn choose_folder(&mut self, tx: &mut Tx) {
        let options = FileDialogOptions { title: "Add a folder".into(), ..Default::default() };
        tx.open_folder(options, |s: &mut App, result, _| match result {
            Ok(Some(path)) => s.add_folders([path]),
            Ok(None) => {}
            Err(e) => s.say(format!("Couldn't open the folder dialog: {e}")),
        });
    }

    pub fn add_folders(&mut self, folders: impl IntoIterator<Item = PathBuf>) {
        for folder in folders {
            self.keep(|l| l.add_root(&folder));
        }
        self.library_changed();
        self.rescan();
    }

    pub fn remove_folder(&mut self, root: RootId) {
        self.keep(|l| l.remove_root(root));
        self.library_changed();
    }

    /// Asks where a folder that isn't there any more is now.
    pub fn find_folder(&mut self, root: RootId, tx: &mut Tx) {
        let options = FileDialogOptions { title: "Where is this folder now?".into(), ..Default::default() };
        tx.open_folder(options, move |s: &mut App, result, _| match result {
            Ok(Some(path)) => {
                s.keep(|l| l.move_root(root, &path));
                s.library_changed();
                s.rescan();
            }
            Ok(None) => {}
            Err(e) => s.say(format!("Couldn't open the folder dialog: {e}")),
        });
    }

    // Views

    pub fn view(&self) -> &View {
        &self.views[self.active]
    }

    /// Changes the active view, shows it at once and saves it a moment later.
    pub fn edit_view(&mut self, change: impl FnOnce(&mut View)) {
        let view = &mut self.views[self.active];
        change(view);
        if !self.unsaved.contains(&view.id) {
            self.unsaved.push(view.id);
        }
        self.unsaved_since = Some(Instant::now());
        self.count(self.active);
        self.refresh();
    }

    pub fn save_views(&mut self) {
        self.unsaved_since = None;
        for id in std::mem::take(&mut self.unsaved) {
            if let Some(view) = self.views.iter().find(|v| v.id == id).cloned() {
                self.keep(|l| l.save_view(view));
            }
        }
    }

    /// Shows the view at `index`, from the top.
    pub fn show_view(&mut self, index: usize, tx: &mut Tx) {
        self.show_tab(Tab::Library, tx);
        if self.active != index {
            self.active = index;
            self.prefs.view = Some(self.view().id);
            self.prefs.save();
            self.search = TextEdit::new("");
            self.collapsed.clear();
            self.selected = None;
            self.filter_edits.clear();
            self.refresh();
            tx.scroll_to_instant("items", 0.0, 0.0);
        }
    }

    /// Adds a view like the active one's types and starts naming it.
    pub fn add_view(&mut self, view: View, tx: &mut Tx) {
        let at = self.views.len();
        let id = view.id;
        self.views.push(view.clone());
        self.counts.push(0);
        self.count(at);
        self.keep(|l| l.save_view(view));
        self.show_view(at, tx);
        self.start_renaming(id);
    }

    /// `base`, or the first of "base 2", "base 3"… that no view is called.
    pub fn free_name(&self, base: &str) -> String {
        let is_free = |n: &str| self.views.iter().all(|v| v.name != n);
        let numbered = (2..).map(|n| format!("{base} {n}"));
        std::iter::once(base.to_owned()).chain(numbered).find(|n| is_free(n)).unwrap_or_default()
    }

    pub fn start_renaming(&mut self, id: ViewId) {
        let Some(view) = self.views.iter().find(|v| v.id == id) else { return };
        self.renaming = Some((id, selected_text(&view.name)));
    }

    /// A field can outlive the renaming by one event, like the editor's.
    pub fn renaming_input(&mut self) -> &mut TextEdit {
        self.renaming.as_mut().map_or(&mut self.closed_input, |(_, edit)| edit)
    }

    pub fn naming_input(&mut self) -> &mut TextEdit {
        self.naming.as_mut().map_or(&mut self.closed_input, |(_, edit)| edit)
    }

    pub fn finish_renaming(&mut self) {
        let Some((id, edit)) = self.renaming.take() else { return };
        let name = edit.text.trim().to_owned();
        let Some(view) = self.views.iter_mut().find(|v| v.id == id) else { return };
        if !name.is_empty() && name != view.name {
            view.name = name;
            let view = view.clone();
            self.keep(|l| l.save_view(view));
        }
    }

    pub fn delete_view(&mut self, id: ViewId, tx: &mut Tx) {
        let Some(at) = self.views.iter().position(|v| v.id == id).filter(|_| self.views.len() > 1) else { return };
        self.save_views();
        if self.keep(|l| l.delete_view(id)).is_none() {
            return;
        }
        let view = self.views.remove(at);
        self.counts.remove(at);
        if self.active == at {
            // Anything but the index that's left, so the new one is shown.
            self.active = usize::MAX;
            self.show_view(at.min(self.views.len() - 1), tx);
        } else if self.active > at {
            self.active -= 1;
        }
        let text = format!("Deleted the view “{}”.", view.name);
        self.notice = Some(Notice { text, undo: Some(Undo::View(Box::new(view), at)), since: Instant::now() });
    }

    /// Takes back what the notice says.
    pub fn undo(&mut self, tx: &mut Tx) {
        match self.notice.take().and_then(|n| n.undo) {
            Some(Undo::View(view, at)) => self.bring_back(*view, at, tx),
            Some(Undo::Merge(merged)) => {
                self.keep(|l| l.unmerge(&merged));
                self.library_changed();
            }
            Some(Undo::Change(before)) => {
                self.save_views();
                self.close_editor();
                self.keep(|l| before.iter().rev().try_for_each(|b| l.undo(b)));
                self.views_changed();
            }
            Some(Undo::Queue(before)) => self.bring_back_queue(*before),
            None => {}
        }
    }

    fn bring_back(&mut self, view: View, at: usize, tx: &mut Tx) {
        let at = at.min(self.views.len());
        self.views.insert(at, view.clone());
        self.counts.insert(at, 0);
        self.count(at);
        if self.active >= at {
            self.active += 1;
        }
        self.keep(|l| l.save_view(view));
        self.save_order();
        self.show_view(at, tx);
    }

    fn save_order(&mut self) {
        let order: Vec<ViewId> = self.views.iter().map(|v| v.id).collect();
        self.keep(|l| l.order_views(&order));
    }

    // What's listed

    /// After anything in the library changed.
    pub fn library_changed(&mut self) {
        self.welcome_people();
        self.welcome_highlights();
        self.counts = vec![0; self.views.len()];
        (0..self.views.len()).for_each(|i| self.count(i));
        let library = &self.library;
        let is_there = |page: &Page| match page {
            Page::Item(id) | Page::Reading(id) => library.item(*id).is_some(),
            Page::Property(id) => library.catalog().get(id).is_some(),
            _ => true,
        };
        self.history.retain(is_there);
        if !is_there(&self.page) {
            let root = match self.tab() {
                Some(Tab::Home) => Page::Home,
                Some(Tab::Graph) => Page::Graph,
                _ => Page::View,
            };
            self.page = self.history.pop().unwrap_or(root);
            self.editor = None;
        }
        self.picks_changed();
        self.check_queue();
        self.home.update(&self.library);
        self.graph.invalidate();
        self.refresh_graph();
        self.update_next();
        self.refresh();
    }

    fn count(&mut self, view: usize) {
        self.counts[view] = evaluate(&self.views[view], self.library.catalog(), self.library.all(), "").order.len();
    }

    /// Works out what the active view lists again.
    pub fn refresh(&mut self) {
        self.shown = evaluate(self.view(), self.library.catalog(), self.library.all(), &self.search.text);
        let types = &self.view().types;
        self.shape = match types.is_empty() {
            false if types.iter().all(|t| t.is_square()) => Shape::Square,
            false if types.iter().all(|t| t.is_watched()) && !self.has_posters() => Shape::Wide,
            _ => Shape::Portrait,
        };
        self.fit_columns();
        self.lay_rows();
    }

    fn lay_rows(&mut self) {
        let grid = self.view().layout == Layout::Grid;
        let columns = self.columns;
        let lay = |items: &[usize], section: Option<usize>, rows: &mut Vec<Row>| match grid {
            true => rows.extend((0..items.len()).step_by(columns).map(|start| Row::Grid { start, section })),
            false => rows.extend(items.iter().map(|&index| Row::Item { index, section })),
        };
        let mut rows = Vec::new();
        if self.shown.sections.is_empty() {
            lay(&self.shown.order, None, &mut rows);
        }
        for (n, section) in self.shown.sections.iter().enumerate() {
            rows.push(Row::Header(n));
            if !self.collapsed.contains(&section.title) {
                lay(&section.items, Some(n), &mut rows);
            }
        }
        self.rows = rows;
        self.version += 1;
    }

    /// The items of a grid's row.
    pub fn cards(&self, start: usize, section: Option<usize>) -> &[usize] {
        let items = section.map_or(&self.shown.order, |n| &self.shown.sections[n].items);
        &items[start.min(items.len())..(start + self.columns).min(items.len())]
    }

    /// How wide cards aim to be: the size set, which is for a portrait one.
    pub fn card_size(&self) -> f32 {
        self.view().card_size.unwrap_or(CARD_SIZE).clamp(*CARD_SIZES.start(), *CARD_SIZES.end())
    }

    pub fn set_card_size(&mut self, size: Option<f32>) {
        self.edit_view(|v| v.card_size = size.map(|s| s.clamp(*CARD_SIZES.start(), *CARD_SIZES.end()).round()));
    }

    /// The width a grid's cards share, from its layout.
    pub fn set_grid_width(&mut self, width: f32) {
        if (self.grid_width - width).abs() >= 1.0 {
            self.grid_width = width;
            if self.fit_columns() {
                self.lay_rows();
            }
        }
    }

    /// As many columns as bring the cards closest to their size. Says whether that changed.
    fn fit_columns(&mut self) -> bool {
        let size = self.card_size() * if self.shape == Shape::Wide { WIDE_CARD } else { 1.0 };
        let gap = crate::view::CARD_GAP;
        let columns = (((self.grid_width + gap) / (size + gap)).round() as usize).max(1);
        std::mem::replace(&mut self.columns, columns) != columns
    }

    pub fn toggle_group(&mut self, title: &str) {
        match self.collapsed.iter().position(|t| t == title) {
            Some(at) => drop(self.collapsed.remove(at)),
            None => self.collapsed.push(title.to_owned()),
        }
        self.lay_rows();
    }

    pub fn toggle_all_groups(&mut self) {
        self.collapsed = match self.collapsed.is_empty() {
            true => self.shown.sections.iter().map(|s| s.title.clone()).collect(),
            false => Vec::new(),
        };
        self.lay_rows();
    }

    // Pages

    /// The tab a page was opened from. Settings are in neither.
    pub fn tab(&self) -> Option<Tab> {
        match (&self.page, self.history.first()) {
            (Page::Settings, _) => None,
            (Page::Home, _) | (_, Some(Page::Home)) => Some(Tab::Home),
            (Page::Graph, _) | (_, Some(Page::Graph)) => Some(Tab::Graph),
            _ => Some(Tab::Library),
        }
    }

    /// The page Back goes to, `None` being the view.
    pub fn previous(&self) -> Option<&Page> {
        self.history.last()
    }

    /// Whether there's nothing to go back to.
    pub fn is_at_root(&self) -> bool {
        matches!(self.page, Page::View | Page::Home | Page::Graph) && self.history.is_empty()
    }

    /// Shows a tab's first page, where it was left.
    pub fn show_tab(&mut self, tab: Tab, tx: &mut Tx) {
        self.close_panel();
        self.close_editor();
        self.stop_finding();
        self.history.clear();
        self.page = match tab {
            Tab::Home => Page::Home,
            Tab::Library => Page::View,
            Tab::Graph => Page::Graph,
        };
        self.refresh_graph();
        self.restore_scroll(tx);
        if self.prefs.tab != tab {
            self.prefs.tab = tab;
            self.prefs.save();
        }
    }

    fn restore_scroll(&self, tx: &mut Tx) {
        match self.page {
            Page::View => {
                let [x, y] = self.scroll.get();
                tx.scroll_to_instant("items", x, y);
            }
            Page::Home => self.restore_home(tx),
            _ => {}
        }
    }

    /// Puts away the searches on an item's page.
    fn stop_finding(&mut self) {
        self.films.finder = None;
        self.merger = None;
    }

    fn go_to(&mut self, page: Page) {
        self.close_panel();
        self.close_editor();
        self.stop_finding();
        if page != self.page {
            let left = std::mem::replace(&mut self.page, page);
            if left != Page::View {
                self.history.push(left);
            }
        }
    }

    pub fn show_item(&mut self, id: ItemId) {
        self.selected = Some(id);
        self.go_to(Page::Item(id));
        self.update_next();
        self.ask_about(id);
    }

    pub fn show_settings(&mut self) {
        self.go_to(Page::Settings);
    }

    /// Back to the page before, or to the view where it was left.
    pub fn go_back(&mut self, tx: &mut Tx) {
        self.close_panel();
        self.close_editor();
        self.stop_finding();
        self.page = self.history.pop().unwrap_or(Page::View);
        self.refresh_graph();
        self.update_next();
        self.restore_scroll(tx);
    }

    pub fn open_item(&self) -> Option<&Item> {
        match self.page {
            Page::Item(id) => self.library.item(id),
            _ => None,
        }
    }

    pub fn toggle_panel(&mut self, panel: Panel) {
        let was_open = self.panel == Some(panel);
        self.close_panel();
        self.panel = (!was_open).then_some(panel);
    }

    pub fn close_panel(&mut self) {
        self.panel = None;
        self.open_select = None;
        self.menu = None;
        self.reorder = None;
        self.finish_renaming();
        self.naming = None;
        if self.unsaved_since.is_some() {
            self.save_views();
        }
    }

    pub fn set_theme(&mut self, theme: Theme) {
        self.prefs.theme = theme;
        self.prefs.save();
    }

    pub fn set_appearance(&mut self, appearance: Appearance) {
        self.prefs.appearance = appearance;
        self.prefs.save();
    }

    // Items

    /// Reads or plays an item here if Veta can, and opens its file in the system's app otherwise. A
    /// series opens what's next in it.
    pub fn open(&mut self, id: ItemId) {
        let id = self.file_item(id);
        if self.library.item(id).is_some_and(|i| i.highlight.is_some()) {
            return self.read_at(id);
        }
        if self.library.item(id).is_some_and(|i| self.plays(i)) {
            return self.play_or_pause(id);
        }
        if self.library.item(id).is_some_and(|i| self.readable(i).is_some()) {
            return self.read(id);
        }
        if let Some(path) = self.main_path(id) {
            self.open_file(id, &path);
        }
    }

    /// The item with the file to open: of a series, what's next in it, or its first when it's
    /// finished.
    fn file_item(&self, id: ItemId) -> ItemId {
        let Some(series) = self.library.item(id).filter(|i| i.is_series()) else { return id };
        let next = self.library.next_in(series).or_else(|| self.library.children(series).next());
        next.map_or(id, |i| i.id)
    }

    /// Opens one of an item's files in the system's app for it, and notes when.
    pub fn open_file(&mut self, id: ItemId, path: &Path) {
        // A desktop hands what it has no app for to a browser, or does nothing.
        let platform = self.library.item(id).filter(|i| i.item_type == ItemType::Game && !self.headless);
        if let Some(game) = platform.filter(|_| !files::has_app(path)) {
            let platform = game.value(property::id::PLATFORM).texts().first().cloned().unwrap_or("these".into());
            return self.say(format!(
                "No app here opens {platform} games. Once an emulator is the default app for its files, it opens from here."
            ));
        }
        // Headless runs don't start other apps.
        let opened = if self.headless { Ok(()) } else { files::open(path) };
        self.note_opened(id, opened);
    }

    /// Has Peri show an album.
    pub fn open_in_peri(&mut self, id: ItemId) {
        let Some((item, peri)) = self.library.item(id).zip(self.peri.as_ref()) else { return };
        let there = item.files.iter().filter(|f| f.missing_since.is_none());
        let songs: Vec<PathBuf> = there.map(|f| f.path.clone()).collect();
        let opened = if self.headless { Ok(()) } else { peri.open(&songs) };
        self.note_opened(id, opened);
    }

    fn note_opened(&mut self, id: ItemId, opened: Result<(), String>) {
        match opened {
            Ok(()) => {
                self.keep(|l| l.mark_opened(id));
                self.library_changed();
            }
            Err(e) => self.say(e),
        }
    }

    pub fn reveal(&mut self, id: ItemId) {
        if let Some(path) = self.main_path(self.file_item(id)) {
            self.reveal_file(&path);
        }
    }

    pub fn reveal_file(&mut self, path: &Path) {
        if let Err(e) = files::reveal(path) {
            self.say(e);
        }
    }

    fn main_path(&self, id: ItemId) -> Option<PathBuf> {
        Some(self.library.item(id)?.main_file()?.path.clone())
    }

    pub fn forget_openings(&mut self, id: ItemId) {
        self.keep(|l| l.forget_openings(id));
        self.library_changed();
    }

    pub fn set_type(&mut self, id: ItemId, item_type: ItemType) {
        self.keep(|l| l.set_type(id, item_type));
        self.library_changed();
        self.look_up();
    }

    /// Gives a file an item of its own and shows it.
    pub fn split(&mut self, file: veta_core::item::FileId) {
        if let Some(new) = self.keep(|l| l.split(file)) {
            self.library_changed();
            self.show_item(new);
        }
    }

    /// The properties the active view offers.
    pub fn offered(&self) -> impl Iterator<Item = &Property> {
        self.library.catalog().for_types(&self.view().types)
    }

    pub fn finish_naming(&mut self) {
        let Some((id, edit)) = self.naming.take() else { return };
        let name = edit.text.trim().to_owned();
        if self.library.catalog().get(&id).is_some_and(|p| p.name != name) {
            self.keep(|l| l.rename_property(&id, &name));
            self.library_changed();
        }
    }

    pub fn delete_property(&mut self, id: &PropertyId) {
        self.save_views();
        self.keep(|l| l.delete_property(id));
        self.library_changed();
    }

    // Reordering

    /// The places a list's rows can be moved between.
    pub fn reorder_range(&self, list: Reorderable) -> Range<usize> {
        match list {
            Reorderable::Views => 0..self.views.len(),
            Reorderable::Sorts => 0..self.view().sorts.len(),
            Reorderable::Columns => 0..self.view().columns.len(),
            // What has played stays where it was.
            Reorderable::Queue => self.player.queue.as_ref().map_or(0..0, |q| q.pos() + 1..q.entries().len()),
        }
    }

    pub fn move_row(&mut self, list: Reorderable, from: usize, to: usize) {
        fn shift<T>(items: &mut Vec<T>, from: usize, to: usize) {
            let item = items.remove(from);
            items.insert(to, item);
        }
        if from == to {
            return;
        }
        match list {
            Reorderable::Views => {
                let active = self.view().id;
                shift(&mut self.views, from, to);
                shift(&mut self.counts, from, to);
                self.active = self.views.iter().position(|v| v.id == active).unwrap_or(0);
                self.save_order();
            }
            Reorderable::Sorts => self.edit_view(|v| shift::<Sort>(&mut v.sorts, from, to)),
            Reorderable::Columns => self.edit_view(|v| shift::<PropertyId>(&mut v.columns, from, to)),
            Reorderable::Queue => self.move_in_queue(from, to),
        }
    }
}

/// A field with all of its text selected, so typing replaces it.
pub fn selected_text(text: &str) -> TextEdit {
    let mut edit = TextEdit::new(text.to_owned());
    edit.anchor = 0;
    edit.focus = text.len();
    edit.focused = true;
    edit
}

/// `AppSpec::poll`: takes what other threads have done, and what's due.
pub fn poll(s: &mut App, now: f64, tx: &mut Tx) -> bool {
    let mut changed = s.drain_scan();
    changed |= s.drain_films(tx);
    changed |= s.drain_people();
    changed |= s.poll_graph(now, tx);
    changed |= s.poll_player(tx);
    changed |= s.poll_reader(tx);
    changed |= s.art.as_ref().is_some_and(Art::drain);
    match s.unsaved_since.map(|at| SAVE_AFTER.saturating_sub(at.elapsed())) {
        Some(Duration::ZERO) => s.save_views(),
        Some(left) => tx.wake_after(left),
        None => {}
    }
    let undo = s.notice.as_ref().filter(|n| n.undo.is_some());
    match undo.map(|n| UNDO_FOR.saturating_sub(n.since.elapsed())) {
        Some(Duration::ZERO) => {
            s.notice = None;
            changed = true;
        }
        Some(left) => tx.wake_after(left),
        None => {}
    }
    changed
}

/// `AppSpec::on_close`: saves what's still being typed.
pub fn on_close(s: &mut App, _tx: &mut Tx) {
    s.save_key();
    s.put_away();
    s.close_book();
    s.close_editor();
    s.close_panel();
}
