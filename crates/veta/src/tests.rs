//! The window driven headlessly, by pointer and keyboard.

use std::path::PathBuf;

use rune::{Env, Key, KeyEvent, Mods, PhysicalInput, Runtime};
use veta_core::Library;
use veta_core::item::Item;
use veta_core::online::{Answer, Credit, Film, Match, Role, Service, Work};
use veta_core::property::{ItemType, id};
use veta_core::query::{Direction, Node, Operator};
use veta_core::value::Value;

use crate::app::films::{connect_for_show, connect_to};
use crate::app::home::{Shelf, Strip};
use crate::app::{App, Cell, Page, Tab, on_key, poll};
use crate::prefs::Prefs;
use crate::reader::Card;
use crate::view::view;

const HEIGHT: f32 = 780.0;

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
        Window::over(&["Dune.epub", "Solenoid.epub", "Alien (Ridley Scott, 1979).mkv", "Stalker (1980).mkv"])
    }

    fn over(files: &[&str]) -> Window {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("veta-window-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for name in files {
            std::fs::write(dir.join(name), name).unwrap();
        }
        let mut library = Library::in_memory().unwrap();
        library.add_root(&dir).unwrap();
        let found = veta_core::scan::scan(&library.known().unwrap(), |_, _, _| true).unwrap();
        library.apply(found).unwrap();
        let mut app = App::new(library, Vec::new(), Prefs::memory());
        app.setup(std::sync::Arc::new(|| {}), true);
        let mut rt = Runtime::new(app, view, (1180.0, HEIGHT), Env::new(true, 1.0));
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

    /// Lets what waits for a moment of quiet happen.
    fn wait(&mut self) {
        self.settle();
        std::thread::sleep(std::time::Duration::from_millis(100));
        self.rt.update(|s, tx| _ = poll(s, 0.0, tx));
        self.settle();
    }

    fn click(&mut self, key: &str) {
        let find = |w: &Window| w.rt.find(key).unwrap_or_else(|| panic!("no element {key}"));
        if !(0.0..HEIGHT).contains(&find(self).1) {
            self.rt.update(|_, tx| tx.scroll_into_view(key));
            self.settle();
        }
        let (x, y) = find(self);
        self.rt.pointer_down(x, y);
        self.rt.pointer_up(x, y);
        self.settle();
    }

    fn click_with(&mut self, mods: Mods, key: &str) {
        self.rt.physical_input(PhysicalInput::Modifiers(mods));
        self.click(key);
        self.rt.physical_input(PhysicalInput::Modifiers(Mods::NONE));
    }

    fn right_click(&mut self, key: &str) {
        let (x, y) = self.rt.find(key).unwrap_or_else(|| panic!("no element {key}"));
        self.rt.secondary_down(x, y);
        self.rt.secondary_up(x, y);
        self.settle();
    }

    /// Presses the menu's item with this label.
    fn choose_from_menu(&mut self, label: &str) {
        let is_it = |e: &rune::ElementInfo| e.role == "menuitem" && e.label.as_deref() == Some(label);
        let found = self.rt.elements().into_iter().find(is_it);
        let [x, y, w, h] = found.unwrap_or_else(|| panic!("the menu has no {label}")).visible;
        self.rt.pointer_down(x + w / 2.0, y + h / 2.0);
        self.rt.pointer_up(x + w / 2.0, y + h / 2.0);
        self.settle();
    }

    fn key(&mut self, key: Key) {
        self.key_with(Mods::default(), key);
    }

    fn key_with(&mut self, mods: Mods, key: Key) {
        self.rt.key(KeyEvent { key, mods });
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
        if option.is_ascii() {
            // Long lists scroll, and typing finds what's out of sight.
            self.type_text(option);
            return self.key(Key::Enter);
        }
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
    w.click(&format!("custom-{}", id.as_str()));
    assert_eq!(w.app().page, Page::Property(id));
    w.click("delete-property");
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

fn film(id: u64, title: &str, year: u32, director: &str) -> Film {
    let credit = Credit { person: id, name: director.into(), role: Role::Director, character: None, picture: None };
    Film {
        id,
        title: title.into(),
        original_title: title.into(),
        released: Some(format!("{year}-03-01")),
        credits: vec![credit],
        ..Film::default()
    }
}

/// A window with lookups on, where Alien could be two films.
fn window_with_matches() -> Window {
    let mut w = Window::open();
    let app = &mut w.rt.state;
    connect_for_show(app);
    let due = app.library.due().unwrap();
    let alien = due.into_iter().find(|l| l.title == "Alien").unwrap();
    assert_eq!((alien.year, alien.directors.clone()), (Some(1979), vec!["Ridley Scott".to_owned()]));
    let films = vec![film(1, "Alien", 1979, "Ridley Scott"), film(2, "Alien", 1980, "Someone Else")];
    app.library.answer(&[(alien, Answer::Unsure(films))]).unwrap();
    app.library_changed();
    // The window only draws again after an event.
    w.key(Key::Right);
    w
}

#[test]
fn films_are_looked_up_in_the_background() {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for mut stream in listener.incoming().map_while(Result::ok) {
            let mut lines = BufReader::new(stream.try_clone().unwrap()).lines().map_while(Result::ok);
            let asked = lines.next().unwrap_or_default();
            lines.take_while(|l| !l.is_empty()).for_each(drop);
            let body = match asked.as_str() {
                a if a.contains("query=Alien") => r#"{"results":[{"id":348,"release_date":"1979-05-25"}]}"#,
                a if a.contains("/movie/348") => {
                    r#"{"id":348,"title":"Alien","release_date":"1979-05-25","genres":[{"name":"Horror"}],
                        "credits":{"crew":[{"id":578,"name":"Ridley Scott","job":"Director"}],"cast":[]}}"#
                }
                _ => r#"{"results":[]}"#,
            };
            let _ =
                write!(stream, "HTTP/1.1 200 OK\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{body}", body.len());
        }
    });
    let mut w = Window::open();
    connect_to(&mut w.rt.state, &address);
    let start = std::time::Instant::now();
    while w.app().films.run.is_some() {
        assert!(start.elapsed().as_secs() < 20, "it goes on for ever");
        std::thread::sleep(std::time::Duration::from_millis(10));
        w.rt.frame(1.0 / 60.0);
    }
    assert_eq!(w.item("Alien").value("genre").texts(), ["Horror"]);
    assert_eq!(w.item("Stalker").matched, Match::NotFound);
    assert_eq!(w.app().films.trouble, None);
    assert!(w.app().library.due().unwrap().is_empty());
}

#[test]
fn films_are_offered_once_and_only_looked_up_when_accepted() {
    let mut w = Window::open();
    assert!(w.has("films-offer") && !w.app().can_look_up(ItemType::Movie));
    w.click("films-later");
    assert!(!w.has("films-offer"));
    assert_eq!(w.app().prefs.asks(Service::Tmdb), Some(false));

    let mut w = Window::open();
    w.click("films-accept");
    // Tests are built without a key, so it asks for one.
    assert_eq!((&w.app().page, w.app().prefs.asks(Service::Tmdb)), (&Page::Settings, Some(true)));
    assert!(!w.app().can_look_up(ItemType::Movie));
    w.type_text("abc123");
    w.key(Key::Enter);
    assert_eq!(w.app().prefs.tmdb_key, "abc123");
    assert!(w.app().can_look_up(ItemType::Movie));
    w.click("films-off");
    assert!(!w.app().can_look_up(ItemType::Movie));
    assert_eq!(w.app().prefs.tmdb_key, "abc123", "kept for the next time");
}

#[test]
fn comics_are_offered_on_their_own_and_need_no_key() {
    let mut w = window_with_series();
    // One thing is asked at a time: there's a show too.
    assert!(w.has("films-offer") && !w.has("comics-offer"));
    w.click("films-later");
    assert!(!w.has("films-offer") && w.has("comics-offer"));
    w.click("comics-accept");
    assert!(!w.has("comics-offer"));
    assert!(w.app().can_look_up(ItemType::Comic) && !w.app().can_look_up(ItemType::Show));
    assert_eq!(
        (w.app().prefs.asks(Service::Tmdb), w.app().prefs.asks(Service::MangaUpdates)),
        (Some(false), Some(true))
    );
    w.click("settings");
    w.click("comics-off");
    assert!(!w.app().can_look_up(ItemType::Comic));
}

