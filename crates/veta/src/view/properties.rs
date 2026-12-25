//! Properties as an item's page lists them. Every value edits in place: press it, type, Enter. A value that was
//! edited says so, and can go back to what the file says.

use rune::Key;
use rune_kit::{Placement, TextArea, popover};
use veta_core::item::Source;
use veta_core::online::Service;
use veta_core::property::{Origin, Property, PropertyId};

use super::*;
use crate::app::{Cell, Editor, Menu, Target};
use crate::reader::color_of;

const NAME_W: f32 = 132.0;
pub const CELL_H: f32 = 28.0;
/// How much of a note shows at rest, and how tall its field grows before it scrolls.
const NOTE_LINES: usize = 8;
const NOTE_FIELD_LINES: usize = 16;

pub fn properties(s: &App, item: &Item, p: &Palette, kit: &Kit, layer: &mut Vec<El>) -> El {
    let target = Target::Item(item.id);
    let editor = s.editor.as_ref().filter(|e| e.target == target);
    let rows = s.listed(item).into_iter().map(|property| line(item, property, editor, p, kit));
    let rows: Vec<El> = rows.collect();
    col().key("properties").w_full().gap(2.0).children(rows).child(ending(s, target, editor, p, kit, layer))
}

/// Under the rows: a way to add one, what's wrong with what was typed, and the open cell's menu.
pub fn ending(s: &App, target: Target, editor: Option<&Editor>, p: &Palette, kit: &Kit, layer: &mut Vec<El>) -> El {
    layer.extend(editor.filter(|e| e.error.is_none()).and_then(|e| menu(s, e, p, kit)));
    let error = editor
        .and_then(|e| e.error.clone())
        .map(|e| text(e).key("property-error").role("alert").font(SMALL).color(p.red).wrap());
    let add = match editor.map(|e| (&e.cell, e)) {
        Some((Cell::Add, e)) => row().w(260.0).child(field(e, "Property name", kit)),
        Some((Cell::Kind(name), _)) => row()
            .key("new-property")
            .h(CELL_H)
            .gap(8.0)
            .center_y()
            .child(text(name.clone()).font(TITLE).color(p.tx))
            .child(kind_picker(p)),
        _ => row().child(
            menu_row("add-property", &icons::PLUS, "Add property", p)
                .focusable(true)
                .on_press(move |s: &mut App, tx: &mut Tx| open(s, target, Cell::Add, tx)),
        ),
    };
    col().w_full().child(el().pt(4.0).child(add)).children(error)
}

pub fn open(s: &mut App, target: Target, cell: Cell, tx: &mut Tx) {
    s.edit_cell(target, cell);
    tx.focus("property-input", true);
    tx.scroll_into_view("property-input");
}

/// A property's name before its value. Pressing it leads to the property's own page.
pub fn name_of(property: &Property, detail: &str, p: &Palette) -> El {
    let id = property.id.clone();
    let name = text(property.name.clone()).font(BODY).color(p.tx3).pt(5.0).truncate().help(detail.to_owned());
    let name = match property.has_names() || property.origin == Origin::Custom {
        true => name
            .key(format!("name-of-{}", id.as_str()))
            .cursor(Cursor::Pointer)
            .role("link")
            .on_press(move |s: &mut App| s.show_property(&id)),
        false => name,
    };
    el().w(NAME_W).child(name)
}

