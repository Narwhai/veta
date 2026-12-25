//! Picking several items: the box on each, the bar under the view, and the page that changes a
//! property on all of them.

use rune::ScrollSpec;
use veta_core::Change;
use veta_core::item::ItemId;
use veta_core::property::Property;

use super::*;
use crate::app::{Cell, Editor, Shared, Target};

/// How many covers the page shows of what's picked.
const COVERS: usize = 60;
const COVER_H: f32 = 74.0;
/// How many of a list's names show, the most common first.
const NAMES: usize = 10;
/// How many different values are spelled out.
const DIFFERENT: usize = 4;

/// The box that picks an item. It shows as someone points at the item, or on all of them once one
/// is picked.
pub fn pick_box(s: &App, id: ItemId, size: f32, p: &Palette) -> El {
    let is_on = s.picked.contains(&id);
    let mark = icon(&rune_kit::glyphs::CHECK_SMALL, size * 0.72).color(p.on_accent);
    let (fill, line) = if is_on { (p.accent, p.accent) } else { (p.bg.alpha(0.72), p.tx2.alpha(0.8)) };
    let pick = el()
        .key(format!("pick-{id}"))
        .size(size, size)
        .radius(4.0)
        .center()
        .fill(fill)
        .border(1.5, line)
        .cursor(Cursor::Pointer)
        .role("checkbox")
        .checked(is_on)
        .label("Pick")
        .on_press_with(rune::Mods::SHIFT, move |s: &mut App| s.pick_to(id))
        .on_press(move |s: &mut App| s.toggle_pick(id))
        .children(is_on.then_some(mark));
    if s.is_picking() { pick } else { pick.group_opacity(0.0, 1.0) }
}

/// What pressing an item does: open its page, or pick it once anything is picked.
pub fn pressable(e: El, id: ItemId) -> El {
    e.on_press_with(rune::Mods::CMD, move |s: &mut App| s.toggle_pick(id))
        .on_press_with(rune::Mods::SHIFT, move |s: &mut App| s.pick_to(id))
        .on_press(move |s: &mut App| if s.is_picking() { s.toggle_pick(id) } else { s.show_item(id) })
}

/// Under the view while anything is picked.
pub fn bar(s: &App, p: &Palette) -> Option<El> {
    if !s.is_picking() {
        return None;
    }
    let (count, hidden) = (s.picked.len(), s.picked_elsewhere());
    let hidden = (hidden > 0)
        .then(|| text(format!("{hidden} not shown here")).key("picked-hidden").font(BODY).color(p.tx3).truncate());
    let edit = button("picked-edit", &icons::EDIT, "Edit properties…", true, p).on_press(|s: &mut App| s.show_picked());
    let quiet = |key, label| films::quiet(key, label, p);
    let bar = row()
        .key("pick-bar")
        .w_full()
        .h(50.0)
        .px(20.0)
        .gap(8.0)
        .center_y()
        .fill(p.bg2)
        .child(text(format!("{count} picked")).key("picked-count").font(TITLE).color(p.tx))
        .children(hidden)
        .child(el().grow(1.0))
        .child(quiet("pick-all", "Pick all").help("Ctrl+A").on_press(|s: &mut App| s.pick_all()))
        .children(merge_button(s, p))
        .child(quiet("pick-done", "Done").help("Esc").on_press(|s: &mut App| s.stop_picking()))
        .child(edit);
    Some(col().w_full().child(divider(p)).child(bar))
}

/// Making two picked ones one.
fn merge_button(s: &App, p: &Palette) -> Option<El> {
    let picked: Vec<&Item> = s.picked.iter().filter_map(|id| s.library.item(*id)).collect();
    let &[one, other] = &picked[..] else { return None };
    let (into, from) = (one.id, other.id);
    let merge = button("picked-merge", &icons::MERGE, "Merge", false, p).help("Make these two copies one");
    s.library.could_merge(one, other).then(|| {
        merge.on_press(move |s: &mut App| {
            s.stop_picking();
            s.merge(into, from);
            s.show_item(into);
        })
    })
}

