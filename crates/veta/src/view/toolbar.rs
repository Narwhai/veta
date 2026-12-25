//! Above the list: what's shown and how much, a search, and the controls that shape the view.

use rune::{Drag, KeyEvent, Phase};
use rune_kit::{Placement, Select, popover, scrim};
use veta_core::property::{Property, PropertyId};
use veta_core::query::{Direction, GroupBy, Layout, Sort};

use super::sidebar::{VIEW_GAP, VIEW_ROW};
use super::*;
use crate::app::playing::QUEUE_ROW;
use crate::app::{Panel, Reorder, Reorderable};
use crate::prefs::CARD_SIZES;

const PAD: f32 = 20.0;
pub const GRIP_W: f32 = 18.0;
const SORT_ROW: f32 = 32.0;
const COLUMN_ROW: f32 = 30.0;
/// Below this width the buttons show only their icons.
const COMPACT_W: f32 = 760.0;

pub fn toolbar(s: &App, p: &Palette, cx: &mut Cx<App>, kit: &Kit, layer: &mut Vec<El>) -> El {
    let width = cx.layout_size("page").map_or(960.0, |[w, _]| w);
    let compact = width < COMPACT_W;
    let count = s.shown.order.len();
    let all = s.counts[s.active];
    let count = if count == all { count.to_string() } else { format!("{count} of {all}") };
    let search =
        if s.search.text.is_empty() { TextInput::new(&s.search) } else { TextInput::new(&s.search).clear_button() };
    let search = search
        .placeholder("Search this view")
        .label("Search this view")
        .leading_icon(&rune_kit::glyphs::SEARCH)
        .width(Some((width * 0.3).clamp(150.0, 260.0)))
        .on_edit(|s: &mut App| &mut s.search)
        .on_change(|s: &mut App, tx| {
            s.refresh();
            tx.scroll_to_instant("items", 0.0, 0.0);
        })
        .on_action(|s: &mut App, _| s.clear_search())
        .on_key(|s: &mut App, ev, tx| match ev.key {
            rune::Key::Escape => {
                s.clear_search();
                tx.blur();
                true
            }
            rune::Key::Enter | rune::Key::Down => {
                tx.blur();
                true
            }
            _ => false,
        })
        .build(kit)
        .key("search");
    let head = row()
        .w_full()
        .h(48.0)
        .gap(10.0)
        .center_y()
        .child(text(s.view().name.clone()).key("view-title").font(VIEW_TITLE).color(p.tx).truncate().shrink())
        .child(text(count).key("count").font(NUM).color(p.tx3))
        .child(el().grow(1.0))
        .child(search);

    let view = s.view();
    let types_label = match &view.types[..] {
        [] => "All types".to_owned(),
        types => types.iter().map(|t| t.plural()).collect::<Vec<_>>().join(", "),
    };
    let name = |id: &PropertyId| s.library.catalog().get(id).map_or("deleted property", |p| &p.name);
    let filter_label = match view.filter.condition_count() {
        0 => "Filter".to_owned(),
        1 => "1 filter".to_owned(),
        n => format!("{n} filters"),
    };
    let sort_label = match &view.sorts[..] {
        [] => "Sort".to_owned(),
        [one] => format!("Sort: {}", name(&one.property)),
        many => format!("Sort: {}", many.len()),
    };
    let group_label = view.group_by.as_ref().map_or("Group".to_owned(), |g| format!("Group: {}", name(&g.property)));
    let grid = view.layout == Layout::Grid;
    let mut tool = |panel: Panel, glyph, label: String, active: bool, body: &dyn Fn(&mut Vec<El>) -> El| {
        let help =
            if panel == Panel::Filter && active { view.filter.summary(s.library.catalog()) } else { label.clone() };
        opener(
            s,
            kit,
            layer,
            panel,
            tool_button(panel, glyph, label, help, active, compact, s.panel == Some(panel), p),
            body,
        )
    };
    let mut tools = row()
        .key("tools")
        .w_full()
        .h(36.0)
        .gap(6.0)
        .center_y()
        .child(tool(Panel::Types, &icons::EVERYTHING, types_label, !view.types.is_empty(), &|_| types_body(s, p)))
        .child(tool(Panel::Filter, &icons::FILTER, filter_label, !view.filter.children.is_empty(), &|above| {
            filters::body(s, p, kit, above)
        }))
        .child(tool(Panel::Sort, &icons::SORT, sort_label, !view.sorts.is_empty(), &|above| {
            sort_body(s, p, kit, above)
        }))
        .child(tool(Panel::Group, &icons::GROUP, group_label, view.group_by.is_some(), &|above| {
            group_body(s, p, kit, above)
        }));
    if !grid {
        tools =
            tools.child(tool(Panel::Columns, &icons::COLUMNS, "Columns".to_owned(), false, &|_| columns_body(s, p)));
    }
    tools = tools.child(el().grow(1.0));
    if grid {
        tools = tools.child(size_slider(s, p));
    }
    let options = [("grid", "Grid", Some(&icons::GRID_SMALL)), ("table", "Table", Some(&icons::LIST))];
    let layout = segments("layout", &options, if grid { "grid" } else { "table" }, p, |s: &mut App, chosen: &str| {
        let layout = if chosen == "grid" { Layout::Grid } else { Layout::Table };
        if s.view().layout != layout {
            s.close_panel();
            s.edit_view(|v| v.layout = layout);
        }
    });
    col().key("toolbar").w_full().px(PAD).pb(10.0).child(head).child(tools.child(layout))
}

