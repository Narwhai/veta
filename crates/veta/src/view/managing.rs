//! A property's own page: its name and kind, and every value it has, to rename or take away.

use rune::{Key, ScrollSpec};
use veta_core::property::{Origin, Property};
use veta_core::value::text_key;

use super::*;
use crate::app::home::Shelf;

/// More than this are found by searching.
const LISTED: usize = 400;
/// With fewer there's nothing to search.
const SEARCHED: usize = 12;
const ROW: f32 = 34.0;

pub fn page(s: &App, property: &Property, p: &Palette, kit: &Kit) -> El {
    let is_own = property.origin == Origin::Custom;
    let title = match s.naming.as_ref().filter(|(id, _)| *id == property.id) {
        Some((_, edit)) => {
            let field =
                name_field(edit, "Property name", kit, |s| s.naming_input(), App::finish_naming, |s| s.naming = None);
            row().child(field.key("property-name").max_w(320.0))
        }
        None => {
            let (id, name) = (property.id.clone(), property.name.clone());
            let rename =
                icon_button("rename-property", &icons::EDIT, "Rename", p).on_press(move |s: &mut App, tx: &mut Tx| {
                    s.naming = Some((id.clone(), crate::app::selected_text(&name)));
                    tx.focus("property-name", true);
                });
            row()
                .gap(8.0)
                .center_y()
                .child(text(property.name.clone()).key("managed-title").font(PAGE_TITLE).color(p.tx).truncate())
                .children(is_own.then_some(rename))
        }
    };
    let used = s.views.iter().filter(|v| v.uses(&property.id)).map(|v| v.name.clone()).collect::<Vec<_>>();
    let having = s.library.items().iter().filter(|i| !i.value(property.id.as_str()).is_none()).count();
    let on = if having == 1 { "On 1 item".to_owned() } else { format!("On {having} items") };
    let whose = if is_own { "Yours" } else { "One of Veta's own" };
    let views = (!used.is_empty()).then(|| format!("Used by {}", used.join(", ")));
    let about = [Some(whose.to_owned()), Some(on), views].into_iter().flatten().collect::<Vec<_>>().join("  ·  ");

    let mut body = col()
        .key("managed-body")
        .w_full()
        .max_w(780.0)
        .px(28.0)
        .pt(10.0)
        .pb(40.0)
        .gap(18.0)
        .child(back_button(s, p))
        .child(col().w_full().gap(4.0).child(title).child(text(about).font(BODY).color(p.tx3).wrap()));
    if is_own {
        body = body.child(kinds(s, property, p));
    }
    if property.has_names() {
        body = body.child(values(s, property, p, kit));
    }
    if is_own {
        let id = property.id.clone();
        let delete = button("delete-property", &icons::TRASH, "Delete property", false, p)
            .on_press(move |s: &mut App| s.delete_property(&id));
        body = body.child(
            col()
                .items_start()
                .gap(6.0)
                .child(delete)
                .child(hint("It can be deleted once nothing has it and no view uses it.", p).px(0.0)),
        );
    }
    col().key("managed-page").w_full().h_full().scroll(ScrollSpec { stick_bottom: false }).child(body)
}

/// The kinds it could be, and what the one just pressed would do.
fn kinds(s: &App, property: &Property, p: &Palette) -> El {
    let asked = s.manager.kind.as_ref();
    let current = asked.map_or(property.kind, |(kind, _)| *kind);
    let id = property.id.clone();
    let options = Kind::CUSTOM.map(|k| (k.label(), k.label(), None));
    let choose = segments("kind", &options, current.label(), p, move |s: &mut App, label| {
        if let Some(kind) = Kind::CUSTOM.into_iter().find(|k| k.label() == label) {
            s.choose_kind(&id, kind);
        }
    });
    let section =
        col().w_full().gap(8.0).items_start().child(text("What it holds").font(GROUP).color(p.tx)).child(choose);
    let Some((kind, plan)) = asked else { return section };
    let quoted = |v: &str| {
        let cut = v.char_indices().nth(50).map_or(v.to_owned(), |(at, _)| format!("{}…", &v[..at]));
        format!("“{cut}”")
    };
    let mut lines: Vec<String> = Vec::new();
    if plan.same > 0 {
        lines.push(match plan.same {
            1 => "1 item keeps its value.".to_owned(),
            n => format!("{n} items keep their value."),
        });
    }
    for (from, to) in plan.changed.iter().take(4) {
        let to = to.iter().map(|v| quoted(v)).collect::<Vec<_>>();
        let to = match &to[..] {
            [all @ .., last] if !all.is_empty() => format!("{} and {last}", all.join(", ")),
            to => to.join(""),
        };
        lines.push(format!("{} becomes {to}.", quoted(from)));
    }
    if plan.changed.len() > 4 {
        lines.push(format!("So do {} others like that.", plan.changed.len() - 4));
    }
    if !plan.hidden.is_empty() {
        let some = plan.hidden.iter().take(5).map(|v| quoted(v)).collect::<Vec<_>>().join(", ");
        let more = plan.hidden.len().saturating_sub(5);
        let more = if more > 0 { format!(" and {more} more") } else { String::new() };
        let what = match kind {
            Kind::Date => "a date",
            Kind::Number => "a number",
            Kind::Time => "a time",
            Kind::DateTime => "a date and time",
            _ => "short enough",
        };
        lines.push(format!("Hidden, since it isn't {what}: {some}{more}. It's back if you change the kind back."));
    }
    let id = property.id.clone();
    let go = button("change-kind", &icons::EDIT, &format!("Change to {}", kind.label()), true, p)
        .on_press(move |s: &mut App| s.change_kind(&id));
    let cancel = films::quiet("keep-kind", "Cancel", p).on_press(|s: &mut App| s.manager.kind = None);
    section.child(
        col()
            .key("kind-plan")
            .w_full()
            .padding(12.0)
            .gap(6.0)
            .radius(6.0)
            .fill(p.ui.alpha(0.2))
            .children(lines.into_iter().map(|line| text(line).font(BODY).color(p.tx2).wrap()))
            .child(row().pt(4.0).gap(6.0).center_y().child(go).child(cancel)),
    )
}

