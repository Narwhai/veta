//! What's in a show or a comic, on its page: episodes as rows by season, volumes as covers. Each
//! has a mark for having been finished.

use veta_core::has_status;
use veta_core::item::ItemId;

use super::*;
use crate::app::home::FINISHED;
use crate::app::series::Group;

const STILL_W: f32 = 112.0;
const VOLUME_W: f32 = 112.0;

pub fn parts(s: &App, series: &Item, p: &Palette) -> El {
    let groups = s.groups(series);
    let is_only = groups.len() == 1;
    let body = groups.into_iter().map(|group| {
        let is_open = is_only || s.is_group_open(series, &group);
        let parts = is_open.then(|| match series.item_type {
            ItemType::Show => {
                col().w_full().gap(2.0).children(group.parts.iter().map(|part| episode(s, part, p)).collect::<Vec<_>>())
            }
            _ => {
                let covers = group.parts.iter().map(|part| volume(s, part, p));
                row().w_full().gap(16.0).flex_wrap().items_start().children(covers.collect::<Vec<_>>())
            }
        });
        col().w_full().gap(8.0).child(header(series.id, &group, is_open, is_only, p)).children(parts)
    });
    col().key("series-parts").w_full().pt(8.0).gap(16.0).children(body.collect::<Vec<_>>())
}

/// A season's name, how far along it is, and marking all of it.
fn header(series: ItemId, group: &Group, is_open: bool, is_only: bool, p: &Palette) -> El {
    let number = group.number;
    let finished = group.parts.iter().filter(|i| has_status(i, FINISHED)).count();
    let total = group.parts.len();
    let count = if finished > 0 { format!("{finished} of {total} finished") } else { total.to_string() };
    let turn = if is_open { std::f32::consts::FRAC_PI_2 } else { 0.0 };
    let arrow = (!is_only)
        .then(|| icon(&rune_kit::glyphs::TRIANGLE_RIGHT, 12.0).color(p.tx3).icon_rotation(turn).motion(SNAPPY));
    let mut title = row()
        .key(format!("group-{number}"))
        .gap(8.0)
        .h(26.0)
        .center_y()
        .children(arrow)
        .child(text(group.title.clone()).font(HEADING).color(p.tx))
        .child(text(count).font(NUM).color(p.tx3));
    if !is_only {
        title = title
            .cursor(Cursor::Pointer)
            .role("button")
            .expanded(is_open)
            .label(group.title.clone())
            .on_press(move |s: &mut App| s.toggle_season(series, number));
    }
    let is_done = finished == total;
    let ids: Vec<ItemId> = group.parts.iter().map(|i| i.id).collect();
    let all = if is_done { "Not finished" } else { "Mark all as finished" };
    let mark = text(all)
        .key(format!("group-{number}-mark"))
        .font(SMALL)
        .color(p.tx2)
        .px(8.0)
        .py(4.0)
        .radius(4.0)
        .hover(p.ui.alpha(0.5))
        .cursor(Cursor::Pointer)
        .role("button")
        .on_press(move |s: &mut App| s.mark_finished(&ids, !is_done));
    row().w_full().center_y().child(title).child(el().grow(1.0)).child(mark)
}

/// A circle that's checked when something's finished.
fn mark(part: &Item, on_cover: bool, p: &Palette) -> El {
    let (id, is_done) = (part.id, has_status(part, FINISHED));
    let circle = el().size(20.0, 20.0).radius(10.0).center();
    let circle = match is_done {
        true => circle.fill(p.accent).child(icon(&rune_kit::glyphs::CHECK_SMALL, 13.0).color(p.on_accent)),
        // Covers are any colour, so this stands out from all of them.
        false if on_cover => circle
            .border(1.5, Color::WHITE.alpha(0.9))
            .fill(Color::BLACK.alpha(0.55))
            .child(icon(&rune_kit::glyphs::CHECK_SMALL, 13.0).color(Color::WHITE.alpha(0.85))),
        false => circle.border(1.5, p.ui2.alpha(0.7)),
    };
    el().key(format!("mark-{id}"))
        .size(28.0, 28.0)
        .center()
        .cursor(Cursor::Pointer)
        .role("checkbox")
        .checked(is_done)
        .label(format!("Finished {}", part.title()))
        .help(if is_done { "Finished" } else { "Mark as finished" })
        .on_press(move |s: &mut App| s.mark_finished(&[id], !is_done))
        .child(circle)
}

