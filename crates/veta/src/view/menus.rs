//! Right-click menus: an item's, a view's and a column's.

use rune_kit::{MenuItem, context_menu};
use veta_core::has_status;
use veta_core::query::{Direction, Sort};

use super::*;
use crate::app::Menu;
use crate::app::home::{FINISHED, IN_PROGRESS};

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
        Menu::Item(id) => {
            let Some(found) = s.library.item(id) else { return };
            let gone = !s.library.is_available(found);
            let status = |status: &'static str, word: &str| {
                let is_on = has_status(found, status);
                let label = if is_on { format!("Not {word}") } else { format!("Mark as {word}") };
                item(&label, move |s, _| s.set_status(&[id], (!is_on).then_some(status)))
            };
            built
                .group_label(found.title().to_owned())
                .item(item("Open", move |s, _| s.open(id)).disabled(gone))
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
            let (widened, hidden) = (id.clone(), id.clone());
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
        }
    };
    built.build(kit, layer);
}