fn panel_key(panel: Panel) -> &'static str {
    match panel {
        Panel::Types => "types",
        Panel::Filter => "filter",
        Panel::Sort => "sort",
        Panel::Group => "group",
        Panel::Columns => "columns",
        Panel::Look => "look",
        Panel::Book => "reader-more",
    }
}

#[allow(clippy::too_many_arguments)]
fn tool_button(
    panel: Panel,
    glyph: &'static Icon,
    label: String,
    help: String,
    active: bool,
    compact: bool,
    open: bool,
    p: &Palette,
) -> El {
    let ink = if active { p.accent } else { p.tx2 };
    let button = row()
        .key(panel_key(panel))
        .h(28.0)
        .px(if compact { 7.0 } else { 10.0 })
        .gap(6.0)
        .center_y()
        .radius(5.0)
        .fill(p.ui.alpha(if open { 0.75 } else { 0.4 }))
        .hover(p.ui.alpha(0.6))
        .press(p.ui.alpha(0.8))
        .cursor(Cursor::Pointer)
        .role("button")
        .label(label.clone())
        .child(icon(glyph, 15.0).color(ink));
    if compact || help != label {
        return if compact { button.help(help) } else { button.help(help).child(tool_label(label, ink)) };
    }
    button.child(tool_label(label, ink))
}

fn tool_label(label: String, ink: Color) -> El {
    text(label).key("label").font(TITLE).color(ink).truncate().max_w(170.0)
}

/// A button that opens `panel` under it. Selects in the body put their lists in a layer above it.
pub fn opener(
    s: &App,
    kit: &Kit,
    layer: &mut Vec<El>,
    panel: Panel,
    button: El,
    body: &dyn Fn(&mut Vec<El>) -> El,
) -> El {
    let open = s.panel == Some(panel);
    if open {
        let anchor = panel_key(panel);
        let mut above = Vec::new();
        let content = body(&mut above)
            .key(format!("{anchor}-panel"))
            .role("dialog")
            .label(format!("{panel:?}"))
            .modal(true, |s: &mut App| s.close_panel())
            .focus_return(anchor);
        layer.push(scrim(format!("{anchor}-scrim"), |s: &mut App| s.close_panel()));
        layer.push(popover::anchored(kit, popover::raised(kit, content, 10.0), anchor, Placement::BottomStart, 6.0));
        layer.append(&mut above);
    }
    button.expanded(open).on_press(move |s: &mut App| s.toggle_panel(panel))
}

