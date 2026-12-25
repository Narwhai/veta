//! Changing many things at once: a property of several items, a value wherever it's used, or what
//! kind a property is. Each gives back what it replaced, so it can be undone.

use std::collections::{BTreeMap, HashMap};

use rusqlite::{OptionalExtension, Transaction, params};

use super::highlights::{self, Row};
use super::{Library, Result, code, write_edit, write_view};
use crate::item::{Item, ItemId};
use crate::property::{Origin, Property, PropertyId, id};
use crate::query::View;
use crate::value::{Kind, Value, natural, text_key};

/// What to do to a property of some items.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change<'a> {
    /// Have it be this and nothing else. No values empties it, over what the files say too.
    Set(&'a [String]),
    /// Add one to a list.
    Add(&'a str),
    /// Take one away, wherever it's there.
    Remove(&'a str),
    /// Go back to what the files say.
    Reset,
}

/// What a change replaced.
#[derive(Clone, Debug, Default)]
pub struct Before {
    /// How many items it changed.
    pub items: usize,
    /// An item's edit as it was, or none.
    edits: Vec<(String, PropertyId, Option<String>)>,
    views: Vec<View>,
    kind: Option<(PropertyId, Kind)>,
    /// Highlights as they were, or none for ones that weren't there.
    pub(super) highlights: Vec<(ItemId, Option<Row>)>,
}

/// What another kind would make of a property's values, before it's changed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct KindPlan {
    /// Items whose value reads the same.
    pub same: usize,
    /// Values that turn into something else, with what: several from one for a list.
    pub changed: Vec<(String, Vec<String>)>,
    /// Values that aren't any of the new kind. They're hidden, and there again if it's changed back.
    pub hidden: Vec<String>,
}

impl Before {
    /// Notes an item's edit before it's written over.
    pub(super) fn note(&mut self, tx: &Transaction, item: ItemId, property: &PropertyId) -> Result<()> {
        let old = "SELECT stored FROM edits WHERE item = ? AND property = ?";
        let edit = params![item.to_string(), property.as_str()];
        let stored = tx.query_row(old, edit, |r| r.get(0)).optional()?;
        self.edits.push((item.to_string(), property.clone(), stored));
        Ok(())
    }
}

impl Library {
    /// The values a property of text has across the library, in order, with how many items have each.
    pub fn values(&self, property: &PropertyId) -> Vec<(String, usize)> {
        let mut used: HashMap<String, (&str, usize)> = HashMap::new();
        for value in self.items.iter().filter(|i| is_said(i, property)).flat_map(|i| i.value(property.as_str()).texts())
        {
            used.entry(text_key(value)).or_insert((value, 0)).1 += 1;
        }
        let mut used: Vec<(String, (&str, usize))> = used.into_iter().collect();
        used.sort_by(|(a, _), (b, _)| natural(a, b));
        used.into_iter().map(|(_, (value, count))| (value.to_owned(), count)).collect()
    }

    /// Typed values as a property stores them, once each.
    pub(super) fn stored(&self, property: &Property, values: &[String]) -> Result<Vec<String>> {
        if property.origin == Origin::Computed {
            return Err(format!("{} is worked out by Veta.", property.name).into());
        }
        if property.kind != Kind::List && values.len() > 1 {
            return Err(format!("{} holds one value.", property.name).into());
        }
        let mut stored: Vec<String> = Vec::new();
        for value in values {
            let value = property.kind.normalize(value)?;
            let value = if property.id.as_str() == id::COLOR { highlights::color(&value)? } else { value };
            let value = self.spelling(property, &value).unwrap_or(value);
            if !stored.iter().any(|s| text_key(s) == text_key(&value)) {
                stored.push(value);
            }
        }
        Ok(stored)
    }

    /// Changes a property of many items at once.
    pub fn change(&mut self, items: &[ItemId], property: &PropertyId, change: Change) -> Result<Before> {
        let property = self.catalog.get(property).ok_or("Unknown property")?;
        let one = |v: &str| self.stored(property, &[v.to_owned()]).map(|mut v| v.remove(0));
        // What each item's edit becomes: nothing when it's dropped.
        let mut changes: Vec<(ItemId, Option<Vec<String>>)> = Vec::new();
        let found = items.iter().filter_map(|id| self.item(*id)).filter(|i| !highlights::is_the_books(i, &property.id));
        match change {
            Change::Set(values) => {
                let stored = self.stored(property, values)?;
                let value = property.kind.read(&stored);
                for item in found.filter(|i| *i.value(property.id.as_str()) != value) {
                    changes.push((
                        item.id,
                        if stored.is_empty() { emptied(item, property) } else { Some(stored.clone()) },
                    ));
                }
            }
            Change::Add(value) => {
                if property.kind != Kind::List {
                    return Err(format!("{} holds one value.", property.name).into());
                }
                let value = one(value)?;
                for item in found {
                    let has = item.value(property.id.as_str()).texts();
                    if !has.iter().any(|v| text_key(v) == text_key(&value)) {
                        changes.push((item.id, Some(has.iter().cloned().chain([value.clone()]).collect())));
                    }
                }
            }
            Change::Remove(value) => {
                self.stored(property, &[])?;
                for item in found {
                    let has = item.value(property.id.as_str()).texts();
                    let left: Vec<String> = has.iter().filter(|v| text_key(v) != text_key(value)).cloned().collect();
                    if left.len() < has.len() {
                        changes.push((item.id, if left.is_empty() { emptied(item, property) } else { Some(left) }));
                    }
                }
            }
            Change::Reset => {
                changes.extend(found.filter(|i| i.edited.contains(&property.id)).map(|i| (i.id, None)));
            }
        }
        let property = property.id.clone();
        self.write(&property, &changes, Vec::new())
    }

    /// Writes what a property becomes on some items, and views that follow along.
    fn write(
        &mut self,
        property: &PropertyId,
        changes: &[(ItemId, Option<Vec<String>>)],
        views: Vec<View>,
    ) -> Result<Before> {
        let mut before = Before { items: changes.len(), ..Before::default() };
        before.views = self.views.iter().filter(|old| views.iter().any(|v| v.id == old.id)).cloned().collect();
        if changes.is_empty() && views.is_empty() {
            return Ok(before);
        }
        let tx = self.db.transaction()?;
        for (item, stored) in changes {
            let edit = params![item.to_string(), property.as_str()];
            before.note(&tx, *item, property)?;
            match stored {
                Some(stored) => write_edit(&tx, *item, property, stored)?,
                None => _ = tx.execute("DELETE FROM edits WHERE item = ? AND property = ?", edit)?,
            }
        }
        for view in &views {
            write_view(&tx, view)?;
        }
        tx.commit()?;
        for view in views {
            self.views.iter_mut().filter(|v| v.id == view.id).for_each(|v| *v = view.clone());
        }
        let items: Vec<ItemId> = changes.iter().map(|(item, _)| *item).collect();
        self.after(property, &items)?;
        Ok(before)
    }

    /// Reads items again once a property of theirs changed. Parts whose series changed go to it.
    fn after(&mut self, property: &PropertyId, items: &[ItemId]) -> Result<()> {
        let is_part = |id: &&ItemId| self.item(**id).is_some_and(|i| i.item_type.series().is_some());
        let parts: Vec<ItemId> = items.iter().filter(is_part).copied().collect();
        if property.as_str() != id::SERIES || parts.is_empty() {
            return match items {
                [one] => self.refresh(*one),
                _ => self.reload(),
            };
        }
        for part in parts {
            self.db.execute("UPDATE items SET parent = NULL WHERE id = ?", [part.to_string()])?;
        }
        self.reload()?;
        self.gather()
    }

    /// Takes a change back. What was changed after it on the same items goes with it.
    pub fn undo(&mut self, before: &Before) -> Result<()> {
        let tx = self.begin()?;
        for (item, row) in &before.highlights {
            highlights::put_back(&tx, *item, row.as_ref())?;
        }
        for (item, property, stored) in &before.edits {
            match stored {
                Some(stored) => tx.execute(
                    "INSERT INTO edits(item, property, stored) SELECT id, ?2, ?3 FROM items WHERE id = ?1
                     ON CONFLICT(item, property) DO UPDATE SET stored = excluded.stored",
                    params![item, property.as_str(), stored],
                )?,
                None => {
                    tx.execute("DELETE FROM edits WHERE item = ? AND property = ?", params![item, property.as_str()])?
                }
            };
        }
        for view in &before.views {
            write_view(&tx, view)?;
        }
        if let Some((property, kind)) = &before.kind {
            tx.execute("UPDATE properties SET kind = ? WHERE id = ?", params![code(kind)?, property.as_str()])?;
        }
        tx.commit()?;
        for view in &before.views {
            self.views.iter_mut().filter(|v| v.id == view.id).for_each(|v| *v = view.clone());
        }
        if !before.highlights.is_empty() {
            return self.show_highlights();
        }
        let items: Vec<ItemId> = before.edits.iter().filter_map(|(item, _, _)| ItemId::parse(item)).collect();
        match before.edits.first() {
            Some((_, property, _)) if before.kind.is_none() => self.after(property, &items),
            _ => self.reload(),
        }
    }

    /// Renames a value on every item that shows it, and in the views that name it exactly. If the
    /// new name is already in use, the two become one.
    pub fn rename_value(&mut self, property: &PropertyId, from: &str, to: &str) -> Result<Before> {
        let property = self.catalog.get(property).ok_or("Unknown property")?.clone();
        if !property.has_names() {
            return Err(format!("{}'s values can't be renamed.", property.name).into());
        }
        let to = property.kind.normalize(to)?;
        let mut changes: Vec<(ItemId, Option<Vec<String>>)> = Vec::new();
        for item in &self.items {
            let shown = item.value(property.id.as_str()).texts();
            if !is_said(item, &property.id) || !shown.iter().any(|v| text_key(v) == text_key(from)) {
                continue;
            }
            let mut values: Vec<String> = Vec::new();
            for value in shown {
                let value = if text_key(value) == text_key(from) { &to } else { value };
                if !values.iter().any(|v| text_key(v) == text_key(value)) {
                    values.push(value.clone());
                }
            }
            if values != shown {
                changes.push((item.id, Some(values)));
            }
        }
        let mut views = self.views.clone();
        views.retain_mut(|v| v.filter.rename_value(&property.id, from, &to));
        self.write(&property.id, &changes, views)
    }

    /// What changing a property's kind would do to its values.
    pub fn plan_kind(&self, property: &PropertyId, to: Kind) -> Result<KindPlan> {
        let from = self.custom(property)?.kind;
        let mut plan = KindPlan::default();
        // In order, and each once however many items have it.
        let (mut changed, mut hidden) = (BTreeMap::new(), BTreeMap::new());
        for (_, stored) in self.edits_of(property)? {
            let old = from.read(&stored);
            if old.is_none() {
                continue;
            }
            let shown = from.display(&old);
            // The first of a list can be read as one thing even when all of it can't.
            let new = match from.convert(to, &stored) {
                Some(new) => to.read(&new),
                None => to.read(&stored),
            };
            let new = match &new {
                Value::None => {
                    hidden.insert(shown, ());
                    continue;
                }
                Value::List(values) => values.clone(),
                new => vec![to.display(new)],
            };
            if new[..] == [shown.as_str()] {
                plan.same += 1;
            } else {
                changed.insert(shown, new);
            }
        }
        plan.changed = changed.into_iter().collect();
        plan.hidden = hidden.into_keys().collect();
        Ok(plan)
    }

    /// Changes what kind a property is, and its values with it.
    pub fn set_kind(&mut self, property: &PropertyId, to: Kind) -> Result<Before> {
        if !Kind::CUSTOM.contains(&to) {
            return Err(format!("{} is only for what Veta measures.", to.label()).into());
        }
        let from = self.custom(property)?.kind;
        let mut before = Before { kind: Some((property.clone(), from)), ..Before::default() };
        let mut changes: Vec<(String, Vec<String>)> = Vec::new();
        for (item, stored) in self.edits_of(property)? {
            // What can't be read now is from a kind before, and may fit the next one.
            if from.read(&stored).is_none() {
                continue;
            }
            // What reads right as it is stays, so changing back loses nothing.
            if let Some(new) = from.convert(to, &stored).filter(|new| to.read(new) != to.read(&stored)) {
                before.edits.push((item.clone(), property.clone(), Some(serde_json::to_string(&stored)?)));
                changes.push((item, new));
            }
        }
        let mut views = self.views.clone();
        views.retain_mut(|v| v.fit_kind(property, to));
        before.views = self.views.iter().filter(|old| views.iter().any(|v| v.id == old.id)).cloned().collect();
        before.items = changes.len();
        let tx = self.begin()?;
        tx.execute("UPDATE properties SET kind = ? WHERE id = ?", params![code(&to)?, property.as_str()])?;
        for (item, stored) in changes {
            let stored = serde_json::to_string(&stored)?;
            let edit = params![stored, item, property.as_str()];
            tx.execute("UPDATE edits SET stored = ? WHERE item = ? AND property = ?", edit)?;
        }
        for view in &views {
            write_view(&tx, view)?;
        }
        tx.commit()?;
        for view in views {
            self.views.iter_mut().filter(|v| v.id == view.id).for_each(|v| *v = view.clone());
        }
        self.reload()?;
        Ok(before)
    }

    /// Everything typed for a property, on items in removed folders too.
    fn edits_of(&self, property: &PropertyId) -> Result<Vec<(String, Vec<String>)>> {
        let mut stmt = self.db.prepare("SELECT item, stored FROM edits WHERE property = ?")?;
        let rows = stmt.query_map([property.as_str()], |r| Ok((r.get(0)?, r.get::<_, String>(1)?)))?;
        rows.map(|row| row.map_err(Into::into).and_then(|(item, stored)| Ok((item, serde_json::from_str(&stored)?))))
            .collect()
    }
}

/// Whether an item has a value of its own. What series a part is in is its series' title, and who wrote
/// what's highlighted is its book's to say.
fn is_said(item: &Item, property: &PropertyId) -> bool {
    (property.as_str() != id::SERIES || item.parent.is_none()) && !highlights::is_the_books(item, property)
}

/// What empties a property of an item: hiding what its files say, or only dropping what was typed.
fn emptied(item: &Item, property: &Property) -> Option<Vec<String>> {
    let id = &property.id;
    let is_said =
        item.unedited(id.as_str()).is_some() || (!item.edited.contains(id) && *item.value(id.as_str()) != Value::None);
    is_said.then(Vec::new)
}
