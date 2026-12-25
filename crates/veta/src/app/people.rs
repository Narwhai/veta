//! People: finding out about whoever's page is open, and saying who's who.

use std::sync::mpsc::{TryRecvError, channel};

use veta_core::PARTS;
use veta_core::item::{Item, ItemId};
use veta_core::online::{PersonDetails, Service, Trouble};
use veta_core::property::ItemType;
use veta_core::query::{Direction, Sort, View};

use super::App;

/// How many of the people someone works with most are listed.
const COMPANY: usize = 10;

pub(super) type Said = (Service, u64, Result<Option<Option<PersonDetails>>, Trouble>);

/// Something someone had a part in.
pub struct Work<'a> {
    pub item: &'a Item,
    /// What they did for it beside what it's listed under.
    pub also: Vec<&'static str>,
}

impl App {
    /// Opens the page of whoever a name on something is.
    pub fn show_named(&mut self, item: ItemId, name: &str) {
        if let Some(person) = self.library.person(item, name).map(|p| p.id) {
            self.show_item(person);
        }
    }

    /// The page of whoever goes by a name anywhere.
    pub fn show_anyone(&mut self, name: &str) {
        let names = |i: &Item| veta_core::name_key(i.title()) == veta_core::name_key(name);
        // Two can go by it. The one with more to show is likelier.
        let found = self.library.people().iter().filter(|p| names(p));
        let most = found.max_by_key(|p| p.person.as_ref().map_or(0, |p| p.works.len()));
        if let Some(id) = most.map(|p| p.id) {
            self.show_item(id);
        }
    }

    /// Asks about whoever's page is open, if someone turned that on and it wasn't done lately.
    pub(super) fn ask_about(&mut self, person: ItemId) {
        let (online, Some(waker)) = (self.online(), self.waker.clone()) else { return };
        if self.headless || self.library.item(person).is_none_or(|i| i.person.is_none()) {
            return;
        }
        let Some(due) = self.keep(|l| l.person_due(person)).filter(|due| !due.is_empty()) else { return };
        let (tx, said) = channel();
        let work = move || {
            for (service, number) in due {
                if tx.send((service, number, online.person(service, number))).is_err() {
                    return;
                }
                waker();
            }
        };
        if std::thread::Builder::new().name("person".into()).spawn(work).is_ok() {
            self.asked_about = Some(said);
        }
    }

    pub(super) fn drain_people(&mut self) -> bool {
        let Some(said) = &self.asked_about else { return false };
        let mut answers: Vec<Said> = Vec::new();
        let is_over = loop {
            match said.try_recv() {
                Ok(answer) => answers.push(answer),
                Err(TryRecvError::Empty) => break false,
                Err(TryRecvError::Disconnected) => break true,
            }
        };
        if is_over {
            self.asked_about = None;
        }
        let mut changed = false;
        for (service, number, answer) in answers {
            // One that can't be reached now is asked again when the page is next opened.
            if let Ok(Some(details)) = answer {
                self.keep(|l| l.keep_person(service, number, details.as_ref()));
                changed = true;
            }
        }
        if changed {
            self.library_changed();
        }
        changed
    }

    /// What someone did, each thing once under the part that says most, the newest first.
    pub fn works<'a>(&'a self, person: &'a Item) -> Vec<(&'static str, Vec<Work<'a>>)> {
        let Some(found) = &person.person else { return Vec::new() };
        let mut out: Vec<(&'static str, Vec<Work>)> = Vec::new();
        let mut seen: Vec<ItemId> = Vec::new();
        for (part, _, heading) in PARTS {
            let of_part = found.works.iter().filter(|(p, _)| *p == part).map(|(_, item)| *item);
            let new: Vec<ItemId> = of_part.filter(|item| !seen.contains(item)).collect();
            let works = new.iter().filter_map(|id| {
                let others = found.works.iter().filter(|(p, item)| item == id && *p != part);
                let also =
                    others.filter_map(|(p, _)| PARTS.iter().find(|(id, _, _)| id == p)).map(|(_, role, _)| *role);
                Some(Work { item: self.library.item(*id)?, also: also.collect() })
            });
            let works: Vec<Work> = works.collect();
            if !works.is_empty() {
                out.push((heading, works));
            }
            seen.extend(new);
        }
        out
    }

    /// Who someone works with most, with how many things they share: two or more.
    pub fn company(&self, person: &Item) -> Vec<(&Item, usize)> {
        let Some(found) = &person.person else { return Vec::new() };
        let mut items: Vec<ItemId> = found.works.iter().map(|(_, item)| *item).collect();
        items.sort();
        items.dedup();
        let shared = |other: &&Item| {
            let works = &other.person.as_ref()?.works;
            let count = items.iter().filter(|i| works.iter().any(|(_, w)| w == *i)).count();
            Some((other.id, count)).filter(|(_, n)| *n > 1)
        };
        let others = self.library.people().iter().filter(|p| p.id != person.id);
        let mut found: Vec<(ItemId, usize)> = others.filter_map(|p| shared(&p)).collect();
        found.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
        found.into_iter().take(COMPANY).filter_map(|(id, n)| Some((self.library.item(id)?, n))).collect()
    }

    /// Makes two people one, and offers to undo it.
    pub fn merge_people(&mut self, into: ItemId, from: ItemId) {
        self.merger = None;
        self.close_editor();
        let name = |s: &App, id| s.library.item(id).map(|i| i.title().to_owned()).unwrap_or_default();
        let (kept, joined) = (name(self, into), name(self, from));
        if let Some(before) = self.keep(|l| l.merge_people(into, from)) {
            self.library_changed();
            self.offer_undo(format!("“{joined}” and “{kept}” are one person now."), vec![before]);
        }
    }

    /// Takes a name away from someone again.
    pub fn separate(&mut self, person: ItemId, key: &str, shown: &str) {
        if let Some(before) = self.keep(|l| l.separate(person, key)) {
            self.library_changed();
            self.offer_undo(format!("“{shown}” is somebody else now."), vec![before]);
        }
    }

    /// Says something is by a namesake.
    pub fn set_apart(&mut self, person: ItemId, item: ItemId) {
        let title = self.library.item(item).map(|i| i.title().to_owned()).unwrap_or_default();
        if let Some(before) = self.keep(|l| l.set_apart(person, item)) {
            self.library_changed();
            self.offer_undo(format!("“{title}” is by somebody else of the same name now."), vec![before]);
        }
    }

    /// Makes a view of everyone, the first time there's anyone. Someone who deletes it doesn't want
    /// it back.
    pub(super) fn welcome_people(&mut self) {
        if self.prefs.people || self.library.people().is_empty() {
            return;
        }
        self.prefs.people = true;
        self.prefs.save();
        if self.views.iter().any(|v| v.types == [ItemType::Person]) {
            return;
        }
        let mut view = View::new(ItemType::Person.plural(), [ItemType::Person]);
        let property = veta_core::property::id::WORKS.into();
        view.sorts = vec![Sort { property, direction: Direction::Desc }];
        self.keep(|l| l.save_view(view.clone()));
        // What each view counts is worked out right after this.
        self.views.push(view);
    }
}
