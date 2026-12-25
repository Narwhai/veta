//! Settings: the folders the library is made from, the properties people made, how the app looks,
//! and what the last scan couldn't read.

use rune::ScrollSpec;
use veta_core::property::{Origin, Property};

use veta_core::online::Service;

use super::*;
use crate::palette::{Appearance, Theme};

pub fn page(s: &App, p: &Palette, kit: &Kit) -> El {
    let body = col()
        .key("settings-body")
        .w_full()
        .max_w(780.0)
        .px(28.0)
        .pt(10.0)
        .pb(40.0)
        .gap(26.0)
        .child(col().gap(14.0).child(back_button(s, p)).child(text("Settings").font(PAGE_TITLE).color(p.tx)))
        .child(folders(s, p))
        .child(films::settings(s, p, kit))
        .child(films::service_settings(s, Service::OpenLibrary, p))
        .child(films::service_settings(s, Service::MangaUpdates, p))
        .child(appearance(s, p))
        .child(properties(s, p))
        .children(problems(s, p));
    col().key("settings-page").w_full().h_full().scroll(ScrollSpec { stick_bottom: false }).child(body)
}

pub fn section(key: &'static str, title: &str, about: &str, p: &Palette) -> El {
    col()
        .key(key)
        .w_full()
        .gap(8.0)
        .child(text(title.to_owned()).font(HEADING).color(p.tx))
        .child(text(about.to_owned()).font(BODY).color(p.tx3).wrap())
}

fn line(key: String, p: &Palette) -> El {
    row().key(key).w_full().min_h(40.0).px(12.0).py(4.0).gap(10.0).radius(5.0).center_y().fill(p.ui.alpha(0.22))
}

fn folders(s: &App, p: &Palette) -> El {
    let rows = s.library.roots().iter().map(|root| {
        let id = root.id;
        let key = |what: &str| format!("folder-{what}-{}", root.path.display());
        let mut line = line(key("row"), p)
            .child(icon(&icons::FOLDER, 16.0).color(p.tx3))
            .child(text(root.path.display().to_string()).font(BODY).color(p.tx).grow(1.0).shrink().truncate());
        if !root.is_reachable() {
            line = line.child(text("Not found").font(SMALL).color(p.red)).child(
                button(key("find"), &icons::EDIT, "Find it…", false, p)
                    .on_press(move |s: &mut App, tx: &mut Tx| s.find_folder(id, tx)),
            );
        }
        line.child(
            icon_button(key("remove"), &icons::TRASH, "Take out of the library", p)
                .on_press(move |s: &mut App| s.remove_folder(id)),
        )
    });
    let actions = row()
        .gap(8.0)
        .child(
            button("add-folder", &icons::PLUS, "Add folder…", false, p)
                .on_press(|s: &mut App, tx: &mut Tx| s.choose_folder(tx)),
        )
        .child(button("rescan", &icons::RESCAN, "Look again", false, p).on_press(|s: &mut App| s.rescan()));
    let about = "Veta looks through these when it starts. It only reads your files. Taking a folder out keeps what you wrote about its items, in case it comes back.";
    section("settings-folders", "Folders", about, p).children(rows).child(actions)
}

fn appearance(s: &App, p: &Palette) -> El {
    let theme =
        segments("theme", &Theme::ALL.map(|t| (t.id(), t.name(), None)), s.prefs.theme.id(), p, |s: &mut App, id| {
            if let Some(theme) = Theme::ALL.into_iter().find(|t| t.id() == id) {
                s.set_theme(theme);
            }
        });
    let mode = segments(
        "appearance",
        &Appearance::ALL.map(|a| (a.id(), a.label(), None)),
        s.prefs.appearance.id(),
        p,
        |s: &mut App, id| {
            if let Some(appearance) = Appearance::ALL.into_iter().find(|a| a.id() == id) {
                s.set_appearance(appearance);
            }
        },
    );
    let row_of = |label: &str, control: El| {
        row().gap(12.0).center_y().child(text(label.to_owned()).font(BODY).color(p.tx2).w(70.0)).child(control)
    };
    section("settings-appearance", "Appearance", "System follows your desktop's light or dark setting.", p)
        .child(row_of("Theme", theme))
        .child(row_of("Mode", mode))
}

/// The properties there are, each leading to its own page.
fn properties(s: &App, p: &Palette) -> El {
    let (own, vetas): (Vec<&Property>, Vec<&Property>) =
        s.library.catalog().iter().partition(|property| property.origin == Origin::Custom);
    let rows = own.into_iter().map(|property| {
        let id = property.id.clone();
        line(format!("custom-{}", id.as_str()), p)
            .hover(p.ui.alpha(0.3))
            .cursor(Cursor::Pointer)
            .role("link")
            .focusable(true)
            .label(property.name.clone())
            .on_press(move |s: &mut App| s.show_property(&id))
            .child(text(property.name.clone()).font(BODY).color(p.tx).grow(1.0).shrink().truncate())
            .child(text(property.kind.label()).font(SMALL).color(p.tx3))
            .child(icon(&icons::FORWARD, 13.0).color(p.tx3))
    });
    let is_used = |p: &&Property| p.has_names() && s.library.items().iter().any(|i| !i.value(p.id.as_str()).is_none());
    let chips = vetas.into_iter().filter(is_used).map(|property| {
        let id = property.id.clone();
        text(property.name.clone())
            .key(format!("manage-{}", id.as_str()))
            .font(BODY)
            .color(p.tx)
            .px(10.0)
            .py(5.0)
            .radius(5.0)
            .fill(p.ui.alpha(0.3))
            .hover(p.ui.alpha(0.5))
            .cursor(Cursor::Pointer)
            .role("link")
            .focusable(true)
            .on_press(move |s: &mut App| s.show_property(&id))
    });
    let about = "Press one to rename its values everywhere, or to change what kind it is if you made it. “Add property” on an item's page makes a new one.";
    section("settings-properties", "Properties", about, p)
        .children(rows)
        .child(row().w_full().gap(6.0).flex_wrap().children(chips))
}

fn problems(s: &App, p: &Palette) -> Option<El> {
    if s.problems.is_empty() {
        return None;
    }
    let rows = s.problems.iter().map(|problem| text(problem.clone()).font(SMALL).color(p.tx2).wrap().selectable(true));
    let about = "The last scan had trouble with these. They're still in the library, by their names.";
    Some(section("settings-problems", "Couldn't be read", about, p).children(rows))
}
