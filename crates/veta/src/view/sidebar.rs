//! The Library tab's sidebar: every view with how much it lists.

use veta_core::query::{View, ViewId};

use super::toolbar::{dragged, grip, shifted};
use super::*;
use crate::app::{Menu, Reorderable};

const WIDTH: f32 = 212.0;
pub const VIEW_ROW: f32 = 32.0;
pub const VIEW_GAP: f32 = 2.0;

pub fn sidebar(s: &App, p: &Palette, kit: &Kit) -> El {
    let add = icon_button("add-view", &icons::PLUS, "New view", p).on_press(|s: &mut App, tx: &mut Tx| {
        let name = s.free_name("New view");
        s.add_view(View::new(name, []), tx);
    });
    let head =
        row().w_full().h(48.0).pl(8.0).center_y().child(text("Views").font(GROUP).color(p.tx3).grow(1.0)).child(add);
    let views = col().key("views").w_full().gap(VIEW_GAP).children((0..s.views.len()).map(|n| view_row(s, n, p, kit)));
    col()
        .key("sidebar")
        .w(WIDTH)
        .h_full()
        .px(10.0)
        .pb(10.0)
        // The page's colour, so the tab joins it.
        .fill(p.bg)
        .child(el().pin(None, Some(0.0), Some(0.0), Some(0.0)).w(1.0).fill(p.ui.alpha(0.6)))
        .child(head)
        .child(col().w_full().grow(1.0).min_h(0.0).scroll(rune::ScrollSpec { stick_bottom: false }).child(views))
}

fn view_icon(view: &View) -> &'static Icon {
    match view.types[..] {
        [] => &icons::EVERYTHING,
        [only] => type_icon(only),
        _ => &icons::MIXED,
    }
}

fn view_row(s: &App, n: usize, p: &Palette, kit: &Kit) -> El {
    let view = &s.views[n];
    let id = view.id;
    let on = n == s.active && s.page != Page::Matches;
    let renaming = s.renaming.as_ref().filter(|(renamed, _)| *renamed == id);
    let mut item = row()
        .key(format!("view-{id}"))
        .w_full()
        .h(VIEW_ROW)
        .px(8.0)
        .gap(9.0)
        .center_y()
        .radius(5.0)
        .offset(0.0, shifted(s, Reorderable::Views, n))
        .fill(if on { p.ui.alpha(0.55) } else { p.bg.alpha(0.0) })
        .child(icon(view_icon(view), 16.0).color(if on { p.accent } else { p.tx3 }));
    if dragged(s, Reorderable::Views, n) {
        item = item.fill(p.ui).raise();
    }
    if let Some((_, edit)) = renaming {
        let field =
            name_field(edit, "View name", kit, |s| s.renaming_input(), App::finish_renaming, |s| s.renaming = None);
        return item.px(4.0).child(field.key("view-name"));
    }
    grip(item, Reorderable::Views, n)
        .hover(p.ui.alpha(0.35))
        .cursor(Cursor::Pointer)
        .role("tab")
        .checked(on)
        .label(format!("{}, {}", view.name, s.counts[n]))
        .on_press(move |s: &mut App, tx: &mut Tx| show(s, id, tx))
        .on_double_press(move |s: &mut App| s.start_renaming(id))
        .on_secondary_press(move |s: &mut App, at, _| s.menu = Some((Menu::View(id), at)))
        .child(text(view.name.clone()).font(if on { TITLE } else { BODY }).color(p.tx).grow(1.0).shrink().truncate())
        .child(text(s.counts[n].to_string()).key(format!("count-{id}")).font(NUM).color(p.tx3))
}

fn show(s: &mut App, id: ViewId, tx: &mut Tx) {
    if let Some(n) = s.views.iter().position(|v| v.id == id) {
        s.show_view(n, tx);
    }
}