#[test]
fn a_matched_comic_says_how_much_of_it_is_here() {
    let mut w = window_with_series();
    connect_for_show(&mut w.rt.state);
    let due = w.app().library.due().unwrap();
    let monster = due.into_iter().find(|l| l.title == "Monster").unwrap();
    assert_eq!((monster.kind, monster.last_volume), (ItemType::Comic, Some(3)));
    let author = Credit { person: 1, name: "Naoki Urasawa".into(), role: Role::Author, character: None, picture: None };
    let page = Some("https://www.mangaupdates.com/series/x7a8kfp/monster".to_owned());
    let found =
        Film { work: Work::Comic, page, volumes: Some(18), credits: vec![author], ..film(7, "Monsutaa", 1994, "") };
    w.rt.update(|s, _| {
        s.library.answer(&[(monster, Answer::Sure(Box::new(found)))]).unwrap();
        s.library_changed();
    });
    w.open_item("Monster");
    assert_eq!(w.item("Monster").value("author").texts(), ["Naoki Urasawa"]);
    let byline = w.rt.elements().into_iter().find(|e| e.key.as_deref().is_some_and(|k| k.ends_with("by-more-0")));
    let said = byline.map(|e| format!("{e:?}")).unwrap_or_default();
    assert!(said.contains("3 of 18 volumes"), "{said}");
    w.click("film-page");
    assert!(format!("{:?}", w.rt.take_url_requests()).contains("mangaupdates.com/series/x7a8kfp"));
}

#[test]
fn a_film_to_check_is_chosen_from_the_ones_it_could_be() {
    let mut w = window_with_matches();
    w.click("films-check");
    assert_eq!(w.app().page, Page::Matches);
    let id = w.item("Alien").id;
    w.click(&format!("film-{id}-1"));
    assert_eq!(w.item("Alien").film().map(|f| f.id), Some(1));
    assert_eq!(w.item("Alien").value("match"), &Value::Text("Matched".into()));
    assert!(!w.has("films-check") && !w.has(&format!("check-{id}")));
}

#[test]
fn films_go_by_the_title_set_in_settings() {
    let mut w = window_with_matches();
    let id = w.item("Alien").id;
    let found = Film { original_title: "Alien, el octavo pasajero".into(), ..film(1, "Alien", 1979, "Ridley Scott") };
    w.rt.state.choose_film(id, &found);
    w.click("settings");
    w.click("titles-original");
    assert_eq!(w.app().library.item(id).unwrap().title(), "Alien, el octavo pasajero");
    w.click("back");
    w.open_item("Alien, el octavo pasajero");
    assert!(w.has("property-english_title") && !w.has("property-original_title"));
    w.click("settings");
    w.click("titles-english");
    w.click("back");
    assert!(!w.has("property-english_title") && w.has("property-original_title"));
}

#[test]
fn a_wrong_film_is_put_right_from_its_page() {
    let mut w = window_with_matches();
    w.open_item("Alien");
    let id = w.item("Alien").id;
    w.click(&format!("film-{id}-2"));
    assert_eq!(w.item("Alien").value("director").texts(), ["Someone Else"]);
    assert!(w.has("film-page") && !w.has(&format!("chooser-{id}")));
    w.click("film-find");
    assert_eq!(w.app().films.finder.as_ref().unwrap().input.text, "Alien");
    w.key(Key::Escape);
    assert!(!w.has("film-search") && matches!(w.app().page, Page::Item(_)), "Escape only closes the search");
    w.click("film-find");
    w.click(&format!("film-none-{id}"));
    assert_eq!(w.item("Alien").value("director").texts(), ["Ridley Scott"], "back to what its name says");
    assert_eq!(w.item("Alien").matched, Match::Refused);
    w.click("film-find");
    w.click(&format!("film-again-{id}"));
    assert_eq!(w.item("Alien").matched, Match::Unknown);
}

#[test]
fn home_and_the_library_are_tabs_that_remember_where_they_were() {
    let mut w = Window::open();
    assert!(w.has("sidebar") && w.app().tab() == Some(Tab::Library));
    w.click("home-tab");
    assert_eq!((&w.app().page, w.app().prefs.tab), (&Page::Home, Tab::Home));
    assert!(!w.has("sidebar") && w.has("strip-added") && !w.has("strip-opened"));

    // A page opened from Home is Home's, and goes back there.
    let dune = w.item("Dune").id;
    w.click(&format!("strip-added-{dune}"));
    assert_eq!(w.app().tab(), Some(Tab::Home));
    assert!(!w.has("sidebar") && w.has("item-title"));
    w.click("settings");
    assert_eq!(w.app().tab(), None);
    w.key(Key::Escape);
    w.key(Key::Escape);
    assert_eq!(w.app().page, Page::Home);
    w.key(Key::Escape);
    assert_eq!(w.app().page, Page::Home, "there's nothing before it");

    w.key(Key::Text("/".into()));
    assert_eq!(w.app().tab(), Some(Tab::Library), "searching is the library's");
    assert!(w.app().search.focused);
}

#[test]
fn homes_strips_scroll_and_come_back_as_they_were() {
    let names: Vec<String> = (1..=30).map(|n| format!("Book {n:02}.epub")).collect();
    let mut w = Window::over(&names.iter().map(String::as_str).collect::<Vec<_>>());
    w.click("home-tab");
    assert_eq!(w.app().home.added.len(), 20);
    let at = |w: &Window| w.app().home.strips[Strip::Added as usize].get()[0];
    w.click("strip-added-back");
    assert_eq!(at(&w), 0.0);
    w.click("strip-added-forward");
    w.settle();
    let scrolled = at(&w);
    assert!(scrolled > 300.0, "{scrolled}");
    // One of those in the middle now.
    let shown = w.app().home.added[8];
    let id = w.app().library.items()[shown].id;
    w.click(&format!("strip-added-{id}"));
    assert!(matches!(w.app().page, Page::Item(_)));
    w.click("back");
    w.settle();
    assert_eq!(at(&w), scrolled);
}

#[test]
fn what_is_opened_and_started_shows_on_home() {
    let mut w = Window::open();
    let (alien, stalker) = (w.item("Alien").id, w.item("Stalker").id);
    w.rt.update(|s, _| s.open(alien));
    w.rt.update(|s, _| s.open(stalker));
    w.rt.update(|s, _| s.set_status(&[stalker], Some("In progress")));
    w.click("home-tab");
    let titles = |w: &Window, items: &[usize]| -> Vec<String> {
        items.iter().map(|&n| w.app().library.items()[n].title().to_owned()).collect()
    };
    let home = &w.app().home;
    assert_eq!(titles(&w, &home.continued), ["Stalker"]);
    assert_eq!(titles(&w, &home.opened), ["Alien"], "not what's in progress as well");
    // Both films have been opened, so there are only books left to pick from.
    assert_eq!(home.pickable, [ItemType::Book]);
    assert_eq!(home.picks.len(), 2);
    assert!(w.has("strip-continued") && w.has("strip-opened") && w.has("picks") && !w.has("pick"));

    w.rt.update(|s, _| s.forget_openings(alien));
    assert!(w.app().home.opened.is_empty());
    w.rt.update(|s, _| s.set_status(&[stalker], None));
    w.settle();
    assert!(!w.has("strip-continued"));
}

#[test]
fn homes_lists_lead_to_everything_they_count() {
    let mut w = Window::open();
    w.click("home-tab");
    assert!(w.has("total-Movies") && w.has("total-Books") && !w.has("total-Shows"));
    w.click("top-directors-0");
    // A director's list is their page.
    let alien = w.item("Alien").id;
    let scott = w.app().library.person(alien, "Ridley Scott").unwrap().id;
    assert_eq!(w.app().page, Page::Item(scott));
    assert!(w.has(&format!("work-{alien}")) && !w.has(&format!("work-{}", w.item("Dune").id)));
    w.click(&format!("work-{alien}"));
    w.click("back");
    assert_eq!(w.app().page, Page::Item(scott));
    w.click("back");
    w.click("top-decades-1");
    assert_eq!(w.app().page, Page::Shelf(Shelf::Decade(1970)));
    w.click("keep-shelf");
    assert_eq!((w.app().tab(), w.app().view().name.as_str()), (Some(Tab::Library), "1970s"));
    assert_eq!(w.titles(), ["Alien"]);
}

