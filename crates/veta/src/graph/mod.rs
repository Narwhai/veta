//! The graph: who had a part in what. People are joined to the things that name them, so two
//! things by the same people sit together, and whoever crosses from films to music stands between
//! them.
//!
//! [`layout`] places the nodes, and [`state`] runs it off the UI thread and keeps the result beside
//! the library. Both are from Peri's artist graph.

pub mod layout;
pub mod state;

use std::collections::{BTreeSet, HashMap};

use veta_core::item::{Item, ItemId};
use veta_core::property::ItemType;
use veta_core::{Library, PARTS, name_key};

/// What the graph shows of the library.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scope {
    /// Types of things that are left out.
    pub types: BTreeSet<ItemType>,
    /// Parts people have in things that are left out, by property.
    pub parts: BTreeSet<&'static str>,
    /// Everyone, and not only those with a part in two things or more.
    pub everyone: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub id: ItemId,
    pub name: String,
    pub item_type: ItemType,
    /// How many others it's joined to.
    pub degree: u32,
}

impl Node {
    /// What the layout's cache knows it by.
    pub fn key(&self) -> String {
        self.id.to_string()
    }

    pub fn is_person(&self) -> bool {
        self.item_type == ItemType::Person
    }
}

/// Someone's part in something.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edge {
    pub from: u32,
    pub to: u32,
    /// Every part they had, by its place in [`PARTS`].
    pub parts: Vec<usize>,
}

/// Node and edge order follows the library's, so the same library always makes the same graph.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Model {
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    /// The types and parts there are to show, whether or not they're left out.
    pub types: BTreeSet<ItemType>,
    pub parts: BTreeSet<usize>,
    index: HashMap<String, u32>,
}

impl Model {
    pub fn build(library: &Library, scope: &Scope) -> Model {
        let mut model = Model::default();
        for person in library.people() {
            let Some(works) = person.person.as_ref().map(|p| &p.works) else { continue };
            let mut joined: Vec<(&Item, Vec<usize>)> = Vec::new();
            for (part, item) in works {
                let Some(item) = library.item(*item) else { continue };
                let Some(at) = PARTS.iter().position(|(p, _, _)| p == part) else { continue };
                model.types.insert(item.item_type);
                model.parts.insert(at);
                if scope.types.contains(&item.item_type) || scope.parts.contains(part) {
                    continue;
                }
                match joined.iter_mut().find(|(known, _)| known.id == item.id) {
                    Some((_, parts)) => parts.push(at),
                    None => joined.push((item, vec![at])),
                }
            }
            if joined.is_empty() || (joined.len() < 2 && !scope.everyone) {
                continue;
            }
            let from = model.node(person);
            for (item, parts) in joined {
                let to = model.node(item);
                model.edges.push(Edge { from, to, parts });
                model.nodes[from as usize].degree += 1;
                model.nodes[to as usize].degree += 1;
            }
        }
        model
    }

    fn node(&mut self, item: &Item) -> u32 {
        let next = self.nodes.len() as u32;
        let at = *self.index.entry(item.id.to_string()).or_insert(next);
        if at == next {
            let name = item.title().to_owned();
            self.nodes.push(Node { id: item.id, name, item_type: item.item_type, degree: 0 });
        }
        at
    }

    /// The node with this key.
    pub fn find(&self, key: &str) -> Option<usize> {
        self.index.get(key).map(|&n| n as usize)
    }

    /// The best match for what's typed: a name itself, else one that starts with it, else one that
    /// has it in it, whichever is joined to the most.
    pub fn search(&self, typed: &str) -> Option<usize> {
        let typed = name_key(typed);
        if typed.is_empty() {
            return None;
        }
        let best = |fits: &dyn Fn(&str) -> bool| {
            let found = self.nodes.iter().enumerate().filter(|(_, n)| fits(&name_key(&n.name)));
            found.max_by_key(|(i, n)| (n.degree, std::cmp::Reverse(*i))).map(|(i, _)| i)
        };
        best(&|n| n == typed).or_else(|| best(&|n| n.starts_with(&typed))).or_else(|| best(&|n| n.contains(&typed)))
    }

    /// The pairs that are joined: what the layout pulls together.
    pub fn links(&self) -> Vec<(u32, u32)> {
        let mut pairs: Vec<(u32, u32)> = self.edges.iter().map(|e| (e.from.min(e.to), e.from.max(e.to))).collect();
        pairs.sort_unstable();
        pairs.dedup();
        pairs
    }

    /// What a link says: "Edward Yang directed and wrote Yi Yi".
    pub fn sentence(&self, edge: &Edge) -> String {
        let (from, to) = (&self.nodes[edge.from as usize], &self.nodes[edge.to as usize]);
        let did: Vec<&str> = edge.parts.iter().map(|&p| DID[p]).collect();
        let did = match &did[..] {
            [all @ .., last] if !all.is_empty() => format!("{} and {last}", all.join(", ")),
            did => did.join(""),
        };
        format!("{} {did} {}", from.name, to.name)
    }

    /// Identifies what the layout depends on, so a kept one is used until that changes. The same in
    /// every run and build (FNV-1a).
    pub fn fingerprint(&self) -> u64 {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        let mut write = |bytes: &[u8]| {
            for &b in bytes {
                hash = (hash ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
            }
        };
        let mut keys: Vec<String> = self.nodes.iter().map(Node::key).collect();
        let mut pairs: Vec<String> =
            self.edges.iter().map(|e| format!("{}>{}", keys[e.from as usize], keys[e.to as usize])).collect();
        keys.sort_unstable();
        pairs.sort_unstable();
        keys.iter().chain(&pairs).for_each(|k| {
            write(k.as_bytes());
            write(&[0]);
        });
        hash
    }
}

/// What each of [`PARTS`] is as something done.
const DID: [&str; PARTS.len()] = [
    "directed",
    "created",
    "wrote",
    "made",
    "appears in",
    "wrote for",
    "shot",
    "composed for",
    "produced",
    "is a guest on",
    "read",
    "translated",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn people_join_the_things_that_name_them() {
        let dir = std::env::temp_dir().join(format!("veta-graph-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["Alien (Ridley Scott, 1979)", "Blade Runner (Ridley Scott, 1982)", "Heat (Michael Mann, 1995)"] {
            std::fs::write(dir.join(format!("{name}.mkv")), name).unwrap();
        }
        let mut library = Library::in_memory().unwrap();
        library.add_root(&dir).unwrap();
        let found = veta_core::scan::scan(&library.known().unwrap(), |_, _, _| true).unwrap();
        library.apply(found).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();

        let model = Model::build(&library, &Scope::default());
        let names: Vec<(&str, u32)> = model.nodes.iter().map(|n| (n.name.as_str(), n.degree)).collect();
        assert_eq!(names, [("Ridley Scott", 2), ("Blade Runner", 1), ("Alien", 1)], "Mann joins nothing to anything");
        assert_eq!(model.sentence(&model.edges[0]), "Ridley Scott directed Blade Runner");
        assert_eq!(model.search("runner"), Some(1));
        assert_eq!(model.fingerprint(), Model::build(&library, &Scope::default()).fingerprint());
        let all = Model::build(&library, &Scope { everyone: true, ..Scope::default() });
        assert_eq!((all.nodes.len(), all.edges.len()), (5, 3));
        assert_ne!(all.fingerprint(), model.fingerprint());
        let none = Model::build(&library, &Scope { parts: ["director"].into(), ..Scope::default() });
        assert!(none.nodes.is_empty() && none.parts.len() == 1, "it can still be turned on again");
    }
}
