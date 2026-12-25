//! The table: the title and the view's columns. A column is as wide as its rows need until its
//! edge is dragged, and columns of text share the room that's left. Pressing a name sorts by it.

use std::cmp::Reverse;
use std::rc::Rc;

use rune::{Align, Drag, Live, Phase, ScrollPos};
use veta_core::property::{Property, PropertyId};
use veta_core::query::{Direction, Sort};

use super::*;
use crate::app::{Menu, Widths};
use crate::reader::color_of;

pub const ROW_H: f32 = 36.0;
pub const PAD: f32 = 12.0;
const HEADER_H: f32 = 32.0;
const LEAD_W: f32 = 20.0;
const GAP: f32 = 14.0;
const MIN_W: f32 = 44.0;
/// The grab area at a name's right edge, centred in the gap after it.
const HANDLE_W: f32 = 9.0;
const HEADER: TextStyle = TextStyle::new(11.5, 600.0);
/// Room past the widest text, so rounding doesn't cut it.
const FIT_PAD: f32 = 4.0;
/// How many of a column's longest texts are measured: the longest few stand for the rest.
const FIT_SAMPLE: usize = 24;

fn is_number(kind: Kind) -> bool {
    matches!(kind, Kind::Number | Kind::Duration | Kind::Size)
}

/// Whether a column takes a share of the spare room.
fn grows(kind: Kind) -> bool {
    matches!(kind, Kind::Text | Kind::List | Kind::Notes)
}

/// The most a column asks for: one long value doesn't take the table.
fn cap(property: &Property) -> f32 {
    match property.id.as_str() {
        id::TITLE => 460.0,
        _ if grows(property.kind) => 300.0,
        _ => 200.0,
    }
}

fn cell_font(kind: Kind) -> TextStyle {
    if is_number(kind) { NUM } else { BODY }
}

/// The title, then the view's columns that still exist.
fn columns(s: &App) -> impl Iterator<Item = &Property> {
    let title = PropertyId::from(id::TITLE);
    let shown = std::iter::once(title).chain(s.view().columns.iter().filter(|c| c.as_str() != id::TITLE).cloned());
    shown.filter_map(|c| s.library.catalog().get(&c))
}

/// A color's dot, and what's between it and its name.
const DOT_W: f32 = 17.0;

/// What each column needs to show its rows whole.
pub fn fits(s: &App) -> Rc<Widths> {
    if let Some((_, fits)) = s.fits.borrow().as_ref().filter(|(version, _)| *version == s.version) {
        return fits.clone();
    }
    let fit = |property: &Property| {
        let of = |&i: &usize| shown(property.kind, cell_value(&s.library.all()[i], property));
        let mut texts: Vec<String> = s.shown.order.iter().filter_map(of).collect();
        if texts.len() > FIT_SAMPLE {
            texts.select_nth_unstable_by_key(FIT_SAMPLE - 1, |t| Reverse(t.chars().count()));
            texts.truncate(FIT_SAMPLE);
        }
        let measure = |t: &str, font| rune::text::measure(t, &[], font, None).0;
        let content = texts.iter().map(|t| measure(t, cell_font(property.kind))).fold(0.0, f32::max);
        // A color has a dot before it.
        let content = if property.id.as_str() == self::id::COLOR { content + DOT_W } else { content };
        // The name with room for its arrow.
        (content.max(measure(&property.name, HEADER) + 14.0) + FIT_PAD).ceil().clamp(MIN_W, cap(property))
    };
    let fits: Rc<Widths> = Rc::new(columns(s).map(|c| (c.id.clone(), fit(c))).collect());
    *s.fits.borrow_mut() = Some((s.version, fits.clone()));
    fits
}

/// Sizes a cell: the width it was dragged to, else what its column needs, less if there's no room
/// for a column of text.
fn sized(e: El, property: &Property, widths: &Widths, fits: &Widths) -> El {
    let fit = fits.get(&property.id).copied().unwrap_or(MIN_W);
    match widths.get(&property.id) {
        Some(&w) => e.w(w),
        None if grows(property.kind) => {
            let most = if property.id.as_str() == id::TITLE { cap(property).max(fit) } else { fit };
            // From nothing, so a long text takes no more than its column's name over it does.
            e.w(0.0).min_w(floor(property, fit)).max_w(most).grow(fit)
        }
        None => e.w(fit),
    }
}

