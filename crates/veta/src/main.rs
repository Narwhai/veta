//! Veta: a desktop library for movies, ebooks and documents, built with Rune.
//!
//! The library is in the system's data folder, or in `VETA_DATA`. `-- --snap out.png --scene item`
//! renders headless, from `VETA_DATA` or an empty library, and never touches the real one.

mod app;
mod art;
mod files;
mod graph;
mod icons;
mod palette;
mod player;
mod prefs;
mod reader;
mod view;

#[cfg(test)]
mod tests;

use std::path::PathBuf;

use app::{App, Cell, Panel, Target};
use prefs::Prefs;
use rune::AppSpec;
use veta_core::Library;
use veta_core::item::Item;
use veta_core::online::Titles;
use veta_core::property::ItemType;
use veta_core::query::{Condition, GroupBy, Layout, Node, Operator};

fn main() {
    rune::App::new(AppSpec::<App> {
        scenes: &[
            ("home", |s| s.page = app::Page::Home),
            ("shelf", |s| {
                s.page = app::Page::Home;
                let entries = s.home.tops.first().and_then(|top| top.entries.first());
                if let Some(shelf) = entries.map(|(shelf, _)| shelf.clone()) {
                    s.show_shelf(shelf);
                }
            }),
            ("table", |s| s.edit_view(|v| v.layout = Layout::Table)),
            ("books", |s| scene_view(s, 1)),
            ("movies", |s| scene_view(s, 2)),
            ("grouped", |s| {
                s.edit_view(|v| v.group_by = Some(GroupBy { property: "type".into(), direction: Default::default() }))
            }),
            ("movie-table", |s| {
                scene_view(s, 2);
                s.edit_view(|v| v.layout = Layout::Table);
            }),
            ("item", |s| {
                scene_view(s, 1);
                if let Some(id) = s.shown.order.first().map(|&i| s.library.all()[i].id) {
                    s.show_item(id);
                }
            }),
            ("editing", |s| {
                if let Some(id) = s.shown.order.first().map(|&i| s.library.all()[i].id) {
                    s.show_item(id);
                    s.edit_cell(Target::Item(id), Cell::Value("status".into()));
                }
            }),
            ("adding", |s| {
                if let Some(id) = s.shown.order.first().map(|&i| s.library.all()[i].id) {
                    s.show_item(id);
                    s.edit_cell(Target::Item(id), Cell::Add);
                }
            }),
            ("filter", |s| {
                view::start_filter(s);
                s.panel = Some(Panel::Filter);
            }),
            ("columns", |s| {
                s.edit_view(|v| v.layout = Layout::Table);
                s.panel = Some(Panel::Columns);
            }),
            ("settings", |s| s.show_settings()),
            // These need a library that's been matched.
            ("film", |s| {
                app::films::connect_for_show(s);
                let mut films = s.library.items().iter().filter(|i| i.film().is_some_and(|f| f.poster.is_some()));
                if let Some(id) = films.next_back().map(|i| i.id) {
                    s.show_item(id);
                }
            }),
            ("posters", |s| {
                app::films::connect_for_show(s);
                scene_view(s, 2);
                let matched =
                    Node::Condition(Condition { property: "match".into(), op: Operator::Is, value: "Matched".into() });
                s.edit_view(|v| v.filter.children.push(matched));
            }),
            ("show", |s| scene_series(s, ItemType::Show)),
            ("comic", |s| scene_series(s, ItemType::Comic)),
            ("book", |s| {
                app::films::connect_for_show(s);
                let has_original = |i: &&Item| i.item_type == ItemType::Book && !i.value("original_title").is_none();
                if let Some(id) = s.library.items().iter().find(has_original).map(|i| i.id) {
                    s.show_item(id);
                }
            }),
            // This one needs albums and films.
            ("person", |s| {
                app::films::connect_for_show(s);
                let most = s.library.people().iter().max_by_key(|p| {
                    p.person.as_ref().map_or(0, |p| {
                        let part = |part: &str| p.works.iter().filter(|(w, _)| *w == part).count();
                        part("director") * 3 + part("cast")
                    })
                });
                if let Some(id) = most.map(|p| p.id) {
                    s.show_item(id);
                }
            }),
            ("graph", |s| {
                app::films::connect_for_show(s);
                s.page = app::Page::Graph;
                s.library_changed();
            }),
            // Up close, on whoever's joined to most.
            ("graph-close", |s| {
                app::films::connect_for_show(s);
                s.page = app::Page::Graph;
                s.library_changed();
                let directors = s.library.people().iter().filter_map(|p| p.person.as_ref().map(|d| (p, d)));
                let of = |works: &[(&str, _)]| works.iter().filter(|(part, _)| *part == "director").count();
                let most = directors.filter(|(_, d)| d.works.iter().any(|(p, _)| *p == "composer"));
                if let Some((person, _)) = most.max_by_key(|(_, d)| of(&d.works)) {
                    let at = s.graph.model.nodes.iter().position(|n| n.id == person.id);
                    s.graph.set_viewport([1400.0, 800.0]);
                    at.into_iter().for_each(|at| s.graph.centre_on(at, 1.25));
                }
            }),
            ("people", |s| {
                if let Some(at) = s.views.iter().position(|v| v.types == [ItemType::Person]) {
                    s.page = app::Page::View;
                    scene_view(s, at);
                }
            }),
            ("albums", |s| {
                if let Some(at) = s.views.iter().position(|v| v.types == [ItemType::Album]) {
                    scene_view(s, at);
                }
            }),
            ("games", |s| {
                if let Some(at) = s.views.iter().position(|v| v.types == [ItemType::Game]) {
                    scene_view(s, at);
                    s.edit_view(|v| {
                        let property = "platform".into();
                        v.group_by = Some(GroupBy { property, direction: veta_core::query::Direction::Asc });
                    });
                }
            }),
            ("game", |s| {
                let is_vita = |i: &&Item| i.item_type == ItemType::Game && i.value("serial").texts() == ["PCSB00455"];
                if let Some(id) = s.library.items().iter().find(is_vita).map(|i| i.id) {
                    s.show_item(id);
                }
            }),
            ("album", |s| {
                let is_long = |i: &&Item| i.item_type == ItemType::Album && i.files.len() > 10;
                if let Some(id) = s.library.items().iter().find(is_long).map(|i| i.id) {
                    s.show_item(id);
                }
            }),
            // An album that plays, with the queue over it.
            ("playing", |s| {
                let is_long = |i: &&Item| i.item_type == ItemType::Album && i.files.len() > 10;
                let mut albums = s.library.items().iter().filter(is_long).map(|i| (i.id, i.played()[3].id));
                let (Some((id, song)), Some((other, _))) = (albums.next(), albums.next()) else { return };
                s.show_item(id);
                s.play(id, Some(song));
                s.queue_up(other, None, true);
                s.seek(71.0);
                s.toggle_queue();
            }),
            ("queue-pinned", |s| {
                let mut albums = s.library.items().iter().filter(|i| i.item_type == ItemType::Album);
                let Some(id) = albums.nth(12).map(|i| i.id) else { return };
                s.play(id, None);
                s.prefs.is_queue_pinned = true;
                s.toggle_queue();
                if let Some(at) = s.views.iter().position(|v| v.types == [ItemType::Album]) {
                    scene_view(s, at);
                }
            }),
            ("audiobook", |s| {
                let mut books = s.library.items().iter().filter(|i| i.item_type == ItemType::Audiobook);
                let Some(id) = books.next().map(|i| i.id) else { return };
                s.show_item(id);
                s.play(id, None);
                s.seek(2538.0);
            }),
            ("reading", |s| scene_reading(s, 0.31)),
            ("reading-start", |s| scene_reading(s, 0.0)),
            ("reading-contents", |s| {
                scene_reading(s, 0.31);
                s.reading.side = Some(app::reading::Side::Contents);
            }),
            ("reading-look", |s| {
                scene_reading(s, 0.31);
                s.panel = Some(Panel::Look);
            }),
            ("reading-search", |s| {
                scene_reading(s, 0.31);
                s.with_book(|r| {
                    r.search.input = rune::TextEdit::new("window");
                    r.start_search();
                    while r.search_on() {}
                    r.step_hit(true);
                });
                s.reading.side = Some(app::reading::Side::Search);
            }),
            // What's in `VETA_MARKS`, as "Color:words:note|…".
            ("reading-marks", |s| scene_marks(s, None)),
            ("reading-highlights", |s| scene_marks(s, Some(app::reading::Side::Highlights))),
            ("reading-card", |s| {
                scene_marks(s, None);
                let noted = s.library.highlights().iter().rfind(|h| !h.value("note").is_none()).map(|h| h.id);
                s.with_book(|r| r.set_card(noted.map(reader::Card::Highlight)));
            }),
            ("reading-selected", |s| {
                scene_reading(s, 0.0);
                let words = std::env::var("VETA_WORDS").unwrap_or_default();
                s.with_book(|r| _ = r.select_words(&words));
            }),
            ("highlights", |s| {
                scene_marks(s, None);
                s.prefs.highlights = false;
                s.library_changed();
                s.page = app::Page::View;
                scene_view(s, s.views.len() - 1);
            }),
            ("highlight-table", |s| {
                scene_marks(s, None);
                s.prefs.highlights = false;
                s.library_changed();
                s.page = app::Page::View;
                scene_view(s, s.views.len() - 1);
                s.edit_view(|v| v.layout = Layout::Table);
            }),
            ("highlight", |s| {
                scene_marks(s, None);
                let noted = s.library.highlights().iter().rfind(|h| !h.value("note").is_none()).map(|h| h.id);
                s.page = app::Page::View;
                noted.into_iter().for_each(|id| s.show_item(id));
            }),
            ("book-highlights", |s| {
                scene_marks(s, None);
                let book = s.reading.open.as_ref().map(|r| r.item);
                s.page = app::Page::View;
                book.into_iter().for_each(|id| s.show_item(id));
            }),
            ("reading-sepia", |s| {
                scene_reading(s, 0.31);
                s.prefs.look.paper = reader::Paper::Sepia;
                s.prefs.look.facing = reader::Facing::One;
            }),
            ("audiobook-left", |s| {
                let mut books = s.library.items().iter().filter(|i| i.item_type == ItemType::Audiobook);
                let Some(id) = books.next().map(|i| i.id) else { return };
                s.show_item(id);
                s.play(id, None);
                s.seek(2538.0);
                s.stop_playing();
            }),
            // This needs two copies of something.
            ("merge", |s| {
                app::films::connect_for_show(s);
                let has_copy = |i: &&Item| {
                    i.film().is_some() && s.library.look_alikes(i).iter().any(|other| other.film().is_none())
                };
                let found = s.library.items().iter().rfind(has_copy).map(|i| i.id);
                if let Some(id) = found {
                    s.show_item(id);
                    s.merger = Some(app::Merger { item: id, input: Default::default() });
                }
            }),
            // A few books picked, in the view and on their page.
            ("picking", |s| {
                scene_view(s, 1);
                let some: Vec<_> = s.shown.order.iter().step_by(2).take(5).map(|&i| s.library.all()[i].id).collect();
                some.into_iter().for_each(|id| s.toggle_pick(id));
            }),
            ("picking-rows", |s| {
                s.edit_view(|v| v.layout = Layout::Table);
                let some: Vec<_> = s.shown.order.iter().skip(2).take(4).map(|&i| s.library.all()[i].id).collect();
                some.into_iter().for_each(|id| s.toggle_pick(id));
            }),
            ("picked", |s| {
                scene_view(s, 1);
                let some: Vec<_> = s.shown.order.iter().take(14).map(|&i| s.library.all()[i].id).collect();
                some.into_iter().for_each(|id| s.toggle_pick(id));
                s.show_picked();
            }),
            ("property", |s| s.show_property(&"genre".into())),
            // One of someone's own, about to become a list.
            ("kind", |s| {
                let Ok(mood) = s.library.define("Mood", veta_core::value::Kind::Text, &[]) else { return };
                let ids: Vec<_> = s.library.items().iter().take(6).map(|i| i.id).collect();
                for (id, value) in ids.iter().zip(["calm, vast", "sad", "calm", "tense", "sad, slow", "warm"]) {
                    let _ = s.library.set(*id, &mood, &[value.to_owned()]);
                }
                s.library_changed();
                s.show_property(&mood);
                s.choose_kind(&mood, veta_core::value::Kind::List);
            }),
            // PDFs, as books and as documents.
            ("pdfs", |s| {
                scene_view(s, 1);
                s.edit_view(|v| {
                    v.types = vec![ItemType::Book, ItemType::Document];
                    v.filter.children = vec![Node::Condition(Condition {
                        property: "format".into(),
                        op: Operator::Has,
                        value: "PDF".into(),
                    })];
                });
            }),
            ("originals", |s| {
                scene_view(s, 2);
                s.set_titles(Titles::Original);
            }),
            ("matches", |s| {
                app::films::connect_for_show(s);
                s.show_matches();
            }),
            ("light", |s| s.prefs.appearance = palette::Appearance::Light),
        ],
        min_size: Some(view::MIN_SIZE),
        setup: Some(|s, waker| s.setup(waker, rune::is_headless())),
        poll: Some(app::poll),
        on_key: Some(app::on_key),
        ..AppSpec::new("Veta", (1180.0, 780.0), init, view::view)
    })
    .on_close(app::on_close)
    .run();
}

