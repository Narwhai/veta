//! The window driven headlessly, by pointer and keyboard.

use std::path::PathBuf;

use rune::{Env, Key, KeyEvent, Mods, Runtime};
use veta_core::Library;
use veta_core::item::Item;
use veta_core::query::{Direction, Node, Operator};
use veta_core::value::Value;

use crate::app::{App, Cell, Page, on_key, poll};
use crate::prefs::Prefs;
use crate::view::view;

/// The window over a library of four things, and the folder they're in.
struct Window {
    rt: Runtime<App>,
    dir: PathBuf,
}

impl Drop for Window {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Window {
    /// The files hold nothing readable, so everything comes from their names.
    fn open() -> Window {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("veta-window-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["Dune.epub", "Solenoid.epub", "Alien (Ridley Scott, 1979).mkv", "Stalker (1980).mkv"] {
            std::fs::write(dir.join(name), name).unwrap();
        }
        let mut library = Library::in_memory().unwrap();
        library.add_root(&dir).unwrap();
        let found = veta_core::scan::scan(&library.known().unwrap(), |_, _, _| true).unwrap();
        library.apply(found).unwrap();
        let mut app = App::new(library, Vec::new(), Prefs::memory());
        app.setup(std::sync::Arc::new(|| {}), true);
        let mut rt = Runtime::new(app, view, (1180.0, 780.0), Env::new(true, 1.0));
        rt.on_key = Some(on_key);
        rt.poll = Some(poll);
        rt.frame(0.0);
        let mut window = Window { rt, dir };
        window.settle();
        window
    }

    fn settle(&mut self) {
        for _ in 0..30 {
            self.rt.frame(1.0 / 60.0);
        }
    }

    fn click(&mut self, key: &str) {
        let (x, y) = self.rt.find(key).unwrap_or_else(|| panic!("no element {key}"));
        self.rt.pointer_down(x, y);
        self.rt.pointer_up(x, y);
        self.settle();
    }

    fn key(&mut self, key: Key) {
        self.rt.key(KeyEvent { key, mods: Mods::default() });
        self.settle();
    }

    fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            self.rt.key(KeyEvent { key: Key::Text(c.to_string()), mods: Mods::default() });
        }
        self.settle();
    }

    /// Picks an option of a select.
    fn choose(&mut self, select: &str, option: &str) {
        self.click(&format!("{select}-trigger"));
        let is_option = |e: &rune::ElementInfo| e.role == "option" && e.label.as_deref() == Some(option);
        let found = self.rt.elements().into_iter().find(is_option);
        let [x, y, w, h] = found.unwrap_or_else(|| panic!("{select} has no option {option}")).visible;
        self.rt.pointer_down(x + w / 2.0, y + h / 2.0);
        self.rt.pointer_up(x + w / 2.0, y + h / 2.0);
        self.settle();
    }

    fn app(&self) -> &App {
        &self.rt.state
    }

    fn titles(&self) -> Vec<&str> {
        let items = self.app().library.items();
        self.app().shown.order.iter().map(|&i| items[i].title()).collect()
    }

    fn item(&self, title: &str) -> &Item {
        self.app().library.items().iter().find(|i| i.title() == title).unwrap_or_else(|| panic!("no item {title}"))
    }

    fn open_item(&mut self, title: &str) {
        let key = format!("card-{}", self.item(title).id);
        self.click(&key);
        assert!(matches!(self.app().page, Page::Item(_)));
    }

    fn has(&self, key: &str) -> bool {
        self.rt.find(key).is_some()
    }
}

#[test]
fn the_sidebar_switches_views_and_a_card_opens_its_page() {
    let mut w = Window::open();
    assert_eq!(w.titles(), ["Alien", "Dune", "Solenoid", "Stalker"]);
    assert_eq!(w.app().counts, [4, 2, 2]);
    let movies = format!("view-{}", w.app().views[2].id);
    w.click(&movies);
    assert_eq!(w.titles(), ["Alien", "Stalker"]);
    w.open_item("Alien");
    assert!(w.has("item-title") && !w.has("toolbar"));
    w.click("back");
    assert_eq!(w.app().page, Page::View);
    assert_eq!(w.app().active, 2, "back in the view it was opened from");
}

