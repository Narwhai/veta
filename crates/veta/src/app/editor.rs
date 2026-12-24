//! Editing an item's properties on its page, one cell at a time.

use rune::TextEdit;
use veta_core::item::{Item, ItemId};
use veta_core::property::{Origin, Property, PropertyId, id};
use veta_core::value::{Kind, Value, text_key};

use super::{App, selected_text};

/// Offered on every item before they have a value: they're why someone keeps a library.
const ALWAYS: [&str; 2] = [id::STATUS, id::RATING];
/// How many suggestions show at once.
const SUGGESTED: usize = 8;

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
    pub item: ItemId,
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
        let open = self.editor.as_ref().filter(|e| e.item == item.id).map(|e| &e.cell);
        // The year is only its date's, unless someone says otherwise.
        let has_date = !item.value(id::PUBLISHED).is_none() || !item.value(id::RELEASED).is_none();
        // So is whichever of a film's titles it goes by.
        let is_title = |p: &Property| matches!(item.value(p.id.as_str()), Value::Text(t) if t == item.title());
        let is_said_twice = |p: &Property| {
            let is_same = match p.id.as_str() {
                id::YEAR => has_date,
                id::ENGLISH_TITLE | id::ORIGINAL_TITLE => is_title(p),
                _ => false,
            };
            is_same && !item.edited.contains(&p.id)
        };
        let is_listed = |p: &Property| {
            let has = !item.value(p.id.as_str()).is_none() && p.applies_to(item.item_type);
            let always = ALWAYS.contains(&p.id.as_str());
            has || always || item.edited.contains(&p.id) || open == Some(&Cell::Value(p.id.clone()))
        };
        self.library
            .catalog()
            .iter()
            .filter(|p| p.origin != Origin::Computed && is_listed(p) && !is_said_twice(p))
            .collect()
    }

    /// Opens a cell on the item page, saving the one that was open.
    pub fn edit_cell(&mut self, item: ItemId, cell: Cell) {
        if self.editor.as_ref().is_some_and(|e| e.item == item && e.cell == cell) {
            return;
        }
        self.close_editor();
        let (mut input, mut choices) = (selected_text(""), Vec::new());
        if let (Cell::Value(id), Some(found)) = (&cell, self.library.item(item)) {
            let Some(property) = self.library.catalog().get(id) else { return };
            choices = self.library.choices(id);
            let value = found.value(id.as_str());
            if let Value::Text(text) = value {
                input = selected_text(text);
            } else if property.kind != Kind::List {
                input = selected_text(&property.kind.display(value));
            }
            if property.kind == Kind::Notes {
                // Typing carries on from the end of a note, and replaces anything shorter.
                input.anchor = input.focus;
            }
        }
        self.editor = Some(Editor { item, cell, input, highlighted: None, error: None, choices });
    }

    /// Values to offer for what's typed so far.
    pub fn suggestions(&self) -> Vec<&str> {
        let Some(editor) = &self.editor else { return Vec::new() };
        let Cell::Value(id) = &editor.cell else { return Vec::new() };
        let has = self.library.item(editor.item).map_or(&[][..], |i| i.value(id.as_str()).texts());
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
        let Some(item) = self.library.item(editor.item) else { return Vec::new() };
        let listed: Vec<&PropertyId> = self.listed(item).into_iter().map(|p| &p.id).collect();
        let typed = text_key(editor.typed());
        let fits = |p: &&Property| {
            p.origin != Origin::Computed
                && p.applies_to(item.item_type)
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
        let (item, typed) = (editor.item, editor.input.text.trim().to_owned());
        match editor.cell.clone() {
            Cell::Value(id) => {
                let choice = editor.highlighted.and_then(|n| self.suggestions().get(n).map(|s| (*s).to_owned()));
                self.set_value(&id, &choice.unwrap_or(typed));
            }
            Cell::Add => {
                let picked = editor.highlighted.and_then(|n| self.addable().get(n).map(|p| p.id.clone()));
                let named = || self.library.catalog().find(&typed).map(|p| p.id.clone());
                match picked.or_else(named) {
                    Some(id) => self.edit_cell(item, Cell::Value(id)),
                    None if typed.is_empty() => self.editor = None,
                    None => self.edit_cell(item, Cell::Kind(typed)),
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
                let item = editor.item;
                self.library_changed();
                self.edit_cell(item, Cell::Value(id));
            }
            Err(e) => editor.error = Some(e.to_string()),
        }
    }

    /// Sets the open cell's property. A list gains the value.
    pub fn set_value(&mut self, id: &PropertyId, value: &str) {
        let Some(editor) = &self.editor else { return };
        let (Some(item), Some(property)) = (self.library.item(editor.item), self.library.catalog().get(id)) else {
            return;
        };
        let (item_id, is_list) = (item.id, property.kind == Kind::List);
        let old = item.value(id.as_str());
        let values: Vec<String> = match value.is_empty() {
            true if is_list || old.is_none() => return self.editor = None,
            true => return self.clear_value(item_id, id),
            false if is_list => old.texts().iter().cloned().chain([value.to_owned()]).collect(),
            false if property.kind.parse(value).as_ref() == Some(old) => return self.editor = None,
            false => vec![value.to_owned()],
        };
        self.write(item_id, id, Some(&values));
        if is_list && let Some(editor) = self.editor.as_mut().filter(|e| e.error.is_none()) {
            editor.input = selected_text("");
            editor.highlighted = None;
        } else if self.editor.as_ref().is_some_and(|e| e.error.is_none()) {
            self.editor = None;
        }
    }

    /// Empties a property: back to nothing, or over what the files say.
    pub fn clear_value(&mut self, item: ItemId, id: &PropertyId) {
        let Some(found) = self.library.item(item) else { return };
        let is_said = found.unedited(id.as_str()).is_some() || !found.edited.contains(id);
        self.write(item, id, is_said.then_some(&[][..]));
        if self.editor.as_ref().is_some_and(|e| e.error.is_none()) {
            self.editor = None;
        }
    }

    /// Goes back to what an item's files say.
    pub fn reset_value(&mut self, item: ItemId, id: &PropertyId) {
        self.editor = None;
        self.write(item, id, None);
    }

    pub fn remove_from_list(&mut self, item: ItemId, id: &PropertyId, value: &str) {
        let Some(found) = self.library.item(item) else { return };
        let left: Vec<String> = found.value(id.as_str()).texts().iter().filter(|v| *v != value).cloned().collect();
        if left.is_empty() {
            let open = self.editor.take_if(|e| e.cell == Cell::Value(id.clone()));
            self.clear_value(item, id);
            self.editor = open.or(self.editor.take());
        } else {
            self.write(item, id, Some(&left));
        }
    }

    /// Writes an edit, or drops it. An error goes under the open cell, or in the notice.
    fn write(&mut self, item: ItemId, id: &PropertyId, values: Option<&[String]>) {
        let result = match values {
            Some(values) => self.library.set(item, id, values),
            None => self.library.reset(item, id),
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