/// How narrow a column of text gets before the table scrolls sideways instead.
fn floor(property: &Property, fit: f32) -> f32 {
    fit.min(if property.id.as_str() == id::TITLE { 200.0 } else { 130.0 })
}

/// The narrowest the whole table is.
fn min_width(s: &App, fits: &Widths) -> f32 {
    let widths = &s.view().widths;
    let least = |c: &Property| {
        let fit = fits.get(&c.id).copied().unwrap_or(MIN_W);
        widths.get(&c.id).copied().unwrap_or(if grows(c.kind) { floor(c, fit) } else { fit })
    };
    2.0 * (PAD + 8.0) + LEAD_W + columns(s).map(|c| least(c) + GAP).sum::<f32>()
}

/// Puts the names over the rows. They follow the rows sideways, and stay when they scroll down.
pub fn framed(s: &App, viewport: El, rows: El, width: f32, p: &Palette) -> El {
    let fits = fits(s);
    let min_w = min_width(s, &fits).max(width);
    let shift = Live::new([0.0f32, 0.0]);
    let (follow, remember) = (shift.clone(), s.scroll.clone());
    let viewport = viewport.scroll_xy().on_scroll_offset(move |at: ScrollPos| {
        follow.set([-at.offset[0], 0.0]);
        remember.set(at.offset);
    });
    let mut names = row().key("names").h(HEADER_H).px(PAD + 8.0).gap(GAP).center_y().child(el().w(LEAD_W));
    for column in columns(s) {
        names = names.child(name_cell(s, column, &fits, p));
    }
    let line = el().pin(Some(0.0), None, Some(0.0), Some(0.0)).h(1.0).fill(p.ui.alpha(0.7));
    col()
        .key("table")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(el().key("names-clip").w_full().clip_soft(0.0).child(names.min_w(min_w).live_offset(&shift)).child(line))
        .child(viewport.child(rows.min_w(min_w)))
}

fn name_cell(s: &App, property: &Property, fits: &Widths, p: &Palette) -> El {
    let (column, of_menu, of_layout) = (property.id.clone(), property.id.clone(), property.id.clone());
    let sorted = s.view().sorts.first().filter(|sort| sort.property == property.id).map(|sort| sort.direction);
    let arrow = sorted.map(|d| text(if d == Direction::Asc { "↑" } else { "↓" }).font(HEADER).color(p.accent));
    let name =
        text(property.name.clone()).font(HEADER).color(if sorted.is_some() { p.tx } else { p.tx2 }).truncate().shrink();
    let label = row().w_full().gap(4.0).center_y().child(name).children(arrow);
    let label = if is_number(property.kind) { label.justify_end() } else { label };
    let cell = el()
        .key(format!("name-{}", property.id.as_str()))
        .h_full()
        .center_y()
        .cursor(Cursor::Pointer)
        .role("columnheader")
        .label(property.name.clone())
        .on_layout_tx(move |s: &mut App, r, tx| {
            s.laid_out.insert(of_layout.clone(), r[2]);
            tx.live_only();
        })
        .on_press(move |s: &mut App| sort_by(s, &column))
        .on_secondary_press(move |s: &mut App, at, _| s.menu = Some((Menu::Column(of_menu.clone()), at)))
        .child(label)
        .child(edge(property, fits, p));
    sized(cell, property, &s.view().widths, fits)
}

/// Sorts by a column alone: up, then down, then not at all.
fn sort_by(s: &mut App, column: &PropertyId) {
    let next = match &s.view().sorts[..] {
        [Sort { property, direction: Direction::Asc }, ..] if property == column => Some(Direction::Desc),
        [Sort { property, .. }, ..] if property == column => None,
        _ => Some(Direction::Asc),
    };
    s.edit_view(|v| v.sorts = next.map(|direction| Sort { property: column.clone(), direction }).into_iter().collect());
}