fn values(s: &App, property: &Property, p: &Palette, kit: &Kit) -> El {
    let found = s.managed_values(&property.id);
    let is_searching = !s.manager.search.text.trim().is_empty();
    let count = if found.len() == 1 { "1 value".to_owned() } else { format!("{} values", found.len()) };
    let head = row()
        .w_full()
        .gap(10.0)
        .center_y()
        .child(text(count).key("value-count").font(GROUP).color(p.tx))
        .child(el().grow(1.0));
    let mut section = col().w_full().gap(8.0);
    if found.len() > SEARCHED || is_searching {
        let search = TextInput::new(&s.manager.search)
            .label("Search values")
            .placeholder("Search values")
            .leading_icon(&rune_kit::glyphs::SEARCH)
            .width(Some(200.0))
            .on_edit(|s: &mut App| &mut s.manager.search)
            .build(kit)
            .key("value-search");
        let order = [("name", "A–Z", None), ("use", "Most used", None)];
        let current = if s.manager.by_use { "use" } else { "name" };
        let order = segments("value-order", &order, current, p, |s: &mut App, v| s.manager.by_use = v == "use");
        section = section.child(head.child(order).child(search));
    } else {
        section = section.child(head);
    }
    if found.is_empty() {
        let said = if is_searching { "Nothing by that name." } else { "Nothing has a value yet." };
        return section.child(text(said).font(BODY).color(p.tx3));
    }
    let more = found.len().saturating_sub(LISTED);
    let rows =
        found.iter().take(LISTED).enumerate().map(|(n, (value, count))| line(s, property, n, value, *count, p, kit));
    section
        .child(col().w_full().gap(1.0).children(rows.collect::<Vec<_>>()))
        .children((more > 0).then(|| hint(&format!("And {more} more. Search to find them."), p)))
}

fn line(s: &App, property: &Property, n: usize, value: &str, count: usize, p: &Palette, kit: &Kit) -> El {
    let id = &property.id;
    let line = row()
        .key(format!("managed-{n}"))
        .w_full()
        .h(ROW)
        .px(10.0)
        .gap(6.0)
        .center_y()
        .radius(4.0)
        .fill(p.ui.alpha(if n.is_multiple_of(2) { 0.14 } else { 0.0 }));
    if let Some((_, edit)) = s.manager.renaming.as_ref().filter(|(from, _)| from == value) {
        // Two names for one thing are why most people come here, so say when they'd join.
        let typed = text_key(&edit.text);
        let joined = s.library.values(id).into_iter().find(|(v, _)| text_key(v) == typed && typed != text_key(value));
        let said = joined.map(|(name, n)| format!("Joins “{name}”, on {n}"));
        let field = TextInput::new(edit)
            .label("New name")
            .width(None)
            .height(26.0)
            .on_edit(App::value_input)
            .on_submit(|s: &mut App, _| s.finish_renaming_value())
            .on_key(|s: &mut App, ev, _| {
                let is_escape = ev.key == Key::Escape;
                if is_escape {
                    s.manager.renaming = None;
                }
                is_escape
            })
            .build(kit)
            .key("value-name")
            .grow(1.0)
            .shrink()
            .min_w(0.0);
        return line
            .child(field)
            .children(said.map(|t| text(t).key("value-joins").font(SMALL).color(p.accent)))
            .child(films::quiet("value-rename", "Rename", p).on_press(|s: &mut App| s.finish_renaming_value()))
            .child(films::quiet("value-cancel", "Cancel", p).on_press(|s: &mut App| s.manager.renaming = None));
    }
    let shelf = Shelf::Value(id.clone(), value.to_owned());
    let (renamed, of_remove, removed) = (value.to_owned(), id.clone(), value.to_owned());
    let on = if count == 1 { "1 item".to_owned() } else { format!("{count} items") };
    let name = text(value.to_owned())
        .key(format!("managed-value-{n}"))
        .font(BODY)
        .color(p.tx)
        .cursor(Cursor::Pointer)
        .role("link")
        .focusable(true)
        .help(format!("Everything with “{value}”"))
        .on_press(move |s: &mut App| match &shelf {
            Shelf::Value(property, name) if people::names_people(property) => s.show_anyone(name),
            shelf => s.show_shelf(shelf.clone()),
        })
        .truncate()
        .shrink();
    line.hover_group()
        .child(name)
        .child(el().grow(1.0))
        .child(text(on).font(NUM).color(p.tx3))
        .child(
            icon_button(format!("rename-value-{n}"), &icons::EDIT, "Rename everywhere", p)
                .group_opacity(0.35, 1.0)
                .on_press(move |s: &mut App, tx: &mut Tx| s.start_renaming_value(&renamed, tx)),
        )
        .child(
            icon_button(format!("remove-value-{n}"), &icons::TRASH, "Take off everything that has it", p)
                .group_opacity(0.35, 1.0)
                .on_press(move |s: &mut App| s.remove_value(&of_remove, &removed)),
        )
}
