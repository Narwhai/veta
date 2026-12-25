//! Right-click menus: of an item or everything picked, a view, a column, a group and a value.

use rune_kit::{MenuItem, context_menu};
use veta_core::has_status;
use veta_core::property::Origin;
use veta_core::query::{Direction, Sort};

use super::*;
use crate::app::Menu;
use crate::app::home::{FINISHED, IN_PROGRESS, Shelf};
use crate::player::audio::can_play;

pub fn menu(s: &App, kit: &Kit, layer: &mut Vec<El>) {
    let Some((menu, at)) = s.menu.clone() else { return };
    let built = context_menu("menu", el().size(0.0, 0.0), Some(at)).on_close(|s: &mut App| s.menu = None);
    /// Closes the menu, then does what was chosen.
    fn item(label: &str, act: impl Fn(&mut App, &mut Tx) + 'static) -> MenuItem {
        MenuItem::new(label.to_owned()).on_select_tx(move |s: &mut App, tx: &mut Tx| {
            s.menu = None;
            act(s, tx);
        })
    }
    let built = match menu {
        Menu::Item(id) if s.picked.contains(&id) && s.picked.len() > 1 && highlights::is_one(s, id) => built
            .group_label(format!("{} picked", s.picked.len()))
            .item(item("Edit properties…", |s, _| s.show_picked()))
            .separator()
            .item(item("Remove them", |s, _| {
                let picked: Vec<_> = s.picked.iter().copied().collect();
                s.remove_highlights(&picked);
            }))
            .separator()
            .item(item("Leave this one out", move |s, _| s.toggle_pick(id)))
            .item(item("Pick none", |s, _| s.stop_picking())),
        Menu::Item(id) if highlights::is_one(s, id) => {
            let Some(found) = s.library.item(id) else { return };
            let words = found.title().to_owned();
            let label: String = words.chars().take(40).collect();
            built
                .group_label(if label.len() < words.len() { format!("{label}…") } else { label })
                .item(item("Read it in the book", move |s, _| s.read_at(id)))
                .item(item("Copy", move |_, tx| tx.copy(words.clone())))
                .separator()
                .item(item("Open its page", move |s, _| s.show_item(id)))
                .item(item("Pick", move |s, _| s.toggle_pick(id)).disabled(s.picked.contains(&id)))
                .separator()
                .item(item("Remove", move |s, _| s.remove_highlights(&[id])))
        }
        Menu::Item(id) if s.picked.contains(&id) && s.picked.len() > 1 => {
            let status = |status: &'static str, word: &str| {
                item(&format!("Mark as {word}"), move |s, _| {
                    let picked: Vec<_> = s.picked.iter().copied().collect();
                    s.set_status(&picked, Some(status));
                })
            };
            built
                .group_label(format!("{} picked", s.picked.len()))
                .item(item("Edit properties…", |s, _| s.show_picked()))
                .separator()
                .item(status(IN_PROGRESS, "in progress"))
                .item(status(FINISHED, "finished"))
                .separator()
                .item(item("Leave this one out", move |s, _| s.toggle_pick(id)))
                .item(item("Pick none", |s, _| s.stop_picking()))
        }
        Menu::Item(id) if s.library.item(id).is_some_and(|i| i.person.is_some()) => {
            let Some(found) = s.library.item(id) else { return };
            built
                .group_label(found.title().to_owned())
                .item(item("Open their page", move |s, _| s.show_item(id)))
                .item(item("Pick", move |s, _| s.toggle_pick(id)).disabled(s.picked.contains(&id)))
        }
        Menu::Item(id) => {
            let Some(found) = s.library.item(id) else { return };
            let gone = !s.library.is_available(found);
            let status = |status: &'static str, word: &str| {
                let is_on = has_status(found, status);
                let label = if is_on { format!("Not {word}") } else { format!("Mark as {word}") };
                item(&label, move |s, _| s.set_status(&[id], (!is_on).then_some(status)))
            };
            let plays = s.plays(found);
            let word = match () {
                _ if s.readable(found).is_some() => "Read",
                _ if !plays => "Open",
                _ if s.is_playing(id) => "Pause",
                _ => "Play",
            };
            let mut built =
                built.group_label(found.title().to_owned()).item(item(word, move |s, _| s.open(id)).disabled(gone));
            if plays {
                built = built
                    .item(item("Play next", move |s, _| s.queue_up(id, None, true)))
                    .item(item("Play after", move |s, _| s.queue_up(id, None, false)));
            }
            if found.place.is_some() {
                let word = if plays { "Play from the start" } else { "Read from the start" };
                built = built.item(item(word, move |s, _| if plays { s.play_again(id) } else { s.read_again(id) }));
            }
            if found.item_type == ItemType::Album && s.peri.is_some() {
                built = built.item(item("Open in Peri", move |s, _| s.open_in_peri(id)).disabled(gone));
            }
            built
                .item(item("Show in folder", move |s, _| s.reveal(id)))
                .separator()
                .item(status(IN_PROGRESS, "in progress"))
                .item(status(FINISHED, "finished"))
                .item(
                    item("Forget when it was opened", move |s, _| s.forget_openings(id))
                        .disabled(found.opened.is_none()),
                )
                .separator()
                .item(item("Edit properties", move |s, _| s.show_item(id)))
                .item(item("Pick", move |s, _| s.toggle_pick(id)).disabled(s.picked.contains(&id)))
        }
        Menu::View(id) => {
            let Some(view) = s.views.iter().find(|v| v.id == id) else { return };
            let copy = view.clone();
            built
                .group_label(view.name.clone())
                .item(item("Rename", move |s, _| s.start_renaming(id)))
                .item(item("Duplicate", move |s, tx| {
                    let name = s.free_name(&format!("{} copy", copy.name));
                    s.add_view(copy.duplicate(name), tx);
                }))
                .separator()
                .item(item("Delete", move |s, tx| s.delete_view(id, tx)).disabled(s.views.len() < 2))
        }
        Menu::Column(id) => {
            let Some(property) = s.library.catalog().get(&id) else { return };
            let sort = |direction: Direction| {
                let id = id.clone();
                move |s: &mut App, _: &mut Tx| {
                    let sort = Sort { property: id.clone(), direction };
                    s.edit_view(|v| v.sorts = vec![sort]);
                }
            };
            let (widened, hidden, managed) = (id.clone(), id.clone(), id.clone());
            let is_managed = property.has_names() || property.origin == Origin::Custom;
            built
                .group_label(property.name.clone())
                .item(item("Sort up", sort(Direction::Asc)))
                .item(item("Sort down", sort(Direction::Desc)))
                .separator()
                .item(
                    item("Reset width", move |s, _| s.edit_view(|v| _ = v.widths.remove(&widened)))
                        .disabled(!s.view().widths.contains_key(&id)),
                )
                .item(
                    item("Hide", move |s, _| s.edit_view(|v| v.columns.retain(|c| *c != hidden)))
                        .disabled(id.as_str() == self::id::TITLE),
                )
                .separator()
                .item(item("Values and kind…", move |s, _| s.show_property(&managed)).disabled(!is_managed))
        }
        Menu::Section(n) => {
            let Some(section) = s.shown.sections.get(n) else { return };
            let count = section.items.len();
            let built = built
                .group_label(section.title.clone())
                .item(item(&format!("Pick these {count}"), move |s, _| s.pick_section(n)).disabled(count == 0));
            let grouped = s.view().group_by.as_ref().and_then(|g| s.library.catalog().get(&g.property));
            let name = section.value.texts().first().cloned();
            match grouped.filter(|p| p.has_names()).zip(name) {
                Some((property, name)) => {
                    let id = property.id.clone();
                    built.separator().item(item("Rename everywhere…", move |s, tx| s.rename_from(&id, &name, tx)))
                }
                None => built,
            }
        }
        Menu::Work { person, item: id } => {
            let (Some(found), Some(who)) = (s.library.item(id), s.library.item(person)) else { return };
            built
                .group_label(found.title().to_owned())
                .item(item("Open its page", move |s, _| s.show_item(id)))
                .item(item("Show in folder", move |s, _| s.reveal(id)))
                .separator()
                .item(item(&format!("Not this {}", who.title()), move |s, _| s.set_apart(person, id)))
        }
        Menu::Song(id, file) => {
            let Some((_, found)) = s.library.file(file) else { return };
            let title = found.track.as_ref().map(|t| t.title.clone()).unwrap_or_default();
            let path = found.path.clone();
            let plays = can_play(&path);
            built
                .group_label(title)
                .item(item("Play next", move |s, _| s.queue_up(id, Some(file), true)).disabled(!plays))
                .item(item("Play after", move |s, _| s.queue_up(id, Some(file), false)).disabled(!plays))
                .separator()
                .item(item("Show in folder", move |s, _| s.reveal_file(&path)))
        }
        Menu::Value(id, value) => {
            let Some(property) = s.library.catalog().get(&id) else { return };
            let shelf = Shelf::Value(id.clone(), value.clone());
            let named = value.clone();
            built
                .group_label(value)
                .item(item("Show everything with it", move |s, _| s.show_shelf(shelf.clone())))
                .item(
                    item("Rename everywhere…", move |s, tx| s.rename_from(&id, &named, tx))
                        .disabled(!property.has_names()),
                )
        }
    };
    built.build(kit, layer);
}