#[test]
fn a_value_is_edited_in_place_and_can_go_back() {
    let mut w = Window::open();
    w.open_item("Alien");
    w.click("value-rating");
    w.type_text("great");
    w.key(Key::Enter);
    assert!(w.has("property-error"), "a rating is a number");
    w.key(Key::Escape);
    assert!(w.item("Alien").value("rating").is_none() && !w.has("property-error"));
    w.click("value-rating");
    w.type_text("9.5");
    w.key(Key::Enter);
    assert_eq!(w.item("Alien").value("rating"), &Value::Number(9.5));
    assert!(w.app().editor.is_none());

    // The year came from the file's name. Typing replaces it, and leaving the field saves it.
    w.click("value-year");
    w.type_text("1978");
    w.click("value-status");
    assert_eq!(w.item("Alien").value("year"), &Value::Number(1978.0));
    w.click("choice1");
    assert_eq!(w.item("Alien").value("status"), &Value::Text("In progress".into()));
    w.click("reset-year");
    assert_eq!(w.item("Alien").value("year"), &Value::Number(1979.0));

    // Emptying what a file says hides it; emptying what nothing says just clears it.
    w.click("value-year");
    w.key(Key::Backspace);
    w.key(Key::Enter);
    assert!(w.item("Alien").value("year").is_none() && w.has("reset-year"));
    w.click("value-status");
    w.key(Key::Backspace);
    w.key(Key::Enter);
    assert!(!w.has("reset-status"));
}

#[test]
fn lists_take_values_one_after_another() {
    let mut w = Window::open();
    w.open_item("Alien");
    w.click("value-director");
    w.type_text("Someone");
    w.key(Key::Enter);
    w.type_text("someone");
    w.key(Key::Enter);
    let directors = |w: &Window| w.item("Alien").value("director").texts().to_vec();
    assert_eq!(directors(&w), ["Ridley Scott", "Someone"], "said twice, kept once");
    w.key(Key::Escape);
    w.click("remove-director-0");
    assert_eq!(directors(&w), ["Someone"]);
    w.click("remove-director-0");
    assert!(directors(&w).is_empty());
    w.click("reset-director");
    assert_eq!(directors(&w), ["Ridley Scott"]);
}

#[test]
fn a_property_is_made_on_an_items_page() {
    let mut w = Window::open();
    w.open_item("Dune");
    w.click("add-property");
    w.type_text("Mood");
    w.key(Key::Enter);
    assert_eq!(w.app().editor.as_ref().map(|e| &e.cell), Some(&Cell::Kind("Mood".into())));
    w.key(Key::Down);
    w.key(Key::Down);
    w.key(Key::Enter);
    w.type_text("Calm");
    w.key(Key::Enter);
    w.key(Key::Escape);
    let id = w.app().library.catalog().find("Mood").expect("the property").id.clone();
    assert_eq!(w.item("Dune").value(id.as_str()), &Value::List(vec!["Calm".into()]));

    // Another item is offered it, with its value.
    w.key(Key::Escape);
    w.open_item("Solenoid");
    w.click("add-property");
    w.type_text("moo");
    w.click(&format!("add-{}", id.as_str()));
    w.click("choice0");
    assert_eq!(w.item("Solenoid").value(id.as_str()).texts(), ["Calm"]);

    w.rt.update(|s, _| s.show_settings());
    w.settle();
    w.click(&format!("delete-{}", id.as_str()));
    assert!(w.app().notice.as_ref().is_some_and(|n| n.text.contains("2 items have Mood")));
}

#[test]
fn a_filter_is_built_from_the_toolbar_and_saved_with_the_view() {
    let mut w = Window::open();
    w.click("filter");
    w.click("add-filter");
    assert_eq!(w.titles().len(), 4, "one waiting for its value filters nothing");
    w.choose("property-0", "Year");
    w.choose("operator-0", "≥");
    w.click("value-0");
    w.type_text("1980");
    assert_eq!(w.titles(), ["Stalker"]);
    let Node::Condition(c) = &w.app().view().filter.children[0] else { panic!("a condition") };
    assert_eq!((c.property.as_str(), c.op, c.value.as_str()), ("year", Operator::Ge, "1980"));
    w.key(Key::Escape);
    w.key(Key::Escape);
    assert!(w.app().panel.is_none());
    assert_eq!(w.app().library.views()[0].filter, w.app().view().filter, "saved as the panel closed");
    assert_eq!(w.app().counts[0], 1);
    w.click("filter");
    w.click("remove-0");
    assert_eq!(w.titles().len(), 4);
}

#[test]
fn a_table_sorts_by_the_name_that_is_pressed() {
    let mut w = Window::open();
    w.click("layout-table");
    assert!(w.has("names") && !w.has("card-size"));
    w.click("name-year");
    assert_eq!(w.titles(), ["Alien", "Stalker", "Dune", "Solenoid"], "the ones without a year last");
    w.click("name-year");
    assert_eq!(w.app().view().sorts[0].direction, Direction::Desc);
    assert_eq!(w.titles(), ["Stalker", "Alien", "Dune", "Solenoid"]);
    w.click("name-year");
    assert!(w.app().view().sorts.is_empty());
}