fn size_slider(s: &App, p: &Palette) -> El {
    let (least, most) = (*CARD_SIZES.start(), *CARD_SIZES.end());
    let part = (s.card_size() - least) / (most - least);
    let at = move |d: &Drag| least + (d.x / d.w).clamp(0.0, 1.0) * (most - least);
    let track = el()
        .key("card-size")
        .w(92.0)
        .h(20.0)
        .center_y()
        .cursor(Cursor::Pointer)
        .role("slider")
        .focusable(true)
        .label("Card size")
        .help("Card size (double-click for the usual one)")
        .a11y_value(format!("{}", s.card_size().round()))
        .child(el().w_full().h(3.0).radius(1.5).fill(p.ui.alpha(0.9)).child(
            // The knob rides the fill's end, centred on it.
            el().w_frac(part).h(3.0).radius(1.5).fill(p.ui2).child(el().size(12.0, 12.0).radius(6.0).fill(p.tx2).pin(
                None,
                Some(-4.5),
                Some(-6.0),
                None,
            )),
        ))
        .on_step(|s: &mut App, steps, _| {
            let size = s.card_size() + steps as f32 * 8.0;
            s.set_card_size(Some(size));
        })
        .on_double_press(|s: &mut App| s.set_card_size(None))
        .on_drag(move |s: &mut App, d: &mut Drag, _: &mut Tx| match d.phase {
            Phase::Down => d.data = s.card_size(),
            Phase::Move => s.set_card_size(Some(at(d))),
            Phase::Up if d.cancelled() => s.set_card_size(Some(d.data)),
            Phase::Up if d.dx != 0.0 || d.clicks < 2 => s.set_card_size(Some(at(d))),
            Phase::Up => {}
        });
    row()
        .gap(6.0)
        .center_y()
        .pr(6.0)
        .child(icon(&icons::GRID_SMALL, 14.0).color(p.tx3))
        .child(track)
        .child(icon(&icons::GRID_LARGE, 14.0).color(p.tx3))
}

// What the popovers hold

fn types_body(s: &App, p: &Palette) -> El {
    let types = &s.view().types;
    let everything = check_row("type-all".into(), "Everything", types.is_empty(), p)
        .on_press(|s: &mut App| s.edit_view(|v| v.types.clear()));
    let rows = ItemType::ALL.into_iter().map(|t| {
        check_row(format!("type-{}", t.code()), t.plural(), types.contains(&t), p).on_press(move |s: &mut App| {
            s.edit_view(|v| {
                match v.types.iter().position(|x| *x == t) {
                    Some(at) => drop(v.types.remove(at)),
                    None => v.types.push(t),
                }
                v.types.sort();
            })
        })
    });
    col().w(200.0).padding(6.0).gap(2.0).child(everything).child(divider(p)).children(rows)
}

