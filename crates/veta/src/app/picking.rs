//! Picking several items, and changing a property on all of them. It works as Peri's albums do:
//! Ctrl-press or the box on a card starts it, and from then on a press picks instead of opening.

use std::collections::HashMap;
use std::time::Instant;

use veta_core::item::ItemId;
use veta_core::property::{ItemType, Origin, Property, PropertyId, id};
use veta_core::value::{Kind, Value, text_key};
use veta_core::{Before, Change};

use super::{App, Cell, Notice, Page, Target, Undo};

/// Offered before anything has a value, as on an item's page.
const ALWAYS: [&str; 2] = [id::STATUS, id::RATING];

/// What the picked items have for one property.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shared {
    /// Each value with how many have it, the most common first. A list's are apart.
    pub values: Vec<(Value, usize)>,
    /// How many have none.
    pub empty: usize,
    /// How many have one that was typed.
    pub edited: usize,
}

impl Shared {
    /// The value, when all of them have the same.
    pub fn common(&self) -> Option<&Value> {
        match &self.values[..] {
            [(value, _)] if self.empty == 0 => Some(value),
            _ => None,
        }
    }

    /// The names that all of them have.
    pub fn on_all(&self, count: usize) -> Vec<&str> {
        let on_all = self.values.iter().filter(|(_, n)| *n == count);
        on_all.flat_map(|(v, _)| v.texts()).map(String::as_str).collect()
    }
}

impl App {
    pub fn is_picking(&self) -> bool {
        !self.picked.is_empty()
    }

    pub fn toggle_pick(&mut self, id: ItemId) {
        if !self.picked.remove(&id) {
            self.picked.insert(id);
        }
        self.pick_anchor = Some(id);
        self.selected = Some(id);
        self.picks_changed();
    }

    /// Picks everything from the last one pressed to this one, as the view lists them.
    pub fn pick_to(&mut self, id: ItemId) {
        let listed: Vec<ItemId> =
            self.rows.iter().flat_map(|r| self.in_row(*r)).map(|i| self.library.items()[i].id).collect();
        let place = |id: ItemId| listed.iter().position(|i| *i == id);
        let from = self.pick_anchor.or(self.selected).and_then(place);
        let (Some(from), Some(to)) = (from, place(id)) else { return self.toggle_pick(id) };
        self.picked.extend(&listed[from.min(to)..=from.max(to)]);
        self.picks_changed();
    }

    /// Picks everything the view shows, folded groups included.
    pub fn pick_all(&mut self) {
        let items = self.library.items();
        self.picked.extend(self.shown.order.iter().map(|&i| items[i].id));
        self.picks_changed();
    }

    /// Picks a group of the view.
    pub fn pick_section(&mut self, section: usize) {
        let items = self.library.items();
        self.picked.extend(self.shown.sections[section].items.iter().map(|&i| items[i].id));
        self.picks_changed();
    }

    pub fn stop_picking(&mut self) {
        self.picked.clear();
        self.pick_anchor = None;
        self.picks_changed();
    }

    /// How many are picked that the view doesn't show, since a search or another view hides them.
    pub fn picked_elsewhere(&self) -> usize {
        let items = self.library.items();
        self.picked.len() - self.shown.order.iter().filter(|&&i| self.picked.contains(&items[i].id)).count()
    }

    /// The page for changing what's picked.
    pub fn show_picked(&mut self) {
        if self.is_picking() {
            self.unfolded.clear();
            self.go_to(Page::Picked);
            self.picks_changed();
        }
    }

    /// Takes one out, on their page.
    pub fn leave_out(&mut self, id: ItemId) {
        self.close_editor();
        self.picked.remove(&id);
        self.picks_changed();
    }