fn open_button(part: &Item, p: &Palette) -> El {
    let id = part.id;
    icon_button(format!("open-{id}"), &icons::OPEN, "Open in its app", p).on_press(move |s: &mut App| s.open(id))
}

fn episode(s: &App, part: &Item, p: &Palette) -> El {
    let id = part.id;
    let is_next = s.next_part == Some(id);
    let number = shown(Kind::Number, part.value(id::EPISODE)).unwrap_or_default();
    let name = part.own_title().map_or_else(|| format!("Episode {number}"), str::to_owned);
    let when = [shown(Kind::Date, part.value(id::RELEASED)), shown(Kind::Duration, part.value(id::DURATION))];
    let when = when.into_iter().flatten().collect::<Vec<_>>().join("  ·  ");
    let about = shown(Kind::Notes, part.value(id::DESCRIPTION));
    let still = artwork(s, picture(s, part), part, 16.0 / 9.0, p).w(STILL_W);
    let is_there = part.is_available();
    let words = col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(2.0)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .items_baseline()
                .child(text(name).font(TITLE).color(if is_there { p.tx } else { p.tx3 }).truncate().shrink())
                .child(text(when).font(SMALL).color(p.tx3)),
        )
        .children(about.map(|a| text(a).font(SMALL).color(p.tx2).max_lines(2)));
    row()
        .key(format!("part-{id}"))
        .w_full()
        .px(8.0)
        .py(6.0)
        .gap(10.0)
        .center_y()
        .radius(6.0)
        .fill(p.ui.alpha(if is_next { 0.3 } else { 0.0 }))
        .hover(p.ui.alpha(0.25))
        .cursor(Cursor::Pointer)
        .role("link")
        .label(format!("Episode {number}, {}", part.title()))
        .on_press(move |s: &mut App| s.show_item(id))
        .on_secondary_press(move |s: &mut App, at, _| s.menu = Some((crate::app::Menu::Item(id), at)))
        .child(mark(part, false, p))
        .child(text(number).font(NUM).color(p.tx3).w(26.0))
        .child(still)
        .child(words)
        .children((!is_there).then(|| text("Not found").font(SMALL).color(p.red)))
        .children(is_there.then(|| open_button(part, p)))
}

fn volume(s: &App, part: &Item, p: &Palette) -> El {
    let id = part.id;
    let is_done = has_status(part, FINISHED);
    let is_shown = is_done || s.next_part == Some(id);
    let mut cover = artwork(s, picture(s, part), part, 2.0 / 3.0, p).w_full();
    if s.next_part == Some(id) {
        cover = cover.border(2.0, p.accent);
    }
    // On a finished one it stays; on the others it shows under the pointer.
    let mark = el().key("mark").pin(None, Some(2.0), Some(2.0), None).child(mark(part, true, p));
    let mark = if is_shown { mark } else { mark.group_opacity(0.0, 1.0) };
    let label = part.label().unwrap_or_else(|| part.title().to_owned());
    let pages = shown(Kind::Number, part.value(id::PAGES)).map(|n| format!("{n} pages"));
    let under = part.own_title().map(str::to_owned).or(pages);
    col()
        .key(format!("part-{id}"))
        .w(VOLUME_W)
        .gap(2.0)
        .hover_group()
        .cursor(Cursor::Pointer)
        .role("link")
        .label(part.title().to_owned())
        .on_press(move |s: &mut App| s.show_item(id))
        .on_secondary_press(move |s: &mut App, at, _| s.menu = Some((crate::app::Menu::Item(id), at)))
        .child(cover.child(mark))
        .child(el().h(4.0))
        .child(text(label).font(TITLE).color(p.tx).truncate())
        .children(under.map(|u| text(u).font(SMALL).color(p.tx3).truncate()))
}