/// The files can't be read as comics, but their names say what they are.
fn window_with_series() -> Window {
    let mut files: Vec<String> = (1..=3).map(|n| format!("Monster v0{n} (2006).cbz")).collect();
    files.extend(["S01E01", "S01E02", "S02E01"].map(|n| format!("Blossoms.Shanghai.{n}.1080p.mkv")));
    Window::over(&files.iter().map(String::as_str).collect::<Vec<_>>())
}

#[test]
fn a_series_is_one_card_with_its_parts_on_its_page() {
    let mut w = window_with_series();
    assert_eq!(w.titles(), ["Blossoms Shanghai", "Monster"]);
    let names: Vec<&str> = w.app().views.iter().map(|v| v.name.as_str()).collect();
    assert_eq!(names, ["Everything", "Books", "Movies", "Shows", "Comics"]);
    w.open_item("Monster");
    let parts = w.item("Monster").children.clone();
    assert!(parts.iter().all(|id| w.has(&format!("part-{id}"))) && !w.has("item-files"));
    assert_eq!(w.app().next_part, Some(parts[0]));

    // Marking one moves on to the next, and says how far along the series is.
    w.click(&format!("mark-{}", parts[0]));
    assert_eq!(w.app().next_part, Some(parts[1]));
    assert_eq!(w.item("Monster").value("status"), &Value::Text("In progress".into()));
    w.click("item-open");
    let opened = |w: &Window, id| w.app().library.item(id).unwrap().opened.is_some();
    assert!(opened(&w, parts[1]) && !opened(&w, parts[0]), "it opens what's next");
    w.click("group-0-mark");
    assert_eq!(w.item("Monster").value("status"), &Value::Text("Finished".into()));
    w.click("group-0-mark");
    assert!(w.item("Monster").value("status").is_none());

    // A volume's page leads back to its series.
    w.click(&format!("part-{}", parts[2]));
    assert_eq!(w.app().open_item().map(|i| i.title()), Some("Monster vol. 3"));
    w.click("item-series");
    assert_eq!(w.app().open_item().map(|i| i.title()), Some("Monster"));
}

#[test]
fn seasons_fold_but_the_one_to_go_on_with() {
    let mut w = window_with_series();
    w.open_item("Blossoms Shanghai");
    let parts = w.item("Blossoms Shanghai").children.clone();
    let shown = |w: &Window| parts.iter().map(|id| w.has(&format!("part-{id}"))).collect::<Vec<_>>();
    assert_eq!(shown(&w), [true, true, false]);
    w.click("group-2");
    assert_eq!(shown(&w), [true, true, true]);
    w.click("group-1");
    assert_eq!(shown(&w), [false, false, true]);
    // Finishing a series from its menu finishes everything in it.
    let show = w.item("Blossoms Shanghai").id;
    w.rt.update(|s, _| s.set_status(&[show], Some("Finished")));
    assert_eq!(w.item("Blossoms Shanghai").value("parts_finished"), &Value::Number(3.0));
    w.rt.update(|s, _| s.set_status(&[show], None));
    assert!(w.item("Blossoms Shanghai").value("parts_finished").is_none());
}

