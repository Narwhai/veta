//! Editing properties, one cell at a time: an item's on its page, or those of everything picked.

use rune::TextEdit;
use veta_core::Change;
use veta_core::item::{Item, ItemId};
use veta_core::property::{Origin, Property, PropertyId, id};
use veta_core::value::{Kind, Value, text_key};

use super::{App, selected_text};

/// Offered on every item before they have a value: they're why someone keeps a library.
const ALWAYS: [&str; 4] = [id::STATUS, id::RATING, id::NOTE, id::COLOR];
/// How many suggestions show at once.
const SUGGESTED: usize = 8;

/// Whose properties are being edited.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Item(ItemId),
    /// Everything that's picked.
    Picked,
}

/// The cell that's open.
#[derive(Clone, Debug, PartialEq)]
pub enum Cell {
    Value(PropertyId),
    /// Choosing a property to add, or naming a new one.
    Add,
    /// Choosing the kind of a new property with this name.
    Kind(String),
}

pub struct Editor {
    pub target: Target,
    pub cell: Cell,
    pub input: TextEdit,
    /// The suggestion the arrow keys are on.
    pub highlighted: Option<usize>,
    pub error: Option<String>,
    choices: Vec<String>,
}

impl Editor {
    /// What's typed, unless it's the value the cell opened with.
    fn typed(&self) -> &str {
        if self.input.anchor == self.input.focus { self.input.text.trim() } else { "" }
    }
}

impl App {
    /// The open cell's text. Never fails: a field can outlive the editor by one event.
    pub fn editor_input(&mut self) -> &mut TextEdit {
        match &mut self.editor {
            Some(e) => &mut e.input,
            None => &mut self.closed_input,
        }
    }

    /// The properties an item's page lists: the ones that say something, that someone edited, or
    /// that are always offered.
    pub fn listed(&self, item: &Item) -> Vec<&Property> {
        let open = self.editor.as_ref().filter(|e| e.target == Target::Item(item.id)).map(|e| &e.cell);
        // The year is only its date's, unless someone says otherwise.
        let has_date = !item.value(id::PUBLISHED).is_none() || !item.value(id::RELEASED).is_none();
        // So is whichever of a film's titles it goes by.
        let is_title = |p: &Property| matches!(item.value(p.id.as_str()), Value::Text(t) if t == item.title());
        let is_said_twice = |p: &Property| {
            let is_same = match p.id.as_str() {
                id::YEAR => has_date,
                id::ENGLISH_TITLE | id::ORIGINAL_TITLE => is_title(p),
                // The words are what its page starts with.
                id::TITLE => item.highlight.is_some(),
                _ => false,
            };
            is_same && !item.edited.contains(&p.id) && open != Some(&Cell::Value(p.id.clone()))
        };
        let is_listed = |p: &Property| {
            let has = !item.value(p.id.as_str()).is_none() && p.is_typed_on(item.item_type);
            let always = ALWAYS.contains(&p.id.as_str()) && p.applies_to(item.item_type);
            has || always || item.edited.contains(&p.id) || open == Some(&Cell::Value(p.id.clone()))
        };
        self.library
            .catalog()
            .iter()
            .filter(|p| p.origin != Origin::Computed && is_listed(p) && !is_said_twice(p))
            .collect()
    }

    /// The value a target has, if it's the same all over.
    fn held(&self, target: Target, id: &PropertyId) -> Value {
        match target {
            Target::Item(item) => self.library.item(item).map_or(Value::None, |i| i.value(id.as_str()).clone()),
            Target::Picked => self.shared(id).and_then(|s| s.common()).cloned().unwrap_or(Value::None),
        }
    }