    /// Works out again what they have in common, which only their page needs.
    pub(super) fn picks_changed(&mut self) {
        let library = &self.library;
        self.picked.retain(|id| library.item(*id).is_some());
        if self.page != Page::Picked {
            return self.shared.clear();
        }
        if self.picked.is_empty() {
            self.page = self.history.pop().unwrap_or(Page::View);
            self.editor = None;
            return self.shared.clear();
        }
        let types = self.picked_types();
        let fits =
            |p: &&Property| p.origin != Origin::Computed && !p.is_own() && types.iter().all(|t| p.applies_to(*t));
        self.shared = self.library.catalog().iter().filter(fits).map(|p| (p.id.clone(), self.share(p))).collect();
    }

    fn share(&self, property: &Property) -> Shared {
        let mut shared = Shared::default();
        let mut places: HashMap<String, usize> = HashMap::new();
        for item in self.picked.iter().filter_map(|id| self.library.item(*id)) {
            shared.edited += usize::from(item.edited.contains(&property.id));
            let values = match item.value(property.id.as_str()) {
                Value::None => {
                    shared.empty += 1;
                    continue;
                }
                Value::List(values) => values.iter().cloned().map(Value::Text).collect(),
                value => vec![value.clone()],
            };
            for value in values {
                let at = *places.entry(text_key(&property.kind.display(&value))).or_insert_with(|| {
                    shared.values.push((value, 0));
                    shared.values.len() - 1
                });
                shared.values[at].1 += 1;
            }
        }
        shared.values.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
        shared
    }

    /// What the picked items have for a property, on their page.
    pub fn shared(&self, id: &PropertyId) -> Option<&Shared> {
        self.shared.iter().find(|(p, _)| p == id).map(|(_, shared)| shared)
    }

    /// The types that are picked, once each.
    pub fn picked_types(&self) -> Vec<ItemType> {
        let mut types: Vec<ItemType> =
            self.picked.iter().filter_map(|id| self.library.item(*id)).map(|i| i.item_type).collect();
        types.sort();
        types.dedup();
        types
    }

    /// The properties their page lists: what any of them has, and what's always offered.
    pub fn listed_on_picked(&self) -> Vec<&Property> {
        let open = self.editor.as_ref().filter(|e| e.target == Target::Picked).map(|e| &e.cell);
        let is_listed = |(id, shared): &&(PropertyId, Shared)| {
            let has = !shared.values.is_empty() || shared.edited > 0 || ALWAYS.contains(&id.as_str());
            has || open == Some(&Cell::Value(id.clone()))
        };
        self.shared.iter().filter(is_listed).filter_map(|(id, _)| self.library.catalog().get(id)).collect()
    }

    /// Changes a property on everything picked, and offers to undo it.
    pub(super) fn change_picked(&mut self, id: &PropertyId, change: Change) -> veta_core::Result<()> {
        let items: Vec<ItemId> = self.picked.iter().copied().collect();
        let before = match change {
            // A series is as far along as what's in it.
            Change::Set([status]) if id.as_str() == self::id::STATUS => self.change_status(&items, Some(status))?,
            _ => vec![self.library.change(&items, id, change)?],
        };
        self.say_changed(id, change, before);
        Ok(())
    }

    /// Says what was done to several items, with a way back.
    pub(super) fn say_changed(&mut self, id: &PropertyId, change: Change, before: Vec<Before>) {
        let count: usize = before.iter().map(|b| b.items).sum();
        let Some(property) = self.library.catalog().get(id).filter(|_| count > 0) else { return };
        let name = &property.name;
        let on = if count == 1 { "1 item".to_owned() } else { format!("{count} items") };
        let text = match change {
            Change::Set([]) => format!("Emptied {name} on {on}."),
            Change::Set(_) if property.kind == Kind::Notes => format!("Set {name} on {on}."),
            Change::Set(values) => format!("Set {name} to “{}” on {on}.", values.join(", ")),
            Change::Add(value) => format!("Added “{value}” to {on}."),
            Change::Remove(value) => format!("Took “{value}” off {on}."),
            Change::Reset => format!("{name} is what the files say again on {on}."),
        };
        self.offer_undo(text, before);
    }

    pub(super) fn offer_undo(&mut self, text: String, before: Vec<Before>) {
        self.notice = Some(Notice { text, undo: Some(Undo::Change(before)), since: Instant::now() });
    }
}