/// Everything that's picked, and what it has in common.
pub fn page(s: &App, p: &Palette, kit: &Kit, layer: &mut Vec<El>) -> El {
    let items: Vec<&Item> = s.picked.iter().filter_map(|id| s.library.item(*id)).collect();
    let count = items.len();
    let types = s.picked_types().into_iter().map(|t| {
        let n = items.iter().filter(|i| i.item_type == t).count();
        format!("{n} {}{}", t.label().to_lowercase(), if n == 1 { "" } else { "s" })
    });
    let types: Vec<String> = types.collect();
    let (title, under) = match &types[..] {
        [one] => (one.clone(), None),
        _ => (format!("{count} items"), Some(types.join("  ·  "))),
    };
    let covers = items.iter().take(COVERS).map(|item| cover(s, item, p));
    let more = (count > COVERS).then(|| text(format!("and {} more", count - COVERS)).font(BODY).color(p.tx3));
    let editor = s.editor.as_ref().filter(|e| e.target == Target::Picked);
    let rows = s
        .listed_on_picked()
        .into_iter()
        .filter_map(|property| Some(line(s, property, s.shared(&property.id)?, count, editor, p, kit)));
    let rows: Vec<El> = rows.collect();
    let about = "A change here goes to all of them. Press a cover to leave that one out.";
    let body = col()
        .key("picked-body")
        .w_full()
        .max_w(900.0)
        .px(28.0)
        .pt(10.0)
        .pb(40.0)
        .gap(12.0)
        .child(back_button(s, p))
        .child(
            row()
                .w_full()
                .gap(12.0)
                .center_y()
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .gap(2.0)
                        .child(text(title).key("picked-title").font(PAGE_TITLE).color(p.tx))
                        .children(under.map(|u| text(u).font(BODY).color(p.tx2))),
                )
                .children(merge_button(s, p)),
        )
        .child(row().w_full().gap(6.0).flex_wrap().center_y().children(covers).children(more))
        .child(hint(about, p).px(0.0))
        .child(divider(p))
        .child(col().key("properties").w_full().gap(2.0).children(rows).child(properties::ending(
            s,
            Target::Picked,
            editor,
            p,
            kit,
            layer,
        )));
    col().key("picked-page").w_full().h_full().scroll(ScrollSpec { stick_bottom: false }).child(body)
}

fn cover(s: &App, item: &Item, p: &Palette) -> El {
    let id = item.id;
    let image = picture(s, item);
    let size = image.as_ref().map(|i| i.pixels().size()).filter(|(w, h)| *w > 0 && *h > 0);
    let ratio = size.map_or(2.0 / 3.0, |(w, h)| w as f32 / h as f32).clamp(0.5, 1.8);
    let out = el()
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .radius(4.0)
        .center()
        .fill(Color::BLACK.alpha(0.55))
        .group_opacity(0.0, 1.0)
        .child(icon(&rune_kit::glyphs::CLOSE, 14.0).color(Color::WHITE));
    el().key(format!("leave-{id}"))
        .size(COVER_H * ratio, COVER_H)
        .hover_group()
        .cursor(Cursor::Pointer)
        .role("button")
        .focusable(true)
        .label(format!("Leave out {}", item.title()))
        .help(item.title().to_owned())
        .on_press(move |s: &mut App| s.leave_out(id))
        .child(artwork(s, image, item, ratio, p).w_full())
        .child(out)
}

fn line(
    s: &App,
    property: &Property,
    shared: &Shared,
    count: usize,
    editor: Option<&Editor>,
    p: &Palette,
    kit: &Kit,
) -> El {
    let id = property.id.clone();
    let cell = Cell::Value(id.clone());
    let is_list = property.kind == Kind::List;
    let value = match editor.filter(|e| e.cell == cell) {
        Some(e) if property.kind == Kind::Notes => properties::note_field(e, &cell, kit),
        Some(e) if is_list => col()
            .grow(1.0)
            .gap(4.0)
            .children((!shared.values.is_empty()).then(|| names(s, property, shared, count, p)))
            .child(row().w_full().child(properties::field(e, "Add a value to all of them…", kit))),
        Some(e) => row().grow(1.0).child(properties::field(e, property.kind.placeholder(), kit)),
        None => {
            let content = match (is_list, shared.common()) {
                _ if shared.values.is_empty() => text("Empty").font(BODY).color(p.tx3.alpha(0.7)),
                (true, _) => names(s, property, shared, count, p),
                (false, Some(value)) => text(property.kind.display(value)).font(BODY).color(p.tx).wrap().max_lines(4),
                (false, None) => text(differences(property, shared)).font(BODY).color(p.tx2).wrap(),
            };
            row()
                .key(format!("value-{}", id.as_str()))
                .min_h(properties::CELL_H)
                .px(6.0)
                .py(4.0)
                .center_y()
                .radius(4.0)
                .hover(p.ui.alpha(0.3))
                .cursor(Cursor::Text)
                .role("button")
                .focusable(true)
                .preserve_focus_on_press(true)
                .label(format!("Edit {}", property.name))
                .on_press(move |s: &mut App, tx: &mut Tx| properties::open(s, Target::Picked, cell.clone(), tx))
                .child(content.shrink().min_w(0.0))
        }
    };
    let back = (shared.edited > 0).then(|| {
        let on = if shared.edited == 1 { "1 item".to_owned() } else { format!("{} items", shared.edited) };
        icon_button(format!("reset-{}", id.as_str()), &icons::UNDO, &format!("Undo what was typed on {on}"), p)
            .group_opacity(0.35, 1.0)
            .on_press(move |s: &mut App| s.reset_value(Target::Picked, &id))
    });
    row()
        .key(format!("property-{}", property.id.as_str()))
        .w_full()
        .gap(8.0)
        .items_start()
        .hover_group()
        .child(properties::name_of(property, property.kind.label(), p))
        .child(value.grow(1.0).shrink().min_w(0.0))
        .child(el().w(24.0).children(back))
}