fn line(item: &Item, property: &Property, editor: Option<&Editor>, p: &Palette, kit: &Kit) -> El {
    let (target, id) = (Target::Item(item.id), property.id.clone());
    let cell = Cell::Value(id.clone());
    let from = match item.source(id.as_str()) {
        Some(Source::Edit) => "Edited here",
        Some(Source::Online) => {
            item.person.as_ref().and_then(|p| Some(p.numbers.first()?.0)).or(Service::of(item.item_type)).map_or(
                "Looked up",
                |s| match s {
                    Service::Tmdb => "From TMDB",
                    Service::MangaUpdates => "From MangaUpdates",
                    Service::OpenLibrary => "From Open Library",
                },
            )
        }
        Some(Source::File) => "From the file",
        Some(Source::Name) => "Guessed from the file's name",
        Some(Source::Parts) if item.is_series() => "From what's in it",
        Some(Source::Parts) if item.person.is_some() => "From what names them",
        Some(Source::Parts) if item.highlight.is_some() => "As it was marked",
        Some(Source::Parts) => "From its series",
        Some(Source::Computed) => "Worked out by Veta",
        _ => "Not set",
    };
    let detail = format!("{} · {from}", property.kind.label());
    // Nobody has a title, and neither do words.
    let own = match item.item_type {
        ItemType::Person => Some("Name"),
        ItemType::Highlight => Some("Text"),
        _ => None,
    };
    let name = match own.filter(|_| id.as_str() == self::id::TITLE) {
        Some(own) => el().w(NAME_W).child(text(own).font(BODY).color(p.tx3).pt(5.0).help(detail)),
        None => name_of(property, &detail, p),
    };
    let value = match editor.filter(|e| e.cell == cell) {
        Some(e) if property.kind == Kind::Notes => note_field(e, &cell, kit),
        Some(e) if property.kind == Kind::List => {
            let has = item.value(id.as_str()).texts();
            let chips = (!has.is_empty()).then(|| chips(item, &id, p));
            col().grow(1.0).gap(4.0).children(chips).child(row().w_full().child(field(e, "Add a value…", kit)))
        }
        Some(e) => row().grow(1.0).child(field(e, property.kind.placeholder(), kit)),
        None if id.as_str() == self::id::COLOR => {
            let highlight = item.id;
            let dots = highlights::colors("color", Some(color_of(item)), p, move |s, c| s.recolor(highlight, c));
            row().h(CELL_H).pl(2.0).center_y().child(dots)
        }
        None => at_rest(item, property, p).on_press(move |s: &mut App, tx: &mut Tx| open(s, target, cell.clone(), tx)),
    };
    // Going back is offered where there's something to go back to, or nothing at all.
    let back = item.edited.contains(&id).then(|| {
        let help = match item.unedited(id.as_str()) {
            Some((_, old)) => {
                let old = property.kind.display(old);
                let cut = old.char_indices().nth(60).map_or(old.clone(), |(at, _)| format!("{}…", &old[..at]));
                format!("Back to “{cut}”")
            }
            None => "Clear".to_owned(),
        };
        let glyph = if item.unedited(id.as_str()).is_some() { &icons::UNDO } else { &rune_kit::glyphs::CLOSE };
        icon_button(format!("reset-{}", id.as_str()), glyph, &help, p)
            .group_opacity(0.35, 1.0)
            .on_press(move |s: &mut App| s.reset_value(target, &id))
    });
    row()
        .key(format!("property-{}", property.id.as_str()))
        .w_full()
        .gap(8.0)
        .items_start()
        .hover_group()
        .child(name)
        .child(value.grow(1.0).shrink().min_w(0.0))
        .child(el().w(24.0).children(back))
}

/// A value that isn't being edited. Pressing it anywhere opens it.
fn at_rest(item: &Item, property: &Property, p: &Palette) -> El {
    let value = item.value(property.id.as_str());
    let content = match (property.kind, value) {
        (_, Value::None) => text("Empty").font(BODY).color(p.tx3.alpha(0.7)),
        (Kind::List, _) => chips(item, &property.id, p),
        (Kind::Notes, Value::Text(note)) => text(note.clone()).font(BODY).color(p.tx).max_lines(NOTE_LINES),
        (kind, value) => text(kind.display(value)).font(BODY).color(p.tx).wrap(),
    };
    let said = if value.is_none() { "empty".to_owned() } else { property.kind.display(value) };
    row()
        .key(format!("value-{}", property.id.as_str()))
        .min_h(CELL_H)
        .px(6.0)
        .py(4.0)
        .center_y()
        .radius(4.0)
        .hover(p.ui.alpha(0.3))
        .cursor(Cursor::Text)
        .role("button")
        .focusable(true)
        .preserve_focus_on_press(true)
        .label(format!("Edit {}: {said}", property.name))
        .child(content.shrink().min_w(0.0))
}