/// Drag a name's right edge to set its column's width; double-click for its own again.
fn edge(property: &Property, fits: &Widths, p: &Palette) -> El {
    let column = property.id.clone();
    let fit = fits.get(&column).copied().unwrap_or(MIN_W);
    el().key(format!("edge-{}", column.as_str()))
        .pin(None, Some(0.0), Some(-(GAP + HANDLE_W) / 2.0), Some(0.0))
        .w(HANDLE_W)
        .center()
        .cursor(Cursor::ResizeColumn)
        .role("separator")
        .label(format!("Resize {}", property.name))
        .hover_group()
        .child(el().w(1.0).h(14.0).fill(p.ui2).group_opacity(0.25, 1.0))
        .on_drag(move |s: &mut App, d: &mut Drag, _: &mut Tx| match d.phase {
            Phase::Down if d.clicks >= 2 => {
                d.data = f32::NAN;
                s.edit_view(|v| _ = v.widths.remove(&column));
            }
            Phase::Down => {
                let start = s.view().widths.get(&column).or_else(|| s.laid_out.get(&column));
                d.data = start.copied().unwrap_or(fit);
            }
            Phase::Move | Phase::Up if d.data.is_nan() || (d.phase == Phase::Up && d.dx == 0.0) => {}
            Phase::Move | Phase::Up => {
                let width = if d.cancelled() { d.data } else { (d.data + d.dx).max(MIN_W).round() };
                s.edit_view(|v| _ = v.widths.insert(column.clone(), width));
            }
        })
}

/// An item's title is its file's name when nothing else gives one, and the cell says so too.
fn cell_value<'a>(item: &'a Item, property: &Property) -> &'a Value {
    item.value(property.id.as_str())
}

pub fn item_row(s: &App, key: String, item: &Item, n: usize, is_selected: bool, p: &Palette) -> El {
    let (id, fits, words) = (item.id, fits(s), search_words(s));
    let fill = match is_selected || s.picked.contains(&id) {
        true => p.selected.alpha(if p.dark { 0.22 } else { 0.16 }),
        false => p.ui.alpha(if n.is_multiple_of(2) { 0.0 } else { 0.14 }),
    };
    // What it is, or the box that picks it.
    let glyph = icon(type_icon(item.item_type), 15.0).color(p.tx3);
    let glyph = if s.is_picking() { glyph.opacity(0.0) } else { glyph.group_opacity(1.0, 0.0) };
    let lead = el()
        .size(LEAD_W, LEAD_W)
        .center()
        .child(glyph)
        .child(el().pin(Some(1.0), None, None, Some(1.0)).child(picking::pick_box(s, id, 18.0, p)));
    let mut r = picking::pressable(row(), id)
        .key(key)
        .hover_group()
        .w_full()
        .h(ROW_H)
        .px(8.0)
        .gap(GAP)
        .center_y()
        .radius(4.0)
        .fill(fill)
        .hover(p.ui.alpha(0.3))
        .cursor(Cursor::Pointer)
        .role("row")
        .label(item.title().to_owned())
        .on_secondary_press(move |s: &mut App, at, _| {
            s.selected = Some(id);
            s.menu = Some((Menu::Item(id), at));
        })
        .child(lead);
    for column in columns(s) {
        let is_title = column.id.as_str() == self::id::TITLE;
        let content = match shown(column.kind, cell_value(item, column)) {
            None if is_title => item.title().to_owned(),
            content => content.unwrap_or_default(),
        };
        // A highlight can have several paragraphs, and a row has one line.
        let content = if content.contains('\n') { content.replace('\n', " ") } else { content };
        let ink = match (is_title, s.library.is_available(item)) {
            (true, true) => p.tx,
            (true, false) => p.tx3,
            (false, _) => p.tx2,
        };
        let cell =
            marked(text(content.clone()), &content, &words, p).font(cell_font(column.kind)).color(ink).truncate();
        let cell = if is_number(column.kind) { cell.align(Align::End) } else { cell };
        let is_color = column.id.as_str() == self::id::COLOR && item.highlight.is_some();
        let cell = match is_color {
            true => {
                let dot = el().size(10.0, 10.0).radius(5.0).fill(p.highlight(color_of(item)));
                row().gap(DOT_W - 10.0).center_y().child(dot).child(cell.shrink())
            }
            false => cell,
        };
        r = r.child(sized(cell, column, &s.view().widths, &fits).key(format!("cell-{}", column.id.as_str())));
    }
    r
}
