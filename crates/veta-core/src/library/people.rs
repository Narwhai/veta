//! People, and groups of them: everyone a book, a film or an album names. They're worked out from
//! those names each time, so a new film brings its cast. One is only stored once someone says
//! something about them, under an id made from their name, which stays the same until then.
//!
//! A name is one person's, whatever they did. TMDB numbers people, so two of the same name in films
//! are told apart. Anything else is for a person to say: that two names are one ([`SAME`]), or that
//! something is by a namesake ([`APART`]).

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use rusqlite::params;

use super::change::Before;
use super::{Library, Result, unix_now, write_edit};
use crate::item::{Item, ItemId, Metadata, Parts, Person};
use crate::online::{KEEP, PersonDetails, REFRESH, Role, Service, name_key};
use crate::property::{ItemType, PropertyId, id};
use crate::value::text_key;

/// What people do: the property that names them, what that makes them, and what heads the list of
/// it on their page. In the order that says most about someone.
pub const PARTS: [(&str, &str, &str); 12] = [
    (id::DIRECTOR, "Director", "Directed"),
    (id::CREATOR, "Creator", "Created"),
    (id::AUTHOR, "Author", "Wrote"),
    (id::ARTIST, "Artist", "Made"),
    (id::CAST, "Actor", "Appears in"),
    (id::WRITER, "Writer", "Wrote for"),
    (id::CINEMATOGRAPHER, "Cinematographer", "Shot"),
    (id::COMPOSER, "Composer", "Composed for"),
    (id::PRODUCER, "Producer", "Produced"),
    (id::GUEST, "Guest artist", "Guest on"),
    (id::NARRATOR, "Narrator", "Read"),
    (id::TRANSLATOR, "Translator", "Translated"),
];

/// Kept with a person's edits, and no properties: the other names that are theirs, and the things
/// that name a namesake.
const SAME: &str = "same_as";
const APART: &str = "apart";
/// How many of someone's other names are listed.
const OTHER_NAMES: usize = 8;

/// Someone named by something.
struct Mention {
    /// Their name's key, with what tells a namesake apart after a `#`.
    key: String,
    shown: String,
    part: &'static str,
    /// The thing, by its place among them.
    at: usize,
    number: Option<(Service, u64)>,
    picture: Option<String>,
}

/// The id of whoever goes by a key, the same in every library.
fn person_id(key: &str) -> ItemId {
    let hash = blake3::hash(format!("veta person {key}").as_bytes());
    let bytes: [u8; 16] = hash.as_bytes()[..16].try_into().expect("a hash is longer");
    ItemId(uuid::Builder::from_custom_bytes(bytes).into_uuid())
}

/// Whether a name is nobody's.
fn is_nobody(name: &str) -> bool {
    let nobody =
        ["various artists", "various", "unknown", "unknown artist", "[unknown]", "unknown author", "anonymous", "n/a"];
    nobody.contains(&text_key(name).as_str())
}

/// The names something has, by what they did.
pub(super) fn names(item: &Item) -> Vec<(&'static str, String)> {
    let of = |part: &'static str| item.value(part).texts().iter().map(move |name| (part, name.clone()));
    PARTS.iter().flat_map(|(part, _, _)| of(part)).filter(|(_, name)| !is_nobody(name)).collect()
}

/// The credit a name is from, for the number and the picture it brings.
fn credit(item: &Item, part: &str, name: &str) -> Option<(u64, Option<String>)> {
    let role = match part {
        id::DIRECTOR => Role::Director,
        id::CREATOR => Role::Creator,
        id::AUTHOR => Role::Author,
        id::ARTIST => Role::Artist,
        id::CAST => Role::Cast,
        id::WRITER => Role::Writer,
        id::CINEMATOGRAPHER => Role::Cinematographer,
        id::COMPOSER => Role::Composer,
        _ => return None,
    };
    let film = item.film()?;
    let of_role: Vec<_> = film.credits.iter().filter(|c| c.role == role && c.person > 0).collect();
    let named = of_role.iter().find(|c| name_key(&c.name) == name_key(name));
    // Open Library lists Sayaka Murata as 村田沙耶香. One name is the other when there's one of each.
    let only = || of_role.first().filter(|_| of_role.len() == 1 && item.value(part).texts().len() == 1);
    named.or_else(only).map(|c| (c.person, c.picture.clone()))
}