fn sort_body(s: &App, p: &Palette, kit: &Kit, above: &mut Vec<El>) -> El {
    let sorts = &s.view().sorts;
    let mut body = col().w(380.0).padding(8.0).gap(4.0);
    if sorts.is_empty() {
        body = body.child(hint("In library order: by title, ignoring “The” and “A”.", p));
    }
    for (n, sort) in sorts.iter().enumerate() {
        let property =
            property_select(s, kit, above, format!("sort{n}-property"), &sort.property, ordered, move |s, id| {
                s.edit_view(|v| v.sorts[n].property = id);
            });
        let kind = s.library.catalog().get(&sort.property).map_or(Kind::Text, |p| p.kind);
        let direction = direction_button(format!("sort{n}-direction"), sort.direction, kind, p)
            .on_press(move |s: &mut App| s.edit_view(|v| v.sorts[n].direction = flipped(v.sorts[n].direction)));
        let remove = icon_button(format!("sort{n}-remove"), &icons::TRASH, "Remove sort", p)
            .on_press(move |s: &mut App| s.edit_view(|v| drop(v.sorts.remove(n))));
        let mut line = row()
            .key(format!("sort{n}"))
            .h(SORT_ROW)
            .gap(6.0)
            .center_y()
            .offset(0.0, shifted(s, Reorderable::Sorts, n));
        if dragged(s, Reorderable::Sorts, n) {
            line = line.fill(p.ui).radius(4.0).raise();
        }
        if sorts.len() > 1 {
            line = line.child(handle(format!("sort{n}-grip"), Reorderable::Sorts, n, p));
        }
        let word = text(if n == 0 { "Sort by" } else { "then by" }).font(SMALL).color(p.tx3).w(50.0);
        body = body.child(line.child(word).child(property).child(direction).child(el().grow(1.0)).child(remove));
    }
    let next = s.offered().find(|p| ordered(p) && !sorts.iter().any(|s| s.property == p.id)).map(|p| p.id.clone());
    body.children(next.map(|id| {
        menu_row("add-sort", &icons::PLUS, "Add sort", p).on_press(move |s: &mut App| {
            let sort = Sort { property: id.clone(), direction: Direction::Asc };
            s.edit_view(|v| v.sorts.push(sort));
        })
    }))
}

fn group_body(s: &App, p: &Palette, kit: &Kit, above: &mut Vec<El>) -> El {
    let body = col().w(380.0).padding(8.0).gap(4.0);
    let Some(group) = &s.view().group_by else {
        // What most people would group their books or films by.
        let first = if s.view().types == [ItemType::Book] { id::AUTHOR } else { id::YEAR };
        return body
            .child(hint(
                "Splits the view into sections by a property. An item with several authors or genres shows under each.",
                p,
            ))
            .child(menu_row("add-group", &icons::PLUS, "Group by…", p).on_press(move |s: &mut App| {
                s.collapsed.clear();
                s.edit_view(|v| v.group_by = Some(GroupBy { property: first.into(), direction: Direction::Asc }));
            }));
    };
    let property = property_select(s, kit, above, "group-property".into(), &group.property, ordered, |s, id| {
        s.collapsed.clear();
        s.edit_view(|v| v.group_by = v.group_by.take().map(|g| GroupBy { property: id, ..g }));
    });
    let kind = s.library.catalog().get(&group.property).map_or(Kind::Text, |p| p.kind);
    let direction = direction_button("group-direction".into(), group.direction, kind, p).on_press(|s: &mut App| {
        s.edit_view(|v| v.group_by = v.group_by.take().map(|g| GroupBy { direction: flipped(g.direction), ..g }));
    });
    let remove = icon_button("group-remove", &icons::TRASH, "Stop grouping", p).on_press(|s: &mut App| {
        s.collapsed.clear();
        s.edit_view(|v| v.group_by = None);
    });
    let word = text("Group by").font(SMALL).color(p.tx3).w(56.0);
    let line = row()
        .h(SORT_ROW)
        .gap(6.0)
        .center_y()
        .child(word)
        .child(property)
        .child(direction)
        .child(el().grow(1.0))
        .child(remove);
    let (glyph, label) = if s.collapsed.is_empty() {
        (&icons::COLLAPSE, "Fold all groups")
    } else {
        (&icons::EXPAND, "Unfold all groups")
    };
    body.child(line)
        .child(divider(p))
        .child(menu_row("fold-all", glyph, label, p).on_press(|s: &mut App| s.toggle_all_groups()))
}