    /// Opens a cell, saving the one that was open.
    pub fn edit_cell(&mut self, target: Target, cell: Cell) {
        if self.editor.as_ref().is_some_and(|e| e.target == target && e.cell == cell) {
            return;
        }
        self.close_editor();
        let (mut input, mut choices) = (selected_text(""), Vec::new());
        if let Cell::Value(id) = &cell {
            let Some(property) = self.library.catalog().get(id) else { return };
            choices = self.library.choices(id);
            let value = self.held(target, id);
            if let Value::Text(text) = &value {
                input = selected_text(text);
            } else if property.kind != Kind::List {
                input = selected_text(&property.kind.display(&value));
            }
            if property.kind == Kind::Notes {
                // Typing carries on from the end of a note, and replaces anything shorter.
                input.anchor = input.focus;
            }
        }
        self.editor = Some(Editor { target, cell, input, highlighted: None, error: None, choices });
    }

    /// Values to offer for what's typed so far.
    pub fn suggestions(&self) -> Vec<&str> {
        let Some(editor) = &self.editor else { return Vec::new() };
        let Cell::Value(id) = &editor.cell else { return Vec::new() };
        let has: Vec<&str> = match editor.target {
            Target::Item(item) => self
                .library
                .item(item)
                .into_iter()
                .flat_map(|i| i.value(id.as_str()).texts())
                .map(String::as_str)
                .collect(),
            Target::Picked => self.shared(id).map(|s| s.on_all(self.picked.len())).unwrap_or_default(),
        };
        let is_new = |c: &str| !has.iter().any(|v| text_key(v) == text_key(c));
        let typed = text_key(editor.typed());
        editor
            .choices
            .iter()
            .map(String::as_str)
            .filter(|c| text_key(c).contains(&typed) && is_new(c))
            .take(SUGGESTED)
            .collect()
    }

    /// Properties to add that match what's typed so far.
    pub fn addable(&self) -> Vec<&Property> {
        let Some(editor) = &self.editor else { return Vec::new() };
        let (listed, types) = match editor.target {
            Target::Item(item) => {
                let Some(item) = self.library.item(item) else { return Vec::new() };
                (self.listed(item), vec![item.item_type])
            }
            Target::Picked => (self.listed_on_picked(), self.picked_types()),
        };
        let listed: Vec<&PropertyId> = listed.into_iter().map(|p| &p.id).collect();
        let typed = text_key(editor.typed());
        let fits = |p: &&Property| {
            types.iter().all(|t| p.is_typed_on(*t))
                && (editor.target != Target::Picked || !p.is_own())
                && !listed.contains(&&p.id)
                && text_key(&p.name).contains(&typed)
        };
        self.library.catalog().iter().filter(fits).collect()
    }

    /// The name of the property that would be made, when what's typed isn't one yet.
    pub fn new_property_name(&self) -> Option<&str> {
        let typed = self.editor.as_ref().filter(|e| e.cell == Cell::Add)?.typed();
        (!typed.is_empty() && self.library.catalog().find(typed).is_none()).then_some(typed)
    }

    /// Takes what's typed or highlighted. A list's field stays open for the next one.
    pub fn accept(&mut self) {
        let Some(editor) = &self.editor else { return };
        let (target, typed) = (editor.target, editor.input.text.trim().to_owned());
        match editor.cell.clone() {
            Cell::Value(id) => {
                let choice = editor.highlighted.and_then(|n| self.suggestions().get(n).map(|s| (*s).to_owned()));
                self.set_value(&id, &choice.unwrap_or(typed));
            }
            Cell::Add => {
                let picked = editor.highlighted.and_then(|n| self.addable().get(n).map(|p| p.id.clone()));
                let named = || self.library.catalog().find(&typed).map(|p| p.id.clone());
                match picked.or_else(named) {
                    Some(id) => self.edit_cell(target, Cell::Value(id)),
                    None if typed.is_empty() => self.editor = None,
                    None => self.edit_cell(target, Cell::Kind(typed)),
                }
            }
            Cell::Kind(_) => {
                let kind = editor.highlighted.map_or(Kind::Text, |n| Kind::CUSTOM[n]);
                self.make_property(kind);
            }
        }
    }