impl Library {
    /// Everyone the library names, in order.
    pub fn people(&self) -> &[Item] {
        &self.items[self.things..]
    }

    /// Everything there is with everyone after it. Where something is among the items is where it is
    /// here.
    pub fn all(&self) -> &[Item] {
        &self.items
    }

    /// Who a name on something is.
    pub fn person(&self, item: ItemId, name: &str) -> Option<&Item> {
        self.item(*self.named.get(&(name_key(name), item))?)
    }

    /// Works out who there is from what's in the library now, which goes first in `items`.
    pub(super) fn gather_people(&mut self) -> Result<()> {
        self.items.truncate(self.things);
        self.named.clear();
        let mut edits: HashMap<ItemId, Vec<(PropertyId, Vec<String>)>> = HashMap::new();
        let sql = "SELECT e.item, e.property, e.stored FROM edits e JOIN items i ON i.id = e.item WHERE i.type = ? ORDER BY e.id";
        let mut stmt = self.db.prepare(sql)?;
        let mut rows = stmt.query([ItemType::Person.code()])?;
        while let Some(row) = rows.next()? {
            let id = ItemId::parse(&row.get::<_, String>(0)?).ok_or("Unreadable item id")?;
            let stored = serde_json::from_str(&row.get::<_, String>(2)?)?;
            edits.entry(id).or_default().push((PropertyId::new(row.get::<_, String>(1)?), stored));
        }
        drop(rows);
        drop(stmt);
        let said = |id: ItemId, what: &str| -> Vec<String> {
            let own = edits.get(&id).into_iter().flatten().find(|(p, _)| p.as_str() == what);
            own.map(|(_, stored)| stored.clone()).unwrap_or_default()
        };
        // The people whose other names are known, by those names.
        let mut same: HashMap<String, ItemId> = HashMap::new();
        for id in edits.keys() {
            said(*id, SAME).into_iter().for_each(|key| _ = same.entry(key).or_insert(*id));
        }

        let mut mentions: Vec<Mention> = Vec::new();
        for (at, item) in self.items.iter().enumerate().filter(|(_, i)| i.parent.is_none()) {
            let service = item.film().map(|f| f.work.service());
            for (part, shown) in names(item) {
                let found = credit(item, part, &shown);
                let number = found.as_ref().and_then(|(number, _)| Some((service?, *number)));
                let picture = found.and_then(|(_, picture)| picture);
                mentions.push(Mention { key: name_key(&shown), shown, part, at, number, picture });
            }
        }
        // One name with two of TMDB's numbers is two people. The plain name goes to whoever has more
        // here, along with everything that has no number.
        let mut numbered: HashMap<&str, HashMap<u64, usize>> = HashMap::new();
        for m in &mentions {
            if let Some((Service::Tmdb, number)) = m.number {
                *numbered.entry(&m.key).or_default().entry(number).or_default() += 1;
            }
        }
        let main: HashMap<String, u64> = numbered
            .iter()
            .filter(|(_, numbers)| numbers.len() > 1)
            .filter_map(|(key, numbers)| {
                let most = numbers.iter().max_by_key(|(number, count)| (**count, std::cmp::Reverse(**number)))?;
                Some(((*key).to_owned(), *most.0))
            })
            .collect();
        for m in &mut mentions {
            let main = main.get(&m.key);
            if let (Some(main), Some((Service::Tmdb, number))) = (main, m.number)
                && number != *main
            {
                m.key = format!("{}#{number}", m.key);
            }
        }

        // Who each is, once what was said about them is counted in.
        let mut people: HashMap<ItemId, Vec<Mention>> = HashMap::new();
        let mut order: Vec<ItemId> = Vec::new();
        for mut m in mentions {
            let resolve = |key: &str| same.get(key).copied().unwrap_or_else(|| person_id(key));
            let item = self.items[m.at].id;
            let plain = name_key(&m.shown);
            let mut who = resolve(&m.key);
            if said(who, APART).contains(&format!("{}#{item}", m.key)) {
                m.key = format!("{}#{item}", m.key);
                who = resolve(&m.key);
            }
            self.named.insert((plain, item), who);
            people.entry(who).or_insert_with(|| {
                order.push(who);
                Vec::new()
            });
            people.get_mut(&who).expect("just made").push(m);
        }
        let kept = self.read_details()?;
        let mut found: Vec<Item> = Vec::new();
        for id in order {
            let mentions = people.remove(&id).unwrap_or_default();
            found.push(self.describe_person(id, &mentions, edits.remove(&id).unwrap_or_default(), &kept));
        }
        found.sort_by(Item::library_order);
        self.items.extend(found);
        Ok(())
    }