#[test]
fn an_empty_library_asks_for_a_folder() {
    let app = App::new(Library::in_memory().unwrap(), Vec::new(), Prefs::memory());
    let mut rt = Runtime::new(app, view, (1180.0, HEIGHT), Env::new(true, 1.0));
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
    let mut rt = Runtime::new(app, view, (1180.0, HEIGHT), Env::new(true, 1.0));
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

#[test]
fn two_copies_are_made_one_and_two_again() {
    let mut w = Window::over(&[
        "Make It Stick.pdf",
        "Make It Stick - The Science of Learning.epub",
        "Dune.epub",
        "Alien (Ridley Scott, 1979).mkv",
    ]);
    let kept =
        w.app().library.items().iter().find(|i| i.item_type == ItemType::Book && i.title() != "Dune").unwrap().id;
    w.rt.update(|s, _| s.show_item(kept));
    w.settle();
    assert!(w.app().has_copies);
    w.click("item-merge");
    let item = |w: &Window| w.app().library.item(kept).cloned().unwrap();
    // A film is never offered, nor is what has another title until it's typed.
    let offered = |w: &Window| w.app().mergeable(&item(w)).iter().map(|i| i.title().to_owned()).collect::<Vec<_>>();
    let alike = offered(&w);
    assert_eq!(alike.len(), 1, "{alike:?}");
    let other = w.item(&alike[0]).id;
    w.type_text("dun");
    assert_eq!(offered(&w), ["Dune"]);
    w.key(Key::Escape);
    assert!(!w.has("merge-search"));

    w.click("item-merge");
    w.click(&format!("merge-{other}"));
    assert_eq!((item(&w).files.len(), w.app().library.items().len()), (2, 3));
    assert!(!w.has("merger") && w.app().library.item(other).is_none());
    assert!(!w.app().has_copies);
    w.click("notice-undo");
    assert_eq!((item(&w).files.len(), w.app().library.items().len()), (1, 4));
    assert!(w.app().library.item(other).is_some() && w.app().notice.is_none());
}

#[test]
fn books_are_offered_once_films_have_been_answered_for() {
    let mut w = Window::open();
    assert!(w.has("films-offer") && !w.has("books-offer"));
    w.click("films-later");
    assert!(w.has("books-offer"));
    w.click("books-accept");
    assert!(w.app().can_look_up(ItemType::Book) && !w.app().can_look_up(ItemType::Movie));
    w.open_item("Dune");
    w.click("film-find");
    assert!(w.has("film-search"));
}

#[test]
fn several_things_are_picked_and_changed_at_once() {
    let mut w = Window::open();
    let card = |w: &Window, title: &str| format!("card-{}", w.item(title).id);
    let picked = |w: &Window| {
        w.app().picked.iter().map(|i| w.app().library.item(*i).unwrap().title().to_owned()).collect::<Vec<_>>()
    };
    let sorted = |mut v: Vec<String>| {
        v.sort();
        v
    };
    // Alien, Dune, Solenoid, Stalker.
    let (dune, stalker, alien) = (card(&w, "Dune"), card(&w, "Stalker"), card(&w, "Alien"));
    assert!(!w.has("pick-bar"));
    w.click_with(Mods::CMD, &dune);
    assert_eq!((picked(&w), &w.app().page), (vec!["Dune".to_owned()], &Page::View));
    w.click_with(Mods::SHIFT, &stalker);
    assert_eq!(sorted(picked(&w)), ["Dune", "Solenoid", "Stalker"]);
    // From then on a press picks, and what's picked stays when a search hides it.
    w.click(&alien);
    w.click(&stalker);
    assert_eq!(sorted(picked(&w)), ["Alien", "Dune", "Solenoid"]);
    w.key(Key::Text("/".into()));
    w.type_text("dune");
    assert!(w.has("picked-hidden"));
    w.key(Key::Escape);
    assert_eq!(w.app().picked.len(), 3);

    w.click("picked-edit");
    assert_eq!(w.app().page, Page::Picked);
    w.click("value-status");
    w.type_text("Finished");
    w.key(Key::Enter);
    let status = |w: &Window, title: &str| w.item(title).value(id::STATUS).clone();
    for title in ["Alien", "Dune", "Solenoid"] {
        assert_eq!(status(&w, title), Value::Text("Finished".into()));
    }
    assert_eq!(status(&w, "Stalker"), Value::None);
    assert!(w.app().notice.as_ref().is_some_and(|n| n.text == "Set Status to “Finished” on 3 items."));

    // A list gains a name on all of them, and one that only some have can go to the rest.
    let dune_id = w.item("Dune").id;
    w.rt.update(|s, _| s.library.set(dune_id, &id::GENRE.into(), &["Epic".into()]).unwrap());
    w.rt.update(|s, _| s.library_changed());
    w.settle();
    w.click("give-genre-0");
    let genres = |w: &Window, title: &str| w.item(title).value(id::GENRE).texts().to_vec();
    assert_eq!((genres(&w, "Alien"), genres(&w, "Stalker")), (vec!["Epic".to_owned()], vec![]));
    w.click("notice-undo");
    assert_eq!((genres(&w, "Alien"), genres(&w, "Dune")), (vec![], vec!["Epic".to_owned()]));
    w.click("value-genre");
    w.type_text("Space");
    w.key(Key::Enter);
    assert_eq!(genres(&w, "Dune"), ["Epic", "Space"]);
    w.key(Key::Escape);
    w.click("remove-genre-0");
    assert_eq!((genres(&w, "Dune"), genres(&w, "Alien")), (vec!["Epic".to_owned()], vec![]));

    // Leaving one out, then all of them, leads back.
    w.click(&format!("leave-{dune_id}"));
    assert_eq!(w.app().picked.len(), 2);
    w.key(Key::Escape);
    assert_eq!((&w.app().page, w.app().picked.len()), (&Page::View, 2));
    w.key(Key::Escape);
    assert!(!w.app().is_picking() && !w.has("pick-bar"));
    w.key_with(Mods::CMD, Key::Command('a'));
    assert_eq!(w.app().picked.len(), 4);
}

#[test]
fn everything_picked_has_a_menu_and_so_does_a_group() {
    let mut w = Window::open();
    let card = |w: &Window, title: &str| format!("card-{}", w.item(title).id);
    let (dune, alien) = (card(&w, "Dune"), card(&w, "Alien"));
    w.right_click(&dune);
    w.choose_from_menu("Pick");
    w.click(&alien);
    w.right_click(&alien);
    w.choose_from_menu("Mark as finished");
    assert_eq!(w.item("Dune").value(id::STATUS), &Value::Text("Finished".into()));
    w.click("notice-undo");
    assert!(w.item("Dune").value(id::STATUS).is_none() && w.item("Alien").value(id::STATUS).is_none());

    w.click("pick-done");
    let genre = |v: &str| vec![v.to_owned()];
    let (d, a) = (w.item("Dune").id, w.item("Alien").id);
    w.rt.update(|s, _| {
        s.library.set(d, &id::GENRE.into(), &genre("Sci-Fi")).unwrap();
        s.library.set(a, &id::GENRE.into(), &genre("Science Fiction")).unwrap();
        s.edit_view(|v| {
            v.group_by = Some(veta_core::query::GroupBy { property: id::GENRE.into(), direction: Direction::Asc });
        });
        s.library_changed();
    });
    w.settle();
    let header = |w: &Window, title: &str| {
        let n = w.app().shown.sections.iter().position(|s| s.title == title).unwrap();
        crate::view::row_key(w.app(), crate::app::Row::Header(n))
    };
    let sci_fi = header(&w, "Sci-Fi");
    w.right_click(&sci_fi);
    w.choose_from_menu("Pick these 1");
    assert_eq!(w.app().picked.len(), 1);
    w.click("pick-done");

    // Two names for one thing become one.
    w.right_click(&sci_fi);
    w.choose_from_menu("Rename everywhere…");
    assert_eq!(w.app().page, Page::Property(id::GENRE.into()));
    w.type_text("science fiction");
    assert!(w.has("value-joins"));
    w.key(Key::Enter);
    assert_eq!(w.item("Dune").value(id::GENRE).texts(), ["science fiction"]);
    assert_eq!(w.app().library.values(&id::GENRE.into()).len(), 1);
    w.click("notice-undo");
    assert_eq!(w.item("Dune").value(id::GENRE).texts(), ["Sci-Fi"]);
}

#[test]
fn a_property_changes_kind_after_saying_what_that_does() {
    let mut w = Window::open();
    let (dune, alien) = (w.item("Dune").id, w.item("Alien").id);
    w.rt.update(|s, _| {
        let mood = s.library.define("Mood", veta_core::value::Kind::Text, &[]).unwrap();
        s.library.set(dune, &mood, &["calm, vast".into()]).unwrap();
        s.library.set(alien, &mood, &["7".into()]).unwrap();
        s.library_changed();
        s.show_property(&mood);
    });
    w.settle();
    let mood = w.app().library.catalog().find("Mood").unwrap().id.clone();
    let kind = |w: &Window| w.app().library.catalog().get(&mood).unwrap().kind.label();
    w.click("kind-Number");
    assert!(w.has("kind-plan") && kind(&w) == "Text", "“calm, vast” is no number");
    w.click("keep-kind");
    w.click("kind-List");
    w.click("change-kind");
    assert_eq!(
        (kind(&w), w.item("Dune").value(mood.as_str()).texts()),
        ("List", &["calm".to_owned(), "vast".to_owned()][..])
    );
    // Nothing is in its way back, so it isn't asked about.
    w.click("kind-Text");
    assert_eq!((kind(&w), w.item("Dune").value(mood.as_str()).texts()), ("Text", &["calm, vast".to_owned()][..]));
    w.click("rename-value-0");
    w.type_text("8");
    w.key(Key::Enter);
    assert_eq!(w.item("Alien").value(mood.as_str()).texts(), ["8"]);
    w.click("remove-value-0");
    assert!(w.item("Alien").value(mood.as_str()).is_none());
    w.click("notice-undo");
    assert_eq!(w.item("Alien").value(mood.as_str()).texts(), ["8"]);
    w.click("rename-property");
    w.type_text("Feeling");
    w.key(Key::Enter);
    assert!(w.app().library.catalog().find("Feeling").is_some());
}

#[test]
fn an_album_is_one_card_with_its_songs_on_its_page() {
    let mut w = Window::over(&["Dune.epub"]);
    let folder = w.dir.join("billy woods - Hiding Places (2019)");
    std::fs::create_dir_all(&folder).unwrap();
    for song in ["01 - spongebob.mp3", "02 - steak knives.mp3", "03 - checkpoints.mp3"] {
        std::fs::write(folder.join(song), song).unwrap();
    }
    w.rt.update(|s, _| {
        let found = veta_core::scan::scan(&s.library.known().unwrap(), |_, _, _| true).unwrap();
        s.library.apply(found).unwrap();
        s.library_changed();
    });
    w.settle();
    // Nothing in them can be read, so the names say it all.
    assert_eq!(w.titles(), ["Dune", "Hiding Places"]);
    w.open_item("Hiding Places");
    assert!(w.has("item-tracks") && w.has("track2") && !w.has("item-files"));
    assert_eq!(w.item("Hiding Places").value(id::ARTIST).texts(), ["billy woods"]);
    assert!(w.app().library.item(w.item("Hiding Places").id).unwrap().opened.is_none());
    w.click("track1");
    assert!(w.item("Hiding Places").opened.is_some(), "a song opens its album");
    assert_eq!(playing(&w), ("steak knives".to_owned(), true));
    // It can be a book after all.
    w.choose("item-type", "Audiobook");
    assert_eq!(w.item("Hiding Places").value(id::AUTHOR).texts(), ["billy woods"]);
}

#[test]
fn people_have_pages_and_names_lead_to_them() {
    let mut w = Window::over(&[
        "Alien (Ridley Scott, 1979).mkv",
        "Blade Runner (Ridley Scott, 1982).mkv",
        "Heat (Michael Mann, 1995).mkv",
        "Thief (M. Mann, 1981).mkv",
    ]);
    let director = |w: &Window, title: &str| {
        let item = w.item(title);
        w.app().library.person(item.id, &item.value(id::DIRECTOR).texts()[0]).unwrap().clone()
    };
    // Nobody is among the things, and the byline and the value both lead to them.
    assert_eq!(w.titles().len(), 4);
    w.open_item("Alien");
    w.click("by-0");
    let scott = director(&w, "Alien").id;
    assert_eq!(w.app().page, Page::Item(scott));
    let blade = w.item("Blade Runner").id;
    assert!(w.has("works-Directed") && w.has(&format!("work-{blade}")) && !w.has("item-open"));
    w.click("value-rating");
    w.type_text("9");
    w.key(Key::Enter);
    assert_eq!(director(&w, "Alien").value(id::RATING), &Value::Number(9.0));

    // One of them turns out to be by a namesake.
    w.right_click(&format!("work-{blade}"));
    w.choose_from_menu("Not this Ridley Scott");
    assert!(!w.has(&format!("work-{blade}")) && director(&w, "Blade Runner").id != scott);
    w.click("notice-undo");
    assert_eq!(director(&w, "Blade Runner").id, scott);

    // Two names are one person's.
    let mann = director(&w, "Heat").id;
    w.rt.update(|s, _| s.show_item(mann));
    w.settle();
    w.click("item-merge");
    w.type_text("mann");
    let other = director(&w, "Thief").id;
    w.click(&format!("merge-{other}"));
    assert_eq!(director(&w, "Thief").id, mann);
    assert!(w.has("joined"));
    w.click("separate-0");
    assert_eq!(director(&w, "Thief").id, other);

    // They're listed where they're asked for.
    w.rt.update(|s, tx| {
        s.show_tab(Tab::Library, tx);
        s.edit_view(|v| v.types = vec![ItemType::Person]);
    });
    w.settle();
    let shown: Vec<&str> = w.app().shown.order.iter().map(|&i| w.app().library.all()[i].title()).collect();
    assert_eq!(shown, ["M. Mann", "Michael Mann", "Ridley Scott"]);
    w.click(&format!("card-{scott}"));
    assert_eq!(w.app().page, Page::Item(scott));
}

#[test]
fn people_are_listed_in_a_table_too() {
    let mut w = Window::over(&["Alien (Ridley Scott, 1979).mkv"]);
    w.rt.update(|s, _| {
        let view = veta_core::query::View::new("People", [ItemType::Person]);
        s.views[s.active] = veta_core::query::View { layout: veta_core::query::Layout::Table, ..view };
        s.refresh();
    });
    w.settle();
    let scott = w.app().library.people()[0].id;
    assert!(w.has(&format!("row-{scott}")));
}

#[test]
fn a_view_of_everyone_is_made_once() {
    let mut library = Library::in_memory().unwrap();
    let dir = std::env::temp_dir().join(format!("veta-people-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("Alien (Ridley Scott, 1979).mkv"), "a").unwrap();
    library.add_root(&dir).unwrap();
    let found = veta_core::scan::scan(&library.known().unwrap(), |_, _, _| true).unwrap();
    library.apply(found).unwrap();
    let mut prefs = Prefs::memory();
    prefs.people = false;
    let mut app = App::new(library, Vec::new(), prefs);
    let names = |app: &App| app.views.iter().map(|v| v.name.clone()).collect::<Vec<_>>();
    assert_eq!((names(&app).last().unwrap().as_str(), app.counts.last()), ("People", Some(&1)));
    // It stays away once it's deleted.
    let id = app.views.last().unwrap().id;
    app.library.delete_view(id).unwrap();
    app.views.pop();
    app.library_changed();
    assert!(!names(&app).contains(&"People".to_owned()));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_graph_joins_people_to_what_they_made() {
    let mut w = Window::over(&[
        "Alien (Ridley Scott, 1979).mkv",
        "Blade Runner (Ridley Scott, 1982).mkv",
        "Heat (Michael Mann, 1995).mkv",
    ]);
    w.key_with(Mods::CMD, Key::Command('3'));
    assert_eq!((&w.app().page, w.app().tab()), (&Page::Graph, Some(Tab::Graph)));
    let names = |w: &Window| w.app().graph.model.nodes.iter().map(|n| n.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(&w), ["Ridley Scott", "Blade Runner", "Alien"], "only who joins two things");
    let at = |w: &Window, name: &str| -> (f32, f32) {
        let g = &w.app().graph;
        let i = g.model.nodes.iter().position(|n| n.name == name).unwrap();
        let [x, y] = g.screen(g.cam(), g.world[i]);
        let canvas = w.rt.elements().into_iter().find(|e| e.key.as_deref() == Some("graph-canvas")).unwrap().rect;
        (canvas[0] + x, canvas[1] + y)
    };
    let press = |w: &mut Window, (x, y): (f32, f32)| {
        w.rt.pointer_move(x, y);
        w.rt.pointer_down(x, y);
        w.rt.pointer_up(x, y);
        w.settle();
    };

    // Pressing one opens it, and Back returns.
    let scott = at(&w, "Ridley Scott");
    press(&mut w, scott);
    let id = w.app().library.people().iter().find(|p| p.title() == "Ridley Scott").unwrap().id;
    assert_eq!((&w.app().page, w.app().tab()), (&Page::Item(id), Some(Tab::Graph)));
    w.click("back");
    assert_eq!(w.app().page, Page::Graph);

    // One that's dragged stays where it's dropped.
    let (x, y) = at(&w, "Alien");
    w.rt.pointer_down(x, y);
    for step in 1..=10 {
        w.rt.pointer_move(x + step as f32 * 6.0, y + step as f32 * 4.0);
        w.rt.frame(1.0 / 60.0);
    }
    w.rt.pointer_up(x + 60.0, y + 40.0);
    for _ in 0..300 {
        w.rt.frame(1.0 / 60.0);
    }
    assert!(w.app().graph.drag.is_none());
    let alien = w.app().graph.model.nodes.iter().position(|n| n.name == "Alien").unwrap();
    assert!(w.app().graph.pinned[alien]);
    let (nx, ny) = at(&w, "Alien");
    assert!((nx - x - 60.0).abs() < 2.0 && (ny - y - 40.0).abs() < 2.0, "{:?}", (nx - x, ny - y));

    w.click("graph-find");
    w.type_text("blade");
    let picked = w.app().graph.selected.map(|i| w.app().graph.model.nodes[i].name.clone());
    assert_eq!(picked.as_deref(), Some("Blade Runner"));
    w.key(Key::Escape);
    w.click("graph-scope-everyone");
    assert_eq!(names(&w).len(), 5);
    w.click("graph-part-director");
    assert!(names(&w).is_empty() && w.has("graph-empty") && w.has("graph-part-director"));
    w.click("graph-part-director");
    assert_eq!(names(&w).len(), 5);
}

/// The song that's in the player, and whether it plays.
fn playing(w: &Window) -> (String, bool) {
    let (item, file) = w.app().now_playing().expect("nothing is in the player");
    let title = file.track.as_ref().map_or(item.title(), |t| &t.title);
    (title.to_owned(), w.app().player.playing)
}

fn queued(w: &Window) -> Vec<String> {
    let queue = w.app().player.queue.as_ref().expect("nothing is queued");
    let title = |id| w.app().library.file(id).unwrap().1.track.as_ref().unwrap().title.clone();
    queue.entries().iter().map(|e| title(e.track)).collect()
}

/// Two albums and a book of two parts, with sound in them.
fn window_with_sound() -> Window {
    use crate::player::audio::tests::write_wav;
    let mut w = Window::over(&["Dune.epub"]);
    let songs = [
        ("Ana - Sand (2020)", ["01 - One.wav", "02 - Two.wav", "03 - Three.wav"].as_slice(), 8.0),
        ("Bo - Water (2021)", &["01 - Rain.wav", "02 - Sea.wav"], 8.0),
        ("Audiobooks/Stanislaw Lem - Solaris", &["01 - The Arrival.wav", "02 - The Dreams.wav"], 90.0),
    ];
    for (n, (folder, files, seconds)) in songs.into_iter().enumerate() {
        std::fs::create_dir_all(w.dir.join(folder)).unwrap();
        for (m, file) in files.iter().enumerate() {
            write_wav(&w.dir.join(folder).join(file), seconds, (n * 10 + m + 1) as i16);
        }
    }
    w.rt.update(|s, _| {
        let found = veta_core::scan::scan(&s.library.known().unwrap(), |_, _, _| true).unwrap();
        s.library.apply(found).unwrap();
        s.library_changed();
    });
    w.settle();
    w
}

#[test]
fn an_album_plays_and_more_is_queued_behind_it() {
    let mut w = window_with_sound();
    assert!(!w.has("player"), "there's no bar until something plays");
    w.key(Key::Text(" ".into()));
    w.open_item("Sand");
    w.click("item-open");
    assert_eq!(playing(&w), ("One".to_owned(), true));
    assert!(w.has("player") && w.has("player-shuffle") && !w.has("player-back"));
    w.key(Key::Text(" ".into()));
    assert_eq!(playing(&w), ("One".to_owned(), false));
    w.click("item-open");
    assert_eq!(playing(&w), ("One".to_owned(), true), "its page's button goes on with it");
    w.key_with(Mods::CMD, Key::Right);
    assert_eq!(playing(&w).0, "Two");

    // A whole album goes after what plays, and one song at the end.
    w.click("back");
    let water = w.item("Water").id;
    w.right_click(&format!("card-{water}"));
    w.choose_from_menu("Play next");
    assert_eq!(queued(&w), ["One", "Two", "Rain", "Sea", "Three"]);
    w.open_item("Water");
    w.right_click("track0");
    w.choose_from_menu("Play after");
    assert_eq!(queued(&w), ["One", "Two", "Rain", "Sea", "Three", "Rain"]);

    // The queue takes one off, and plays another.
    w.key(Key::Text("q".into()));
    assert!(w.has("queue") && w.has("queue3-grip") && !w.has("queue1-grip"));
    w.click("queue3-remove");
    assert_eq!(queued(&w), ["One", "Two", "Rain", "Three", "Rain"]);
    w.click("queue-pin");
    assert!(w.has("queue") && w.app().prefs.is_queue_pinned);
    w.key(Key::Escape);
    assert!(w.has("queue"), "Escape goes back, and a pinned one stays");

    // Another album takes its place, and that can be taken back.
    w.rt.update(|s, _| s.play(water, None));
    w.settle();
    assert_eq!(queued(&w), ["Rain", "Sea"]);
    w.click("notice-undo");
    assert_eq!((queued(&w).len(), playing(&w)), (5, ("Two".to_owned(), true)));

    // One that leaves the library leaves the queue, and the player goes away with the last.
    w.click("player-close");
    assert!(!w.has("player") && !w.has("queue") && w.app().player.queue.is_none());
}

#[test]
fn songs_follow_each_other_and_a_book_goes_on_where_it_was_left() {
    let mut w = window_with_sound();
    let until = |w: &mut Window, what: &str, is_so: fn(&App) -> bool| {
        for _ in 0..4000 {
            w.rt.frame(1.0 / 60.0);
            w.rt.update(|s, tx| _ = poll(s, 0.0, tx));
            if is_so(&w.rt.state) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        panic!("{what}: {:?} at {}", playing(w), w.app().player.position);
    };
    w.rt.update(|s, _| s.player.play_through(crate::player::audio::tests::quick()));
    let title = |s: &App| s.now_playing().and_then(|(_, f)| Some(f.track.as_ref()?.title.clone())).unwrap_or_default();
    let is = |s: &App, t: &str| title(s) == t;
    let (sand, solaris) = (w.item("Sand").id, w.item("Solaris").id);
    w.rt.update(|s, _| s.play(sand, None));
    until(&mut w, "the second song", |s| s.now_playing().is_some_and(|(_, f)| f.path.ends_with("02 - Two.wav")));
    assert!(w.app().player.playing);
    until(&mut w, "the end", |s| !s.player.playing);
    assert!(is(w.app(), "One") && w.app().player.position == 0.0, "it waits at the start again");

    // One queued at the last moment still comes next.
    let sea = w.app().library.item(w.item("Water").id).unwrap().played()[1].id;
    let water = w.item("Water").id;
    w.rt.update(|s, _| s.play(sand, None));
    until(&mut w, "the last seconds", |s| s.player.position > 3.5);
    w.rt.update(|s, _| s.queue_up(water, Some(sea), true));
    until(&mut w, "the queued song", |s| s.now_playing().is_some_and(|(_, f)| f.path.ends_with("02 - Sea.wav")));
    assert_eq!(queued(&w)[..3], ["One", "Sea", "Two"]);

    // Less than a minute of a book is only a look.
    w.rt.update(|s, _| s.play(solaris, None));
    w.rt.update(|s, _| s.seek(20.0));
    w.rt.update(|s, _| s.toggle_playing());
    assert!(w.item("Solaris").place.is_none() && w.item("Solaris").value(id::STATUS).is_none());
    w.rt.update(|s, _| s.seek(70.0));
    assert_eq!(w.item("Solaris").place.map(|p| p.at), Some(70.0));
    assert_eq!(w.item("Solaris").value(id::STATUS), &Value::Text("In progress".into()));
    assert_eq!(w.item("Solaris").value(id::PROGRESS), &Value::Number(38.0));
    w.settle();
    assert!(w.has("player-back") && !w.has("player-shuffle"));
    let continued = &w.app().home.continued;
    assert_eq!(continued.iter().map(|&n| w.app().library.items()[n].title()).collect::<Vec<_>>(), ["Solaris"]);

    // Something else plays meanwhile, and it goes on from there.
    w.rt.update(|s, _| s.play(sand, None));
    w.open_item("Solaris");
    assert!(w.has("item-again"));
    w.click("item-open");
    assert!(is(w.app(), "The Arrival") && w.app().player.position >= 70.0);
    until(&mut w, "the second part", |s| s.now_playing().is_some_and(|(_, f)| f.path.ends_with("02 - The Dreams.wav")));
    // Its bar covers all of it, so a step back leads into the part before.
    w.rt.update(|s, _| s.seek(100.0));
    assert_eq!((w.app().player.position, w.app().reach()), (10.0, (100.0, Some(180.0))));
    w.rt.update(|s, _| s.seek_by(-15.0));
    assert!(is(w.app(), "The Arrival") && w.app().player.playing && w.app().reach().0 >= 85.0);
    w.rt.update(|s, _| s.toggle_playing());
    w.rt.update(|s, _| s.seek_by(30.0));
    assert!(is(w.app(), "The Dreams") && !w.app().player.playing, "it's still paused");
    w.rt.update(|s, _| s.toggle_playing());
    w.rt.update(|s, _| s.seek(175.0));
    assert!(w.item("Solaris").place.is_some_and(|p| p.at == 85.0));
    until(&mut w, "the end of it", |s| !s.player.playing);
    assert_eq!(w.item("Solaris").value(id::STATUS), &Value::Text("Finished".into()));
    assert!(w.item("Solaris").place.is_none());
    w.settle();
    w.click("notice-undo");
    assert_eq!(w.item("Solaris").value(id::STATUS), &Value::Text("In progress".into()));
}

#[test]
fn the_queue_comes_back_paused() {
    let mut w = window_with_sound();
    let sand = w.item("Sand").id;
    w.rt.update(|s, _| {
        s.play(sand, None);
        s.play_next();
        s.seek(4.0);
    });
    let saved = w.app().paused().and_then(|p| serde_json::to_string(&p).ok()).unwrap();
    w.rt.update(|s, _| s.stop_playing());
    assert!(w.app().player.queue.is_none());
    w.rt.update(|s, _| s.put_back(serde_json::from_str(&saved).unwrap()));
    assert_eq!((playing(&w), w.app().player.position), (("Two".to_owned(), false), 4.0));
    w.settle();
    w.click("player-play");
    assert_eq!((playing(&w), w.app().player.position), (("Two".to_owned(), true), 4.0));
    // The folder goes, and all of it with it.
    let root = w.app().library.roots()[0].id;
    w.rt.update(|s, _| s.remove_folder(root));
    w.settle();
    assert!(!w.has("player") && w.app().player.queue.is_none());
}

/// An EPUB of three chapters. The second has a note in the third, and a footnote there.
fn write_epub(path: &std::path::Path, title: &str) {
    use std::io::Write;
    let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    let page = |body: String| {
        format!(r#"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>x</title></head><body>{body}</body></html>"#)
    };
    let paragraphs = |word: &str| -> String {
        (0..60).map(|n| format!("<p>{word} {n}. {}</p>", format!("{word} and words. ").repeat(12))).collect()
    };
    let items: String =
        (1..=3).map(|n| format!(r#"<item id="c{n}" href="c{n}.xhtml" media-type="application/xhtml+xml"/>"#)).collect();
    let spine: String = (1..=3).map(|n| format!(r#"<itemref idref="c{n}"/>"#)).collect();
    let nav: String = ["One", "Two", "Three"]
        .iter()
        .enumerate()
        .map(|(n, name)| format!(r#"<li><a href="c{}.xhtml">Chapter {name}</a></li>"#, n + 1))
        .collect();
    let files = [
        ("mimetype", "application/epub+zip".to_owned()),
        (
            "META-INF/container.xml",
            r#"<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles>
            <rootfile full-path="book.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#
                .to_owned(),
        ),
        (
            "book.opf",
            format!(
                r#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="uid">
                <metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="uid">x</dc:identifier>
                <dc:title>{title}</dc:title><dc:language>en</dc:language></metadata>
                <manifest><item id="nav" href="nav.xhtml" properties="nav" media-type="application/xhtml+xml"/>{items}
                </manifest><spine>{spine}</spine></package>"#
            ),
        ),
        (
            "nav.xhtml",
            format!(
                r#"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><body>
                <nav epub:type="toc"><ol>{nav}</ol></nav></body></html>"#
            ),
        ),
        ("c1.xhtml", page(format!("<h1>One</h1>{}", paragraphs("sand")))),
        ("c2.xhtml", page(format!(r#"<p><a href="c3.xhtml#note">SEE THE NOTE</a></p>{SPICE}{}"#, paragraphs("water")))),
        ("c3.xhtml", page(format!(r#"{}<p id="note">The note about melange.</p>{FOOTNOTE}"#, paragraphs("wind")))),
    ];
    for (name, text) in files {
        zip.start_file(name, options).unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
}

const SPICE: &str = r#"<p>The spice flows.<sup><a href="c3.xhtml#fn1" id="ref1">1</a></sup></p>"#;
const FOOTNOTE: &str = r##"<p id="fn1"><a href="c2.xhtml#ref1">1</a>. It's <i>very</i> dear.</p>"##;

fn window_with_a_book() -> Window {
    let mut w = Window::over(&["Alien (Ridley Scott, 1979).mkv"]);
    write_epub(&w.dir.join("Dune.epub"), "Dune");
    w.rt.update(|s, _| {
        let found = veta_core::scan::scan(&s.library.known().unwrap(), |_, _, _| true).unwrap();
        s.library.apply(found).unwrap();
        s.library_changed();
    });
    w.settle();
    w
}

#[test]
fn a_book_is_read_here_and_goes_on_where_it_was_left() {
    let mut w = window_with_a_book();
    let part = |w: &Window| w.app().reading.open.as_ref().expect("no book is open").progress();
    let chapter = |w: &Window| w.app().reading.open.as_ref().and_then(|r| r.heading);
    w.open_item("Dune");
    w.click("item-open");
    let dune = w.item("Dune").id;
    assert_eq!(w.app().page, Page::Reading(dune));
    assert!(w.has("reader-pages") && w.has("sheet1") && !w.has("library-tab"), "it has the window to itself");
    assert_eq!((part(&w) < 0.01, chapter(&w)), (true, Some(0)));
    assert!(w.item("Dune").opened.is_some());

    // A look isn't reading it yet, and a few pages are.
    w.key(Key::Right);
    let second = part(&w);
    assert!(second > 0.0 && w.item("Dune").place.is_none());
    w.key(Key::Left);
    assert!(part(&w) < second);
    for _ in 0..3 {
        w.key(Key::Text(" ".into()));
    }
    let left = part(&w);
    assert_eq!(w.item("Dune").value(id::STATUS), &Value::Text("In progress".into()));
    assert!(w.item("Dune").place.is_some_and(|p| (p.at - left).abs() < 1e-9));
    w.key(Key::Escape);
    assert_eq!(w.app().page, Page::Item(dune), "Escape goes back to where it was opened from");
    assert!(w.app().reading.open.is_none());
    w.click("item-open");
    assert!((part(&w) - left).abs() < 1e-9, "{} and {left}", part(&w));

    // Through the contents, with a way back.
    w.key(Key::Text("t".into()));
    w.click("heading1");
    assert_eq!((chapter(&w), w.has("contents"), w.has("reader-return")), (Some(1), false, true));
    // The link is the first thing in the chapter.
    let sheet = w.rt.elements().into_iter().find(|e| e.key.as_deref() == Some("sheet0")).unwrap().rect;
    let (x, y) = (sheet[0] + 60.0, sheet[1] + 58.0);
    w.rt.pointer_down(x, y);
    w.rt.pointer_up(x, y);
    w.settle();
    assert_eq!(chapter(&w), Some(2), "the note is in the third chapter");
    w.key_with(Mods { alt: true, ..Mods::default() }, Key::Left);
    assert_eq!(chapter(&w), Some(1));
    w.click("reader-return");
    assert!((part(&w) - left).abs() < 1e-9 && !w.has("reader-return"));

    // A look at the end isn't having read it, but turning to it is.
    w.key_with(Mods::CMD, Key::End);
    assert_eq!(part(&w), 1.0);
    assert_eq!(w.item("Dune").value(id::STATUS), &Value::Text("In progress".into()));
    w.key(Key::Left);
    w.key(Key::Right);
    assert_eq!(w.item("Dune").value(id::STATUS), &Value::Text("Finished".into()));
    assert!(w.item("Dune").place.is_none());
    w.key(Key::Escape);
    assert!(w.item("Dune").place.is_none(), "leaving it there isn't a place to come back to");
}

#[test]
fn a_book_is_searched_and_its_text_copied() {
    let mut w = window_with_a_book();
    let dune = w.item("Dune").id;
    w.rt.update(|s, _| s.read(dune));
    w.settle();
    w.key_with(Mods::CMD, Key::Command('f'));
    w.type_text("melange");
    w.wait();
    let hits = |w: &Window| w.app().reading.open.as_ref().unwrap().search.hits.len();
    assert_eq!(hits(&w), 1);
    w.key(Key::Enter);
    let reader = |w: &Window| w.app().reading.open.as_ref().unwrap().selected();
    assert_eq!(reader(&w).as_deref(), Some("melange"));
    assert!(w.has("selected-text"));
    w.key(Key::Escape);
    assert!(!w.has("book-find"));

    // Pressed twice, a word is selected, and dragging takes more.
    w.key_with(Mods::CMD, Key::Home);
    w.wait();
    let sheet = w.rt.elements().into_iter().find(|e| e.key.as_deref() == Some("sheet0")).unwrap().rect;
    let (mut x, y) = (sheet[0] + sheet[2] / 2.0, sheet[1] + 240.0);
    while reader(&w).is_none() && x < sheet[0] + sheet[2] {
        // The first can be between two words.
        x += 9.0;
        for _ in 0..2 {
            w.rt.pointer_down(x, y);
            w.rt.pointer_up(x, y);
        }
        w.settle();
    }
    assert!(reader(&w).is_some_and(|word| "sand and words".contains(word.as_str())), "{:?}", reader(&w));
    w.rt.pointer_move(x, y);
    w.settle();
    w.rt.pointer_down(x, y);
    w.settle();
    w.rt.pointer_move(x + 40.0, y + 60.0);
    w.settle();
    w.rt.pointer_up(x + 40.0, y + 60.0);
    w.settle();
    assert!(reader(&w).is_some_and(|text| text.len() > 60));
    w.key(Key::Escape);
    assert!(reader(&w).is_none() && w.app().page == Page::Reading(dune));
}

#[test]
fn pages_look_as_they_are_set_to() {
    let mut w = window_with_a_book();
    let dune = w.item("Dune").id;
    w.rt.update(|s, _| s.read(dune));
    w.settle();
    let left = |w: &Window| w.app().reading.open.as_ref().unwrap().pages_left().unwrap();
    let before = left(&w);
    w.key_with(Mods::CMD, Key::Command('='));
    w.key_with(Mods::CMD, Key::Command('='));
    assert!(left(&w) > before && w.app().prefs.look.size > 1.2);
    w.click("look");
    w.click("pages-shown-one");
    assert!(!w.has("sheet1"));
    w.click("paper-sepia");
    assert_eq!(w.app().prefs.look.paper, crate::reader::Paper::Sepia);
    w.click("look-reset");
    assert_eq!((left(&w), w.has("sheet1")), (before, true));
    // One page fits a narrow window.
    w.key(Key::Escape);
    w.rt.set_viewport((800.0, HEIGHT), 1.0);
    w.wait();
    assert!(w.has("sheet0") && !w.has("sheet1"));
}

/// Selects words of the book that's open.
fn select(w: &mut Window, words: &str) {
    w.rt.update(|s, _| s.with_book(|r| assert!(r.select_words(words), "{words} isn't in the book")));
    w.settle();
}

fn highlight_of<'a>(w: &'a Window, words: &str) -> &'a Item {
    let found = w.app().library.highlights().iter().find(|h| h.title() == words);
    found.unwrap_or_else(|| panic!("{words} isn't highlighted"))
}

/// Presses a highlight on its page.
fn press_highlight(w: &mut Window, id: veta_core::item::ItemId) {
    // Where its card would be is where it is.
    w.rt.update(|s, _| s.with_book(|r| r.set_card(Some(Card::Highlight(id)))));
    w.settle();
    let at = w.app().reading.open.as_ref().unwrap().card().expect("it isn't on this page").1;
    w.rt.update(|s, _| _ = s.close_card());
    w.settle();
    let area = w.rt.elements().into_iter().find(|e| e.key.as_deref() == Some("reader-pages")).unwrap().rect;
    let (x, y) = (area[0] + at.x, area[1] + at.foot - 6.0);
    w.rt.pointer_down(x, y);
    w.rt.pointer_up(x, y);
    w.settle();
}

#[test]
fn words_are_highlighted_and_written_about() {
    let mut w = window_with_a_book();
    w.rt.update(|s, _| s.prefs.highlights = false);
    let dune = w.item("Dune").id;
    w.rt.update(|s, _| s.read(dune));
    w.settle();
    // Cut words are taken whole.
    select(&mut w, "nd 3. sand and wor");
    assert!(w.has("selected-text"));
    w.click("highlight-in-green");
    assert!(!w.has("selected-text") && !w.has("highlight-card"), "it only highlights");
    let green = highlight_of(&w, "sand 3. sand and words");
    let color = |i: &Item| i.value(id::COLOR).texts()[0].clone();
    assert_eq!((color(green), green.value(id::CHAPTER_TITLE)), ("Green".into(), &Value::Text("Chapter One".into())));
    let green = green.id;

    // With a key it's the last color, and a note opens right there.
    select(&mut w, "sand 5.");
    w.key(Key::Text("n".into()));
    assert!(w.has("highlight-card"));
    w.type_text("Why sand?");
    w.key(Key::Escape);
    let noted = highlight_of(&w, "sand 5.");
    assert_eq!((color(noted), noted.value(id::NOTE)), ("Green".into(), &Value::Text("Why sand?".into())));
    let noted = noted.id;
    assert!(w.has(&format!("note-on-{noted}")) && !w.has(&format!("note-on-{green}")));
    w.key(Key::Escape);
    assert!(!w.has("highlight-card") && w.app().page == Page::Reading(dune));

    // Those were on a right-hand page, where what's selected stays so too.
    assert!(w.has("sheet1"));

    // The same words again only change color.
    select(&mut w, "sand 5.");
    w.click("highlight-in-pink");
    assert_eq!((w.app().library.highlights().len(), color(highlight_of(&w, "sand 5."))), (2, "Pink".into()));

    // A press shows its card, and another puts it away. What's typed on it is kept by turning the page.
    press_highlight(&mut w, green);
    assert!(w.has("highlight-card"));
    w.click("mark-blue");
    assert_eq!(color(highlight_of(&w, "sand 3. sand and words")), "Blue");
    w.click("mark-note");
    w.type_text("Dry.");
    w.rt.update(|s, _| s.turn_page(true));
    w.settle();
    assert!(!w.has("highlight-card"));
    assert_eq!(w.app().library.item(green).unwrap().value(id::NOTE), &Value::Text("Dry.".into()));
    w.key(Key::Left);
    press_highlight(&mut w, green);
    w.click("mark-remove");
    assert_eq!(w.app().library.highlights().len(), 1);
    w.click("notice-undo");
    assert_eq!(w.app().library.item(green).unwrap().value(id::NOTE), &Value::Text("Dry.".into()));

    // They're listed beside the pages, and in a view that's made with the first.
    w.key(Key::Text("h".into()));
    assert!(w.has("reader-marks") && w.has(&format!("listed-{green}")));
    w.key(Key::Escape);
    w.key(Key::Escape);
    let views: Vec<&str> = w.app().views.iter().map(|v| v.name.as_str()).collect();
    assert_eq!(views.iter().filter(|v| **v == "Highlights").count(), 1);
    let at = views.len() - 1;
    w.rt.update(|s, tx| s.show_view(at, tx));
    w.settle();
    assert!(w.has(&format!("card-{green}")));
    w.click(&format!("card-{green}"));
    assert!(w.app().page == Page::Item(green) && w.has("highlight-read"));
    w.click("color-purple");
    assert_eq!(color(w.app().library.item(green).unwrap()), "Purple");
    w.rt.update(|s, _| s.edit_view(|v| v.layout = veta_core::query::Layout::Table));
    w.key(Key::Escape);
    assert!(w.has(&format!("row-{green}")));
}

#[test]
fn looking_at_a_highlight_keeps_the_place_in_the_book() {
    let mut w = window_with_a_book();
    let dune = w.item("Dune").id;
    w.rt.update(|s, _| s.read(dune));
    w.settle();
    select(&mut w, "The note about melange.");
    w.key(Key::Text("h".into()));
    let late = highlight_of(&w, "The note about melange.").id;
    w.key_with(Mods::CMD, Key::Home);
    for _ in 0..4 {
        w.key(Key::Right);
    }
    let left = w.item("Dune").place.expect("four pages were read").at;
    w.key(Key::Escape);

    // From the book's page to the words, and away again.
    w.open_item("Dune");
    w.click(&format!("highlight-{late}"));
    let part = |w: &Window| w.app().reading.open.as_ref().expect("no book is open").progress();
    assert!(part(&w) > 0.6 && w.has("reader-return"), "{}", part(&w));
    w.key(Key::Left);
    w.key(Key::Escape);
    assert_eq!(w.item("Dune").place.map(|p| p.at), Some(left), "that was only a look");
    assert_ne!(w.item("Dune").value(id::STATUS), &Value::Text("Finished".into()));

    // The file changed, as when its cover is replaced. The words are still found.
    write_epub(&w.dir.join("Dune.epub"), "Dune, again");
    w.rt.update(|s, _| {
        let found = veta_core::scan::scan(&s.library.known().unwrap(), |_, _, _| true).unwrap();
        s.library.apply(found).unwrap();
        s.library_changed();
    });
    w.settle();
    w.rt.update(|s, _| s.open(late));
    w.settle();
    assert_eq!(w.app().page, Page::Reading(dune));
    assert!(w.app().reading.open.as_ref().unwrap().has_highlight(late));
    assert!(part(&w) > 0.6);
}

#[test]
fn a_footnote_is_shown_where_it_is_referred_to() {
    let mut w = window_with_a_book();
    let dune = w.item("Dune").id;
    w.rt.update(|s, _| s.read(dune));
    w.settle();
    w.key(Key::Text("t".into()));
    w.click("heading1");
    let chapter = |w: &Window| w.app().reading.open.as_ref().and_then(|r| r.heading);
    assert_eq!(chapter(&w), Some(1));
    // Its number is right after these words.
    select(&mut w, "flows.");
    let end = w.app().reading.open.as_ref().unwrap().selection.unwrap();
    let area = w.rt.elements().into_iter().find(|e| e.key.as_deref() == Some("reader-pages")).unwrap().rect;
    w.key(Key::Escape);
    let y = end.top + 9.0;
    let mut found = None;
    w.rt.update(|s, _| {
        s.with_book(|r| found = (0..60).map(|n| end.x + n as f32).find(|x| r.link_at([*x, y]).is_some()));
    });
    let (x, y) = (area[0] + found.expect("no link after the words") + 2.0, area[1] + y);
    w.rt.pointer_down(x, y);
    w.rt.pointer_up(x, y);
    w.settle();
    assert!(w.has("footnote") && chapter(&w) == Some(1), "nobody has to leave the page");
    let card = w.app().reading.open.as_ref().unwrap().card().map(|(card, _)| card.clone());
    let Some(Card::Note(note)) = card else { panic!("{card:?}") };
    let text: String = note.paragraphs.iter().flatten().map(|run| run.text.as_str()).collect();
    assert_eq!((note.label.as_str(), text.as_str()), ("1", "It's very dear."));
    w.key(Key::Escape);
    assert!(!w.has("footnote") && w.app().page == Page::Reading(dune));
    w.rt.pointer_down(x, y);
    w.rt.pointer_up(x, y);
    w.settle();
    w.click("footnote-go");
    assert!(!w.has("footnote") && chapter(&w) == Some(2) && w.has("reader-return"));
}