fn scene_view(s: &mut App, n: usize) {
    s.active = n.min(s.views.len() - 1);
    s.refresh();
}

/// Opens the first show or comic with parts.
fn scene_series(s: &mut App, item_type: ItemType) {
    app::films::connect_for_show(s);
    let mut series = s.library.items().iter().filter(|i| i.item_type == item_type && i.is_series());
    if let Some(id) = series.next().map(|i| i.id) {
        s.show_item(id);
    }
}

/// Opens `VETA_BOOK`, or else the first book there is, so far in.
fn scene_reading(s: &mut App, at: f64) {
    let title = std::env::var("VETA_BOOK").unwrap_or_default().to_lowercase();
    let is_it = |i: &&Item| i.title().to_lowercase().contains(&title) && s.readable(i).is_some();
    let found = s.library.items().iter().find(is_it).map(|i| (i.id, s.readable(i)));
    let Some((id, Some(file))) = found else { return };
    if at > 0.0 {
        let _ = s.library.set_place(veta_core::item::Place { file, at });
    }
    s.read(id);
}

/// Highlights what `VETA_MARKS` says in the book, and stays at the last.
fn scene_marks(s: &mut App, side: Option<app::reading::Side>) {
    scene_reading(s, 0.0);
    for mark in std::env::var("VETA_MARKS").unwrap_or_default().split('|') {
        let mut parts = mark.splitn(3, ':');
        let (Some(color), Some(words)) = (parts.next(), parts.next()) else { continue };
        let mut found = false;
        s.with_book(|r| found = r.select_words(words));
        let Some(id) = s.highlight_selected(Some(color)).filter(|_| found) else {
            eprintln!("Not in the book: {words}");
            continue;
        };
        if let Some(note) = parts.next() {
            s.write(Target::Item(id), &"note".into(), veta_core::Change::Set(&[note.to_owned()]));
        }
    }
    let last = s.library.highlights().iter().max_by_key(|h| h.id).map(|h| h.id);
    last.into_iter().for_each(|id| s.with_book(|r| r.go_to_highlight(id)));
    s.reading.side = side;
}

fn init() -> App {
    let headless = rune::is_headless();
    let chosen = std::env::var_os("VETA_DATA").map(PathBuf::from);
    let folder = chosen.or_else(|| dirs::data_dir().filter(|_| !headless).map(|d| d.join("veta")));
    let opened = match folder {
        Some(folder) => {
            Library::open(&folder).map_err(|e| format!("Couldn't open the library in {}: {e}", folder.display()))
        }
        None => Library::in_memory().map(|l| (l, Vec::new())).map_err(|e| e.to_string()),
    };
    let (library, warnings) = opened.unwrap_or_else(|e| {
        // Going on with an empty library would look like everything was lost.
        eprintln!("{e}");
        std::process::exit(1);
    });
    let prefs = if headless { Prefs::memory() } else { Prefs::open() };
    App::new(library, warnings, prefs)
}