#[test]
fn views_are_made_named_deleted_and_brought_back() {
    let mut w = Window::open();
    w.click("add-view");
    w.type_text("Favorites");
    w.key(Key::Enter);
    let names = |w: &Window| w.app().library.views().iter().map(|v| v.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(&w), ["Everything", "Books", "Movies", "Favorites"]);
    assert_eq!(w.app().active, 3);

    let first = w.app().views[0].id;
    w.rt.update(|s, tx| s.delete_view(first, tx));
    w.settle();
    assert_eq!((names(&w).len(), w.app().view().name.as_str()), (3, "Favorites"), "the one shown stays");
    w.click("notice-undo");
    assert_eq!(names(&w), ["Everything", "Books", "Movies", "Favorites"], "where it was");
    assert!(w.app().notice.is_none());

    let (x, y) = w.rt.find(&format!("view-{first}")).unwrap();
    w.rt.pointer_down(x, y);
    for step in 1..=5 {
        w.rt.pointer_move(x, y + step as f32 * 15.0);
        w.rt.frame(1.0 / 60.0);
    }
    w.rt.pointer_up(x, y + 75.0);
    w.settle();
    assert_eq!(names(&w), ["Books", "Movies", "Everything", "Favorites"]);
}

#[test]
fn the_keyboard_moves_through_cards_and_opens_one() {
    let mut w = Window::open();
    let selected = |w: &Window| w.app().selected.map(|id| w.app().library.item(id).unwrap().title().to_owned());
    w.key(Key::Right);
    assert_eq!(selected(&w).as_deref(), Some("Alien"));
    w.key(Key::Right);
    w.key(Key::Right);
    w.key(Key::Left);
    assert_eq!(selected(&w).as_deref(), Some("Dune"));
    w.key(Key::Enter);
    assert_eq!(w.app().page, Page::Item(w.item("Dune").id));
    w.key(Key::Escape);
    w.key(Key::Text("/".into()));
    w.type_text("stal");
    assert_eq!(w.titles(), ["Stalker"]);
    w.key(Key::Escape);
    assert_eq!(w.titles().len(), 4);
}

#[test]
fn groups_fold_and_their_items_are_counted_once() {
    let mut w = Window::open();
    w.click("group");
    w.click("add-group");
    w.choose("group-property", "Director");
    w.key(Key::Escape);
    w.key(Key::Escape);
    assert_eq!(
        w.app().shown.sections.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(),
        ["Ridley Scott", "No director"]
    );
    let rows = w.app().rows.len();
    w.click("group0");
    assert_eq!(w.app().rows.len(), rows - 1);
    assert!(w.has("group1"));
}

#[test]
fn an_empty_library_asks_for_a_folder() {
    let app = App::new(Library::in_memory().unwrap(), Vec::new(), Prefs::memory());
    let mut rt = Runtime::new(app, view, (1180.0, 780.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.find("welcome-add").is_some());
}

/// As in a real window: the scan and the pictures come from threads of their own.
#[test]
fn a_scan_and_pictures_arrive_from_their_threads() {
    let w = Window::open();
    let mut library = Library::in_memory().unwrap();
    library.add_root(&w.dir).unwrap();
    let mut app = App::new(library, Vec::new(), Prefs::memory());
    app.setup(std::sync::Arc::new(|| {}), false);
    let mut rt = Runtime::new(app, view, (1180.0, 780.0), Env::new(true, 1.0));
    rt.poll = Some(poll);
    let mut frames = 0;
    let mut wait = |rt: &mut Runtime<App>, what: &str, done: &dyn Fn(&App) -> bool| {
        while !done(&rt.state) {
            rt.frame(1.0 / 60.0);
            frames += 1;
            assert!(frames < 2000, "{what}");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    };
    rt.frame(0.0);
    wait(&mut rt, "the scan ends", &|s| s.scan.is_none() && s.shown.order.len() == 4);
    assert_eq!(rt.state.problems.len(), 4, "none of them can be read");
    rt.frame(1.0 / 60.0);
    // Asked for by the cards, and found to be missing.
    let settled = |s: &App| s.library.items().iter().all(|i| s.art.as_ref().unwrap().is_known(i.main_file().unwrap()));
    wait(&mut rt, "the pictures are looked for", &settled);
}
