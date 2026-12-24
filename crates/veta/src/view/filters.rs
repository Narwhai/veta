//! The filter builder: a group's rule, its conditions (property, operator, value), and groups
//! within it.

use rune::TextEdit;
use veta_core::query::{Condition, Conjunction, Group, Node, Operator};

use super::toolbar::{property_select, select};
use super::*;

/// Groups stop nesting here, which keeps the popover readable.
const MAX_DEPTH: usize = 2;

pub fn body(s: &App, p: &Palette, kit: &Kit, above: &mut Vec<El>) -> El {
    let filter = &s.view().filter;
    let empty = filter.children.is_empty().then(|| hint("No filters, so everything of the chosen types shows.", p));
    col().w(570.0).padding(8.0).gap(6.0).children(empty).child(group(s, p, kit, above, filter, &[]))
}

/// Adds a first condition, on what the view's items are most often told apart by.
pub fn start_filter(s: &mut App) {
    add(s, &[], false);
}

/// Adds a condition to the group at `path`, in a group of its own if asked.
fn add(s: &mut App, path: &[usize], grouped: bool) {
    let genre = s.library.catalog().find(id::GENRE).map(Condition::new);
    let Some(condition) = genre.map(Node::Condition) else { return };
    let node = match grouped {
        true => Node::Group(Group { conjunction: Conjunction::Or, children: vec![condition] }),
        false => condition,
    };
    s.edit_view(|v| {
        if let Some(group) = v.filter.group_mut(path) {
            group.children.push(node);
        }
    });
}

fn remove(s: &mut App, path: &[usize]) {
    s.edit_view(|v| drop(v.filter.remove(path)));
    // The paths after it have moved, so its fields would show their neighbours' text.
    s.filter_edits.clear();
}

/// `-0-2` for the path [0, 2], empty for the outermost group.
fn suffix(path: &[usize]) -> String {
    path.iter().map(|n| format!("-{n}")).collect()
}

fn group(s: &App, p: &Palette, kit: &Kit, above: &mut Vec<El>, group: &Group, path: &[usize]) -> El {
    let at = suffix(path);
    let labels = Conjunction::ALL.map(Conjunction::label);
    let own = path.to_vec();
    let rule =
        select(s, kit, above, format!("rule{at}"), &labels, group.conjunction.label(), 240.0, move |s, label| {
            let Some(chosen) = Conjunction::from_label(label) else { return };
            s.edit_view(|v| {
                if let Some(group) = v.filter.group_mut(&own) {
                    group.conjunction = chosen;
                }
            });
        });
    let own = path.to_vec();
    let trash = (!path.is_empty()).then(|| {
        icon_button(format!("remove-group{at}"), &icons::TRASH, "Remove group", p)
            .on_press(move |s: &mut App| remove(s, &own))
    });
    let head = row().gap(6.0).center_y().child(rule).child(el().grow(1.0)).children(trash);
    let rows = group.children.iter().enumerate().map(|(n, node)| {
        let path = [path, &[n]].concat();
        match node {
            Node::Condition(c) => condition(s, p, kit, above, c, &path),
            Node::Group(g) => self::group(s, p, kit, above, g, &path),
        }
    });
    let rows: Vec<El> = rows.collect();
    let (own, nested) = (path.to_vec(), path.to_vec());
    let mut actions = row().gap(4.0).child(
        menu_row(format!("add-filter{at}"), &icons::PLUS, "Add filter", p)
            .on_press(move |s: &mut App| add(s, &own, false)),
    );
    if path.len() < MAX_DEPTH {
        let add_group = menu_row(format!("add-group{at}"), &icons::GROUP, "Add group", p);
        actions = actions.child(add_group.on_press(move |s: &mut App| add(s, &nested, true)));
    }
    let content = col()
        .key(format!("group{at}"))
        .w_full()
        .gap(6.0)
        .child(head)
        .child(col().gap(4.0).children(rows))
        .child(actions);
    if path.is_empty() {
        content
    } else {
        content.padding(8.0).radius(5.0).fill(p.ui.alpha(0.18)).border(1.0, p.ui.alpha(0.6))
    }
}

fn condition(s: &App, p: &Palette, kit: &Kit, above: &mut Vec<El>, c: &Condition, path: &[usize]) -> El {
    let at = suffix(path);
    let own = path.to_vec();
    let property = property_select(
        s,
        kit,
        above,
        format!("property{at}"),
        &c.property,
        |_| true,
        move |s, id| {
            let Some(chosen) = s.library.catalog().get(&id).cloned() else { return };
            change(s, &own, |c| c.set_property(&chosen));
        },
    );
    let known = s.library.catalog().get(&c.property);
    let kind = known.map_or(Kind::Text, |p| p.kind);
    let labels: Vec<&str> = Operator::for_kind(kind).iter().map(|o| o.label(kind)).collect();
    let own = path.to_vec();
    let operator = select(s, kit, above, format!("operator{at}"), &labels, c.op.label(kind), 136.0, move |s, label| {
        if let Some(op) = Operator::from_label(kind, label) {
            change(s, &own, |c| c.op = op);
        }
    });
    let value = if c.op.takes_value() { value_field(s, kit, c, path, kind) } else { el().grow(1.0) };
    let own = path.to_vec();
    let trash = icon_button(format!("remove{at}"), &icons::TRASH, "Remove filter", p)
        .on_press(move |s: &mut App| remove(s, &own));
    row()
        .key(format!("condition{at}"))
        .h(32.0)
        .gap(6.0)
        .center_y()
        .child(property)
        .child(operator)
        .child(value)
        .child(trash)
}

/// Changes the condition at `path`.
fn change(s: &mut App, path: &[usize], change: impl FnOnce(&mut Condition)) {
    s.edit_view(|v| {
        if let Some(Node::Condition(c)) = v.filter.node_mut(path) {
            change(c);
        }
    });
}

fn value_field(s: &App, kit: &Kit, c: &Condition, path: &[usize], kind: Kind) -> El {
    let edit = s.filter_edits.get(path).cloned().unwrap_or_else(|| TextEdit::new(c.value.clone()));
    let (of_edit, of_change, start) = (path.to_vec(), path.to_vec(), c.value.clone());
    TextInput::new(&edit)
        .placeholder(kind.placeholder())
        .label("Value")
        .width(None)
        .invalid(c.is_invalid(s.library.catalog()))
        .on_edit(move |s: &mut App| {
            s.filter_edits.entry(of_edit.clone()).or_insert_with(|| TextEdit::new(start.clone()))
        })
        .on_change(move |s: &mut App, _| {
            let Some(typed) = s.filter_edits.get(&of_change).map(|e| e.text.clone()) else { return };
            change(s, &of_change, |c| c.value = typed);
        })
        .build(kit)
        .key(format!("value{}", suffix(path)))
        .grow(1.0)
        .shrink()
}