fn columns_body(s: &App, p: &Palette) -> El {
    let shown = &s.view().columns;
    let catalog = s.library.catalog();
    let others = s.offered().filter(|c| c.id.as_str() != id::TITLE && !shown.contains(&c.id));
    let mut list = col().w_full().gap(2.0);
    for (n, property) in shown.iter().filter_map(|c| catalog.get(c)).chain(others).enumerate() {
        let on = n < shown.len();
        let column = property.id.clone();
        let mut line = check_row(format!("column-{}", column.as_str()), &property.name, on, p).pl(4.0).on_press(
            move |s: &mut App| {
                s.edit_view(|v| match v.columns.iter().position(|c| *c == column) {
                    Some(at) => drop(v.columns.remove(at)),
                    None => v.columns.push(column.clone()),
                });
            },
        );
        if on {
            line = line.offset(0.0, shifted(s, Reorderable::Columns, n));
            if dragged(s, Reorderable::Columns, n) {
                line = line.fill(p.ui).raise();
            }
        }
        let slot = if on && shown.len() > 1 {
            handle(format!("column{n}-grip"), Reorderable::Columns, n, p)
        } else {
            el().w(GRIP_W)
        };
        list = list.child(
            row()
                .key(format!("column-line-{}", property.id.as_str()))
                .w_full()
                .center_y()
                .child(slot)
                .child(line.grow(1.0).shrink()),
        );
    }
    let scroll = col().w_full().max_h(400.0).scroll(rune::ScrollSpec { stick_bottom: false }).child(list);
    col()
        .w(270.0)
        .padding(8.0)
        .gap(4.0)
        .child(hint("Shown after the title. Drag a grip to reorder.", p))
        .child(scroll)
        .child(divider(p))
        .child(
            menu_row("reset-widths", &icons::UNDO, "Reset widths", p)
                .on_press(|s: &mut App| s.edit_view(|v| v.widths.clear())),
        )
}

// Pieces the popovers share

/// Whether a property has an order worth sorting or grouping by.
fn ordered(property: &Property) -> bool {
    property.kind != Kind::Notes
}

fn flipped(direction: Direction) -> Direction {
    if direction == Direction::Asc { Direction::Desc } else { Direction::Asc }
}

fn direction_button(key: String, direction: Direction, kind: Kind, p: &Palette) -> El {
    let (up, down) = match kind {
        Kind::Text | Kind::List | Kind::Notes => ("A → Z", "Z → A"),
        Kind::Date | Kind::DateTime => ("Old → new", "New → old"),
        Kind::Time => ("Early → late", "Late → early"),
        Kind::Duration => ("Short → long", "Long → short"),
        Kind::Number | Kind::Size => ("0 → 9", "9 → 0"),
    };
    let label = if direction == Direction::Asc { up } else { down };
    row()
        .key(key)
        .h(26.0)
        .px(8.0)
        .radius(4.0)
        .center()
        .fill(p.ui.alpha(0.4))
        .hover(p.ui.alpha(0.6))
        .cursor(Cursor::Pointer)
        .role("button")
        .label(format!("Direction: {label}"))
        .child(text(label).font(SMALL).color(p.tx))
}

/// A select over the properties the view offers that `fits` keeps.
pub fn property_select(
    s: &App,
    kit: &Kit,
    above: &mut Vec<El>,
    key: String,
    current: &PropertyId,
    fits: fn(&Property) -> bool,
    choose: impl Fn(&mut App, PropertyId) + Clone + 'static,
) -> El {
    let names: Vec<&str> = s.offered().filter(|p| fits(p)).map(|p| p.name.as_str()).collect();
    let current = s.library.catalog().get(current).map_or("Deleted property", |p| &p.name);
    select(s, kit, above, key, &names, current, 150.0, move |s, name| {
        if let Some(id) = s.library.catalog().find(name).map(|p| p.id.clone()) {
            choose(s, id);
        }
    })
}