    /// Makes the property being named and opens its value.
    pub fn make_property(&mut self, kind: Kind) {
        let Some(editor) = &mut self.editor else { return };
        let Cell::Kind(name) = &editor.cell else { return };
        match self.library.define(name, kind, &[]) {
            Ok(id) => {
                let target = editor.target;
                self.library_changed();
                self.edit_cell(target, Cell::Value(id));
            }
            Err(e) => editor.error = Some(e.to_string()),
        }
    }

    /// Sets the open cell's property. A list gains the value.
    pub fn set_value(&mut self, id: &PropertyId, value: &str) {
        let Some(target) = self.editor.as_ref().map(|e| e.target) else { return };
        let Some(kind) = self.library.catalog().get(id).map(|p| p.kind) else { return };
        let old = self.held(target, id);
        match value.is_empty() {
            true if kind == Kind::List || old.is_none() => return self.editor = None,
            true => return self.clear_value(target, id),
            false if kind == Kind::List => self.write(target, id, Change::Add(value)),
            false if kind.parse(value).as_ref() == Some(&old) => return self.editor = None,
            false => self.write(target, id, Change::Set(&[value.to_owned()])),
        }
        let Some(editor) = self.editor.as_mut().filter(|e| e.error.is_none()) else { return };
        if kind == Kind::List {
            editor.input = selected_text("");
            editor.highlighted = None;
        } else {
            self.editor = None;
        }
    }

    /// Empties a property: back to nothing, or over what the files say.
    pub fn clear_value(&mut self, target: Target, id: &PropertyId) {
        self.write(target, id, Change::Set(&[]));
        if self.editor.as_ref().is_some_and(|e| e.error.is_none()) {
            self.editor = None;
        }
    }

    /// Goes back to what the files say.
    pub fn reset_value(&mut self, target: Target, id: &PropertyId) {
        self.editor = None;
        self.write(target, id, Change::Reset);
    }

    pub fn remove_from_list(&mut self, target: Target, id: &PropertyId, value: &str) {
        self.write(target, id, Change::Remove(value));
    }

    /// Writes a change. An error goes under the open cell, or in the notice.
    pub fn write(&mut self, target: Target, id: &PropertyId, change: Change) {
        let result = match target {
            Target::Item(item) => self.library.change(&[item], id, change).map(|_| ()),
            Target::Picked => self.change_picked(id, change),
        };
        match (result, &mut self.editor) {
            (Ok(()), _) => self.library_changed(),
            (Err(e), Some(editor)) => editor.error = Some(e.to_string()),
            (Err(e), None) => self.say(e.to_string()),
        }
    }

    /// The open cell lost focus. A value is saved, as Enter would; half a property's name isn't.
    pub fn leave_cell(&mut self, cell: &Cell) {
        if self.editor.as_ref().is_some_and(|e| e.cell == *cell) {
            self.close_editor();
        }
    }

    pub fn close_editor(&mut self) {
        let Some(editor) = &mut self.editor else { return };
        if let Cell::Value(id) = editor.cell.clone() {
            editor.highlighted = None;
            let typed = editor.input.text.trim().to_owned();
            self.set_value(&id, &typed);
        }
        // Nothing holds the error once the cell is closed.
        if let Some(error) = self.editor.take().and_then(|e| e.error) {
            self.say(error);
        }
    }

    /// Moves through the suggestions. Says whether there are any.
    pub fn highlight(&mut self, step: isize) -> bool {
        let Some(editor) = &self.editor else { return false };
        let len = match editor.cell {
            Cell::Value(_) => self.suggestions().len(),
            Cell::Add => self.addable().len(),
            Cell::Kind(_) => Kind::CUSTOM.len(),
        };
        if len == 0 {
            return false;
        }
        let at = match editor.highlighted {
            Some(at) => (at as isize + step).rem_euclid(len as isize) as usize,
            None if step > 0 => 0,
            None => len - 1,
        };
        if let Some(editor) = &mut self.editor {
            editor.highlighted = Some(at);
        }
        true
    }
}