fn chips(item: &Item, id: &PropertyId, p: &Palette) -> El {
    let (fill, ink) = p.list_chip();
    let id_of_menu = id.clone();
    let target = Target::Item(item.id);
    let chip = |(n, value): (usize, &String)| {
        let (id, removed, label) = (id.clone(), value.clone(), format!("Remove {value}"));
        let remove = el()
            .key(format!("remove-{}-{n}", id.as_str()))
            .size(16.0, 16.0)
            .center()
            .radius(3.0)
            .hover(p.selected.alpha(0.25))
            .hover_alone()
            .cursor(Cursor::Pointer)
            .role("button")
            .preserve_focus_on_press(true)
            .label(label.clone())
            .help(label)
            .on_press(move |s: &mut App| s.remove_from_list(target, &id, &removed))
            .child(icon(&rune_kit::glyphs::CLOSE, 9.0).color(ink));
        let (of_menu, in_menu) = (id_of_menu.clone(), value.clone());
        row()
            .on_secondary_press(move |s: &mut App, at, _| {
                s.menu = Some((Menu::Value(of_menu.clone(), in_menu.clone()), at));
            })
            .pl(7.0)
            .pr(3.0)
            .py(1.0)
            .gap(2.0)
            .radius(4.0)
            .center_y()
            .shrink()
            .min_w(0.0)
            .fill(fill)
            .child(match people::names_people(&id_of_menu) {
                true => people::link(text(value.clone()).font(BODY).color(ink).wrap().shrink(), item.id, value),
                false => text(value.clone()).font(BODY).color(ink).wrap().shrink(),
            })
            .child(remove)
    };
    row().gap(4.0).flex_wrap().children(item.value(id.as_str()).texts().iter().enumerate().map(chip))
}

/// The open cell's field. Enter accepts, Escape cancels, and leaving it saves a value.
pub fn field(editor: &Editor, placeholder: &'static str, kit: &Kit) -> El {
    let cell = editor.cell.clone();
    TextInput::new(&editor.input)
        .label(placeholder)
        .placeholder(placeholder)
        .width(None)
        .height(CELL_H)
        .on_edit(App::editor_input)
        .on_change(|s: &mut App, _| {
            if let Some(e) = &mut s.editor {
                (e.highlighted, e.error) = (None, None);
            }
        })
        .on_focus_change(move |s: &mut App, focused, _| {
            if !focused {
                s.leave_cell(&cell);
            }
        })
        .on_key(|s: &mut App, ev, _| {
            if s.editor.as_ref().is_none_or(|e| e.input.preedit().is_some()) {
                return false;
            }
            match ev.key {
                Key::Escape => {
                    s.editor = None;
                    true
                }
                Key::Down => s.highlight(1),
                Key::Up => s.highlight(-1),
                _ => false,
            }
        })
        .on_submit(|s: &mut App, tx| {
            s.accept();
            match s.editor.as_ref().map(|e| &e.cell) {
                Some(Cell::Kind(_)) => tx.focus("kind-picker", true),
                Some(_) => tx.focus("property-input", true),
                None => {}
            }
        })
        .build(kit)
        .key("property-input")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
}

/// A note's field, as tall as what's in it. Enter starts a new line; Escape and leaving it save,
/// so nothing written is lost.
pub fn note_field(editor: &Editor, cell: &Cell, kit: &Kit) -> El {
    let cell = cell.clone();
    TextArea::new(&editor.input)
        .label("Note")
        .placeholder(Kind::Notes.placeholder())
        .width(None)
        .auto_grow(3, NOTE_FIELD_LINES)
        .on_edit(App::editor_input)
        .on_focus_change(move |s: &mut App, focused, _| {
            if !focused {
                s.leave_cell(&cell);
            }
        })
        .on_key(|s: &mut App, ev, _| {
            if s.editor.as_ref().is_none_or(|e| e.input.preedit().is_some()) {
                return false;
            }
            match ev.key {
                Key::Escape => s.close_editor(),
                Key::Enter if ev.mods.ctrl || ev.mods.cmd => s.close_editor(),
                // Rune's own Enter submits, as in a chat, and leaves new lines to Shift+Enter.
                Key::Enter => {
                    let new_line =
                        rune::KeyEvent { key: Key::Enter, mods: rune::Mods { shift: true, ..Default::default() } };
                    s.editor_input().key(&new_line, None);
                }
                _ => return false,
            }
            true
        })
        .build(kit)
        .key("property-input")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
}

