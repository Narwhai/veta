//! Veta: a desktop library for movies, ebooks and documents, built with Rune.
//!
//! The library is in the system's data folder, or in `VETA_DATA`. `-- --snap out.png --scene item`
//! renders headless, from `VETA_DATA` or an empty library, and never touches the real one.

mod app;
mod art;
mod files;
mod icons;
mod palette;
mod prefs;
mod view;

#[cfg(test)]
mod tests;

use std::path::PathBuf;

use app::{App, Cell, Panel};
use prefs::Prefs;
use rune::AppSpec;
use veta_core::Library;
use veta_core::query::{GroupBy, Layout};

fn main() {
    rune::App::new(AppSpec::<App> {
        scenes: &[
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
                if let Some(id) = s.shown.order.first().map(|&i| s.library.items()[i].id) {
                    s.show_item(id);
                }
            }),
            ("editing", |s| {
                if let Some(id) = s.shown.order.first().map(|&i| s.library.items()[i].id) {
                    s.show_item(id);
                    s.edit_cell(id, Cell::Value("status".into()));
                }
            }),
            ("adding", |s| {
                if let Some(id) = s.shown.order.first().map(|&i| s.library.items()[i].id) {
                    s.show_item(id);
                    s.edit_cell(id, Cell::Add);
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
    App::new(library, warnings, if headless { Prefs::memory() } else { Prefs::open() })
}