/// A kit select whose open state is the app's.
#[allow(clippy::too_many_arguments)]
pub fn select(
    s: &App,
    kit: &Kit,
    above: &mut Vec<El>,
    key: String,
    options: &[&str],
    current: &str,
    width: f32,
    choose: impl Fn(&mut App, &str) + Clone + 'static,
) -> El {
    let open = s.open_select.as_deref() == Some(key.as_str());
    let toggled = key.clone();
    Select::new(key.clone(), options)
        .current(Some(current))
        .label(key)
        .width(width)
        .open(open)
        .placement(Placement::BottomStart)
        .on_toggle(move |s: &mut App| {
            s.open_select = (s.open_select.as_ref() != Some(&toggled)).then(|| toggled.clone())
        })
        .on_close(|s: &mut App| s.open_select = None)
        .on_choose(move |s: &mut App, chosen: &str, _: &mut Tx| {
            s.open_select = None;
            choose(s, chosen);
        })
        .build(kit, above)
}

// Reordering

fn pitch(list: Reorderable) -> f32 {
    match list {
        Reorderable::Views => VIEW_ROW + VIEW_GAP,
        Reorderable::Sorts => SORT_ROW + 4.0,
        Reorderable::Columns => COLUMN_ROW + 2.0,
        Reorderable::Queue => QUEUE_ROW,
    }
}

/// The row a drag from `from` lands on.
fn landing(s: &App, o: Reorder) -> usize {
    let to = o.from as f32 + (o.dy / pitch(o.list)).round();
    let range = s.reorder_range(o.list);
    (to.max(0.0) as usize).clamp(range.start, range.end.saturating_sub(1).max(range.start))
}

pub fn dragged(s: &App, list: Reorderable, n: usize) -> bool {
    s.reorder.is_some_and(|o| o.list == list && o.from == n && o.dy != 0.0)
}

/// How far row `n` is from its place during a drag: the dragged one follows the pointer, and the
/// ones it passes step aside.
pub fn shifted(s: &App, list: Reorderable, n: usize) -> f32 {
    let Some(o) = s.reorder.filter(|o| o.list == list) else { return 0.0 };
    let to = landing(s, o);
    match n {
        _ if n == o.from => o.dy,
        _ if n > o.from && n <= to => -pitch(list),
        _ if n < o.from && n >= to => pitch(list),
        _ => 0.0,
    }
}

/// Makes `e`, row `n` of `list`, something to drag the row by. Alt with an arrow moves it too.
pub fn grip(e: El, list: Reorderable, n: usize) -> El {
    e.focusable(true)
        .on_drag(move |s: &mut App, d: &mut Drag, _: &mut Tx| match d.phase {
            Phase::Down => {}
            // A few points of slack, so a press that slips isn't a drag.
            Phase::Move => {
                if s.reorder.is_some() || d.dy.abs() > 4.0 {
                    s.reorder = Some(Reorder { list, from: n, dy: d.dy });
                }
            }
            Phase::Up => {
                if let Some(o) = s.reorder.take().filter(|_| !d.cancelled()) {
                    let to = landing(s, o);
                    s.move_row(list, n, to);
                }
            }
        })
        .on_key(move |s: &mut App, ev: &KeyEvent, _: &mut Tx| {
            let to = match ev.key {
                rune::Key::Up if ev.mods.alt => n.checked_sub(1),
                rune::Key::Down if ev.mods.alt => Some(n + 1),
                _ => None,
            };
            let Some(to) = to.filter(|to| s.reorder_range(list).contains(to)) else { return false };
            s.move_row(list, n, to);
            true
        })
}

pub fn handle(key: String, list: Reorderable, n: usize, p: &Palette) -> El {
    let handle = el()
        .key(key)
        .size(GRIP_W, 24.0)
        .radius(3.0)
        .center()
        .hover(p.ui.alpha(0.6))
        .cursor(Cursor::Grab)
        .label("Drag to reorder")
        .help("Drag to reorder, or press Alt with ↑ or ↓")
        .child(icon(&icons::GRIP, 14.0).color(p.tx3));
    grip(handle, list, n)
}