/// "Finished on 3, Planned on 2, empty on 7", or how many different ones there are.
fn differences(property: &Property, shared: &Shared) -> String {
    let empty = (shared.empty > 0).then(|| format!("empty on {}", shared.empty));
    if shared.values.len() > DIFFERENT {
        return [Some(format!("{} different values", shared.values.len())), empty]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(", ");
    }
    let of = |(value, count): &(Value, usize)| {
        let value = property.kind.display(value);
        let cut = value.char_indices().nth(40).map_or(value.clone(), |(at, _)| format!("{}…", &value[..at]));
        format!("{cut} on {count}")
    };
    shared.values.iter().map(of).chain(empty).collect::<Vec<_>>().join(", ")
}

/// A list's names. One that only some have says how many, and a press gives it to the rest.
fn names(s: &App, property: &Property, shared: &Shared, count: usize, p: &Palette) -> El {
    let id = &property.id;
    let (fill, ink) = p.list_chip();
    let chip = |(n, (value, has)): (usize, &(Value, usize))| {
        let value = value.texts().first().cloned().unwrap_or_default();
        let is_all = *has == count;
        let (of_add, added) = (id.clone(), value.clone());
        let (of_remove, removed) = (id.clone(), value.clone());
        let on = if *has == 1 { "1 item".to_owned() } else { format!("{has} items") };
        let small = |key: &str, glyph: &'static Icon, help: String| {
            el().key(format!("{key}-{}-{n}", id.as_str()))
                .size(16.0, 16.0)
                .center()
                .radius(3.0)
                .hover(p.selected.alpha(0.25))
                .hover_alone()
                .cursor(Cursor::Pointer)
                .role("button")
                .preserve_focus_on_press(true)
                .label(help.clone())
                .help(help)
                .group_opacity(0.3, 1.0)
                .child(icon(glyph, 9.0).color(ink))
        };
        let add = (!is_all).then(|| {
            small("give", &icons::PLUS, format!("Add “{value}” to all {count}"))
                .on_press(move |s: &mut App| s.write(Target::Picked, &of_add, Change::Add(&added)))
        });
        let remove = small("remove", &rune_kit::glyphs::CLOSE, format!("Take “{value}” off {on}"))
            .on_press(move |s: &mut App| s.remove_from_list(Target::Picked, &of_remove, &removed));
        row()
            .hover_group()
            .pl(7.0)
            .pr(3.0)
            .py(1.0)
            .gap(2.0)
            .radius(4.0)
            .center_y()
            .shrink()
            .min_w(0.0)
            .fill(if is_all { fill } else { fill.alpha(0.0) })
            .border(1.0, fill)
            .child(text(value).font(BODY).color(if is_all { ink } else { p.tx2 }).wrap().shrink())
            .children((!is_all).then(|| text(has.to_string()).font(NUM).color(p.tx3).pl(4.0).pr(2.0)))
            .children(add)
            .child(remove)
    };
    let is_open = s.unfolded.contains(id);
    let shows = if is_open { usize::MAX } else { NAMES };
    let more = shared.values.len().saturating_sub(shows);
    let of_more = id.clone();
    let more = (more > 0).then(|| {
        text(format!("{more} more…"))
            .key(format!("unfold-{}", id.as_str()))
            .font(BODY)
            .color(p.accent)
            .px(4.0)
            .cursor(Cursor::Pointer)
            .role("button")
            .preserve_focus_on_press(true)
            .on_press(move |s: &mut App| s.unfolded.push(of_more.clone()))
    });
    let chips = shared.values.iter().take(shows).enumerate().map(chip);
    row().gap(4.0).flex_wrap().center_y().children(chips).children(more)
}