/// What a new property holds, chosen before its first value.
fn kind_picker(p: &Palette) -> El {
    row()
        .key("kind-picker")
        .h(CELL_H)
        .px(8.0)
        .radius(4.0)
        .center_y()
        .fill(p.ui.alpha(0.35))
        .role("button")
        .focusable(true)
        .label("Kind of property")
        .on_key(|s: &mut App, ev, tx| {
            match ev.key {
                Key::Down => drop(s.highlight(1)),
                Key::Up => drop(s.highlight(-1)),
                Key::Enter => {
                    s.accept();
                    tx.focus("property-input", true);
                }
                Key::Escape => s.editor = None,
                _ => return false,
            }
            true
        })
        .child(text("What does it hold?").font(BODY).color(p.tx2))
}

/// The suggestions under the open cell.
fn menu(s: &App, editor: &Editor, p: &Palette, kit: &Kit) -> Option<El> {
    let option = |key: String, label: &str, detail: &str, on: bool| {
        row()
            .key(key)
            .w_full()
            .h(30.0)
            .px(8.0)
            .gap(8.0)
            .radius(4.0)
            .center_y()
            .role("option")
            .label(label.to_owned())
            .cursor(Cursor::Pointer)
            .fill(p.selected.alpha(if on { 0.16 } else { 0.0 }))
            .hover(p.ui.alpha(0.5))
            .child(text(label.to_owned()).font(BODY).color(p.tx).truncate().shrink().grow(1.0))
            .child(text(detail.to_owned()).font(SMALL).color(p.tx3))
    };
    let at = editor.highlighted;
    let (rows, anchor): (Vec<El>, _) = match &editor.cell {
        Cell::Value(id) => {
            let choose = |(n, value): (usize, &str)| {
                let (id, chosen) = (id.clone(), value.to_owned());
                option(format!("choice{n}"), value, "", at == Some(n))
                    .on_press(move |s: &mut App| s.set_value(&id, &chosen))
            };
            (s.suggestions().into_iter().enumerate().map(choose).collect(), "property-input")
        }
        Cell::Add => {
            let create = s.new_property_name().map(|name| {
                option("create-property".into(), &format!("Create “{name}”"), "", at.is_none()).on_press(
                    |s: &mut App, tx: &mut Tx| {
                        if let Some(e) = &mut s.editor {
                            e.highlighted = None;
                        }
                        s.accept();
                        tx.focus("kind-picker", true);
                    },
                )
            });
            let target = editor.target;
            let choose = |(n, property): (usize, &Property)| {
                let id = property.id.clone();
                option(format!("add-{}", id.as_str()), &property.name, property.kind.label(), at == Some(n))
                    .on_press(move |s: &mut App, tx: &mut Tx| open(s, target, Cell::Value(id.clone()), tx))
            };
            (create.into_iter().chain(s.addable().into_iter().enumerate().map(choose)).collect(), "property-input")
        }
        Cell::Kind(_) => {
            let choose = |(n, kind): (usize, Kind)| {
                let example = match kind {
                    Kind::Text => "One value",
                    Kind::List => "Several values",
                    Kind::Notes => "Longer writing",
                    other => other.placeholder(),
                };
                option(format!("kind-{}", kind.label()), kind.label(), example, at.unwrap_or(0) == n).on_press(
                    move |s: &mut App, tx: &mut Tx| {
                        s.make_property(kind);
                        tx.focus("property-input", true);
                    },
                )
            };
            (Kind::CUSTOM.into_iter().enumerate().map(choose).collect(), "kind-picker")
        }
    };
    if rows.is_empty() {
        return None;
    }
    // Pressing a suggestion mustn't take the field's focus first, which would close it.
    let list = col().w_full().children(rows);
    let body = col()
        .key("property-menu")
        .preserve_focus_on_press(true)
        .w(270.0)
        .max_h(260.0)
        .min_h(0.0)
        .padding(4.0)
        .child(popover::fit_scroll(list));
    Some(popover::anchored(kit, popover::raised(kit, body, 8.0), anchor, Placement::BottomStart, 4.0))
}