    fn describe_person(
        &self,
        id: ItemId,
        mentions: &[Mention],
        edits: Vec<(PropertyId, Vec<String>)>,
        kept: &HashMap<(Service, u64), PersonDetails>,
    ) -> Item {
        // The name most things have them by. A name of their own goes before one that was joined to it.
        let mut spelled: Vec<(&str, &str, usize)> = Vec::new();
        for m in mentions {
            match spelled.iter_mut().find(|(_, shown, _)| *shown == m.shown) {
                Some((_, _, count)) => *count += 1,
                None => spelled.push((&m.key, &m.shown, 1)),
            }
        }
        spelled.sort_by_key(|(key, _, count)| (person_id(key) != id, std::cmp::Reverse(*count)));
        let mut works: Vec<(&'static str, ItemId)> = Vec::new();
        for (part, _, _) in PARTS {
            let mut of: Vec<&Item> = mentions.iter().filter(|m| m.part == part).map(|m| &self.items[m.at]).collect();
            // The newest first, and what has no year last.
            of.sort_by_key(|i| std::cmp::Reverse(year(i)));
            of.iter().for_each(|i| {
                if !works.contains(&(part, i.id)) {
                    works.push((part, i.id));
                }
            });
        }
        let mut numbers: Vec<(Service, u64)> = Vec::new();
        for number in mentions.iter().filter_map(|m| m.number) {
            if !numbers.contains(&number) {
                numbers.push(number);
            }
        }
        // TMDB says the most about people, and MangaUpdates isn't asked about them.
        numbers.retain(|(service, _)| *service != Service::MangaUpdates);
        numbers.sort_by_key(|(service, _)| *service != Service::Tmdb);
        let details: Vec<&PersonDetails> = numbers.iter().filter_map(|n| kept.get(n)).collect();

        let mut said = Metadata::new();
        let title = spelled.first().map(|(_, shown, _)| (*shown).to_owned()).unwrap_or_default();
        let mut others: Vec<String> = Vec::new();
        let named = spelled.iter().skip(1).map(|(_, shown, _)| (*shown).to_owned());
        let known = details.iter().flat_map(|d| [d.name.clone()].into_iter().chain(d.also.iter().cloned()));
        for name in named.chain(known) {
            let is_new = |n: &String| text_key(n) != text_key(&name);
            if !name.is_empty() && is_new(&title) && others.iter().all(is_new) && others.len() < OTHER_NAMES {
                others.push(name);
            }
        }
        said.insert(id::TITLE.into(), vec![title]);
        if !others.is_empty() {
            said.insert(id::ALSO_KNOWN_AS.into(), others);
        }
        let things: HashSet<ItemId> = works.iter().map(|(_, item)| *item).collect();
        let types: BTreeSet<ItemType> = things.iter().filter_map(|t| self.item(*t)).map(|i| i.item_type).collect();
        let roles = PARTS.iter().filter(|(part, _, _)| works.iter().any(|(p, _)| p == part));
        let counted = Metadata::from([
            (id::ROLE.into(), roles.map(|(_, role, _)| (*role).to_owned()).collect()),
            (id::WORKS.into(), vec![things.len().to_string()]),
            (id::APPEARS_IN.into(), types.iter().map(|t| t.plural().to_owned()).collect()),
        ]);
        let added = things.iter().filter_map(|t| self.item(*t)).map(|i| i.added).min().unwrap_or_default();
        let portrait = details.iter().find_map(|d| d.picture.clone());
        let portrait = portrait.or_else(|| mentions.iter().find_map(|m| m.picture.clone()));
        let joined = spelled.iter().filter(|(key, _, _)| person_id(key) != id);
        let person = Person {
            works,
            portrait,
            page: details.iter().find_map(|d| d.page()).or_else(|| numbers.first().map(|(s, n)| s.person_page(*n))),
            joined: joined.map(|(key, shown, _)| ((*key).to_owned(), (*shown).to_owned())).collect(),
            numbers,
        };
        let online = details.iter().rev().fold(Metadata::new(), |mut all, d| {
            all.extend(d.metadata());
            all
        });
        let edits = edits.into_iter().filter(|(p, _)| ![SAME, APART].contains(&p.as_str())).collect();
        let parts = Parts { said, counted, edits, episode: Some(online), ..Parts::new(id, ItemType::Person, added) };
        let mut item = Item::resolve(&self.catalog, parts);
        item.person = Some(Arc::new(person));
        item
    }

    // What's said about them

    /// Makes two people one, under the first's name.
    pub fn merge_people(&mut self, into: ItemId, from: ItemId) -> Result<Before> {
        let (Some(into_item), Some(from_item)) = (self.item(into), self.item(from).filter(|_| into != from)) else {
            return Err("Choose two different people.".into());
        };
        if into_item.person.is_none() || from_item.person.is_none() {
            return Err("They aren't both people.".into());
        }
        // Everything the other goes by, and what was joined to it before.
        let mut keys = self.kept(into, SAME)?;
        let theirs = self.keys_of(from);
        for key in self.kept(from, SAME)?.into_iter().chain(theirs) {
            if !keys.contains(&key) && person_id(&key) != into {
                keys.push(key);
            }
        }
        // What was typed about the other goes along, where nothing was about this one.
        let mut changes = vec![(into, PropertyId::from(SAME), Some(keys)), (from, PropertyId::from(SAME), None)];
        for property in &from_item.edited {
            if !into_item.edited.contains(property) {
                changes.push((into, property.clone(), Some(self.kept(from, property.as_str())?)));
            }
        }
        self.say(changes)
    }

    /// Takes a name away from someone it was joined to.
    pub fn separate(&mut self, person: ItemId, key: &str) -> Result<Before> {
        let left: Vec<String> = self.kept(person, SAME)?.into_iter().filter(|k| k != key).collect();
        self.say(vec![(person, SAME.into(), (!left.is_empty()).then_some(left))])
    }

    /// Says something isn't by this person but by somebody else of the same name.
    pub fn set_apart(&mut self, person: ItemId, item: ItemId) -> Result<Before> {
        let mut apart = self.kept(person, APART)?;
        for key in self.keys_on(person, item) {
            let key = format!("{key}#{item}");
            if !apart.contains(&key) {
                apart.push(key);
            }
        }
        self.say(vec![(person, APART.into(), Some(apart))])
    }

    /// The keys of the names someone goes by.
    fn keys_of(&self, person: ItemId) -> Vec<String> {
        let works = self.item(person).and_then(|p| p.person.clone()).map(|p| p.works.clone()).unwrap_or_default();
        let items: HashSet<ItemId> = works.into_iter().map(|(_, item)| item).collect();
        let mut keys: Vec<String> = items.into_iter().flat_map(|item| self.keys_on(person, item)).collect();
        keys.sort();
        keys.dedup();
        keys
    }

    /// The keys something names someone by. A namesake's ends in what tells them apart.
    fn keys_on(&self, person: ItemId, item: ItemId) -> Vec<String> {
        let Some(found) = self.item(item) else { return Vec::new() };
        let mut keys = Vec::new();
        for (part, shown) in names(found) {
            let plain = name_key(&shown);
            if self.named.get(&(plain.clone(), item)) != Some(&person) {
                continue;
            }
            let number = credit(found, part, &shown).map(|(number, _)| format!("{plain}#{number}"));
            let own = [Some(format!("{plain}#{item}")), number].into_iter().flatten();
            let is_known = |key: &String| person_id(key) == person || self.is_joined(person, key);
            keys.push(own.into_iter().find(is_known).unwrap_or(plain));
        }
        keys.sort();
        keys.dedup();
        keys
    }

    fn is_joined(&self, person: ItemId, key: &str) -> bool {
        self.kept(person, SAME).is_ok_and(|keys| keys.iter().any(|k| k == key))
    }

    /// What's stored for a property of someone's.
    fn kept(&self, person: ItemId, property: &str) -> Result<Vec<String>> {
        let sql = "SELECT stored FROM edits WHERE item = ? AND property = ?";
        let mut stmt = self.db.prepare_cached(sql)?;
        let mut rows = stmt.query(params![person.to_string(), property])?;
        let stored: Option<String> = rows.next()?.map(|r| r.get(0)).transpose()?;
        Ok(stored.map(|s| serde_json::from_str(&s)).transpose()?.unwrap_or_default())
    }

    fn say(&mut self, changes: Vec<(ItemId, PropertyId, Option<Vec<String>>)>) -> Result<Before> {
        let mut before = Before::default();
        before.items = 1;
        let tx = self.db.transaction()?;
        for (item, property, stored) in changes {
            before.note(&tx, item, &property)?;
            match stored {
                Some(stored) => write_edit(&tx, item, &property, &stored)?,
                None => {
                    tx.execute(
                        "DELETE FROM edits WHERE item = ? AND property = ?",
                        params![item.to_string(), property.as_str()],
                    )?;
                }
            }
        }
        tx.commit()?;
        self.show_people()?;
        Ok(before)
    }

    /// The people who look like the same one: the same names in another order, or one that the other
    /// is known by.
    pub(super) fn like_person(&self, item: &Item) -> Vec<&Item> {
        let sorted = |name: &str| {
            let mut words: Vec<String> = name.split_whitespace().map(name_key).collect();
            words.sort();
            words.concat()
        };
        let names = |i: &Item| -> HashSet<String> {
            let others = i.value(id::ALSO_KNOWN_AS).texts().iter();
            others.chain([&i.title().to_owned()]).map(|n| sorted(n)).filter(|n| !n.is_empty()).collect()
        };
        let own = names(item);
        self.people().iter().filter(|other| other.id != item.id && !names(other).is_disjoint(&own)).collect()
    }

    // What others know about them

    /// Who to ask about someone and by which number, unless what they said is still fresh.
    pub fn person_due(&self, person: ItemId) -> Result<Vec<(Service, u64)>> {
        let Some(found) = self.item(person).and_then(|p| p.person.as_ref()) else { return Ok(Vec::new()) };
        let mut kept = self.cache.prepare("SELECT 1 FROM people WHERE service = ? AND id = ? AND fetched >= ?")?;
        let mut due = Vec::new();
        for (service, number) in &found.numbers {
            if !kept.exists(params![service.code(), *number as i64, unix_now() - REFRESH])? {
                due.push((*service, *number));
            }
        }
        Ok(due)
    }

    /// Keeps what a service said about someone. `None` is that it has nobody by that number.
    pub fn keep_person(&mut self, service: Service, number: u64, details: Option<&PersonDetails>) -> Result<()> {
        let body = serde_json::to_string(&details.cloned().unwrap_or_default())?;
        self.cache.execute(
            "INSERT OR REPLACE INTO people(service, id, fetched, body) VALUES (?,?,?,?)",
            params![service.code(), number as i64, unix_now(), body],
        )?;
        self.show_people()
    }

    fn read_details(&self) -> Result<HashMap<(Service, u64), PersonDetails>> {
        let mut stmt = self.cache.prepare("SELECT service, id, body FROM people WHERE fetched >= ?")?;
        let mut rows = stmt.query([unix_now() - KEEP])?;
        let mut out = HashMap::new();
        while let Some(row) = rows.next()? {
            let service = Service::from_code(&row.get::<_, String>(0)?);
            if let (Some(service), Ok(details)) = (service, serde_json::from_str(&row.get::<_, String>(2)?)) {
                out.insert((service, row.get::<_, i64>(1)? as u64), details);
            }
        }
        Ok(out)
    }

    /// Works people out again, and where everyone is.
    pub(super) fn show_people(&mut self) -> Result<()> {
        // They look things up by id as they're put together.
        self.items.truncate(self.things);
        self.place();
        self.gather_people()?;
        self.place();
        Ok(())
    }
}

/// The year something is from, for putting someone's works in order.
fn year(item: &Item) -> Option<u32> {
    use crate::value::Value;
    match (item.value(id::FIRST_PUBLISHED), item.value(id::YEAR)) {
        (Value::Number(year), _) | (_, Value::Number(year)) => Some(*year as u32),
        _ => None,
    }
}
