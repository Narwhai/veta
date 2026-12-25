//! A property's own page: its name and kind, and every value it has across the library.

use rune::{TextEdit, Tx};
use veta_core::property::PropertyId;
use veta_core::value::{Kind, natural, text_key};
use veta_core::{Change, KindPlan};

use super::home::Shelf;
use super::{App, Page, selected_text};

/// What a property's page is in the middle of.
#[derive(Default)]
pub struct Manager {
    pub search: TextEdit,
    /// Whether values are listed by how many things have them, instead of by name.
    pub by_use: bool,
    /// The value being renamed.
    pub renaming: Option<(String, TextEdit)>,
    /// A kind to change to, with what it would do.
    pub kind: Option<(Kind, KindPlan)>,
}

impl App {
    pub fn show_property(&mut self, id: &PropertyId) {
        self.go_to(Page::Property(id.clone()));
        self.manager = Manager::default();
    }

    /// Opens a property's page at one value, ready for its new name.
    pub fn rename_from(&mut self, id: &PropertyId, value: &str, tx: &mut Tx) {
        self.show_property(id);
        self.manager.search = TextEdit::new(value);
        self.start_renaming_value(value, tx);
    }

    /// The values a property's page lists, with how many things have each.
    pub fn managed_values(&self, id: &PropertyId) -> Vec<(String, usize)> {
        let typed = text_key(&self.manager.search.text);
        let mut values = self.library.values(id);
        values.retain(|(value, _)| text_key(value).contains(&typed));
        if self.manager.by_use {
            values.sort_by(|(a, m), (b, n)| n.cmp(m).then_with(|| natural(&text_key(a), &text_key(b))));
        }
        values
    }

    /// Changes a property's kind, asking first if that does something to its values.
    pub fn choose_kind(&mut self, id: &PropertyId, kind: Kind) {
        if self.library.catalog().get(id).is_none_or(|p| p.kind == kind) {
            return self.manager.kind = None;
        }
        let Some(plan) = self.keep(|l| l.plan_kind(id, kind)) else { return };
        let is_safe = plan.changed.is_empty() && plan.hidden.is_empty();
        self.manager.kind = Some((kind, plan));
        if is_safe {
            self.change_kind(id);
        }
    }

    /// Goes ahead with the kind that was asked about.
    pub fn change_kind(&mut self, id: &PropertyId) {
        let Some((kind, _)) = self.manager.kind.take() else { return };
        let name = self.library.catalog().get(id).map(|p| p.name.clone()).unwrap_or_default();
        self.save_views();
        if let Some(before) = self.keep(|l| l.set_kind(id, kind)) {
            self.offer_undo(format!("{name} is now {}.", with_article(kind)), vec![before]);
            self.views_changed();
        }
    }

    pub fn start_renaming_value(&mut self, value: &str, tx: &mut Tx) {
        self.manager.renaming = Some((value.to_owned(), selected_text(value)));
        tx.focus("value-name", true);
    }

    /// A field can outlive what it edits by one event.
    pub fn value_input(&mut self) -> &mut TextEdit {
        self.manager.renaming.as_mut().map_or(&mut self.closed_input, |(_, edit)| edit)
    }

    /// Renames a value on everything that has it, and in the views that name it.
    pub fn finish_renaming_value(&mut self) {
        let Some((from, edit)) = self.manager.renaming.take() else { return };
        let Page::Property(id) = self.page.clone() else { return };
        let to = edit.text.trim().to_owned();
        if to == from || to.is_empty() {
            return;
        }
        let joins = self
            .library
            .values(&id)
            .iter()
            .any(|(v, _)| text_key(v) == text_key(&to) && text_key(v) != text_key(&from));
        self.save_views();
        let Some(before) = self.keep(|l| l.rename_value(&id, &from, &to)) else { return };
        let on = if before.items == 1 { "1 item".to_owned() } else { format!("{} items", before.items) };
        let text = match joins {
            true => format!("“{from}” is part of “{to}” now, on {on}."),
            false => format!("Renamed “{from}” to “{to}” on {on}."),
        };
        self.offer_undo(text, vec![before]);
        // Someone who searched for the old name wants to see what became of it.
        if text_key(&self.manager.search.text) == text_key(&from) {
            self.manager.search = TextEdit::new(&to);
        }
        for page in &mut self.history {
            if *page == Page::Shelf(Shelf::Value(id.clone(), from.clone())) {
                *page = Page::Shelf(Shelf::Value(id.clone(), to.clone()));
            }
        }
        self.views_changed();
    }

    /// Takes a value off everything that has it.
    pub fn remove_value(&mut self, id: &PropertyId, value: &str) {
        let all: Vec<_> = self.library.items().iter().map(|i| i.id).collect();
        if let Some(before) = self.keep(|l| l.change(&all, id, Change::Remove(value))) {
            self.say_changed(id, Change::Remove(value), vec![before]);
            self.library_changed();
        }
    }

    /// Shows the library's views again after it changed them itself.
    pub(super) fn views_changed(&mut self) {
        for view in &mut self.views {
            if let Some(changed) = self.library.views().iter().find(|v| v.id == view.id) {
                view.clone_from(changed);
            }
        }
        self.filter_edits.clear();
        self.library_changed();
    }
}

/// "a number", "text".
fn with_article(kind: Kind) -> String {
    match kind {
        Kind::Text => "text".into(),
        Kind::Notes => "notes".into(),
        kind => format!("a {}", kind.label().to_lowercase()),
    }
}
