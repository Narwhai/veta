//! A view's settings, and evaluating one over the library: filter, sort, then group.

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::filter::Group;
use crate::item::Item;
use crate::property::{Catalog, ItemType, PropertyId, id};
use crate::value::{Kind, PartialDate, Value, text_key};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    #[default]
    Asc,
    Desc,
}

impl Direction {
    fn apply(self, ord: Ordering) -> Ordering {
        match self {
            Direction::Asc => ord,
            Direction::Desc => ord.reverse(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sort {
    pub property: PropertyId,
    #[serde(default)]
    pub direction: Direction,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GroupBy {
    pub property: PropertyId,
    #[serde(default)]
    pub direction: Direction,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Layout {
    /// Covers.
    #[default]
    Grid,
    /// Rows and columns.
    Table,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ViewId(pub(crate) Uuid);

impl ViewId {
    /// Reads an id written with `Display`.
    pub fn parse(s: &str) -> Option<ViewId> {
        Uuid::parse_str(s).ok().map(ViewId)
    }
}

impl std::fmt::Display for ViewId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct View {
    pub id: ViewId,
    pub name: String,
    /// What it lists. Empty means every type, with series as one instead of all that's in them.
    #[serde(default)]
    pub types: Vec<ItemType>,
    #[serde(default)]
    pub layout: Layout,
    #[serde(default)]
    pub filter: Group,
    /// Applied in order; ties fall back to library order.
    #[serde(default)]
    pub sorts: Vec<Sort>,
    #[serde(default)]
    pub group_by: Option<GroupBy>,
    /// What a table shows after the title.
    #[serde(default)]
    pub columns: Vec<PropertyId>,
    /// Widths someone dragged columns to, in points. The rest size themselves.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub widths: BTreeMap<PropertyId, f32>,
    /// How wide a grid's cards aim to be, in points. `None` follows the app's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card_size: Option<f32>,
}

impl View {
    pub fn new(name: impl Into<String>, types: impl Into<Vec<ItemType>>) -> View {
        let types = types.into();
        let columns = match types[..] {
            [ItemType::Document] => vec![id::AUTHOR, id::YEAR, id::PAGES],
            [ItemType::Book] => vec![id::AUTHOR, id::YEAR, id::PUBLISHER],
            [ItemType::Episode] => vec![id::SERIES, id::SEASON, id::EPISODE],
            [ItemType::Show] => vec![id::YEAR, id::PARTS, id::PARTS_FINISHED],
            [ItemType::Comic] => vec![id::AUTHOR, id::PARTS, id::PARTS_FINISHED],
            [ItemType::Volume] => vec![id::SERIES, id::SERIES_NUMBER, id::PAGES],
            [ItemType::Album] => vec![id::ARTIST, id::YEAR, id::GENRE],
            [ItemType::Audiobook] => vec![id::AUTHOR, id::NARRATOR, id::DURATION],
            [ItemType::Person] => vec![id::ROLE, id::WORKS, id::BORN],
            [ItemType::Highlight] => vec![id::NOTE, id::BOOK, id::COLOR],
            [ItemType::Game] => vec![id::PLATFORM, id::PUBLISHER, id::REGION],
            [ItemType::Audio] => vec![id::ARTIST, id::DURATION, id::ADDED],
            [ItemType::Movie | ItemType::Video] => vec![id::YEAR, id::DURATION, id::RESOLUTION],
            _ => vec![id::TYPE, id::YEAR, id::ADDED],
        };
        View {
            id: ViewId(Uuid::now_v7()),
            name: name.into(),
            types,
            layout: Layout::default(),
            filter: Group::default(),
            sorts: Vec::new(),
            group_by: None,
            columns: columns.into_iter().map(PropertyId::from).collect(),
            widths: BTreeMap::new(),
            card_size: None,
        }
    }

    /// The same view again, as a new one.
    pub fn duplicate(&self, name: impl Into<String>) -> View {
        View { id: ViewId(Uuid::now_v7()), name: name.into(), ..self.clone() }
    }

    /// Fits the view to a property's new kind. Says whether that changed it.
    pub(crate) fn fit_kind(&mut self, property: &PropertyId, kind: Kind) -> bool {
        let mut changed = self.filter.fit_kind(property, kind);
        // Notes have no order, and are nobody else's.
        if kind == Kind::Notes {
            let sorts = self.sorts.len();
            self.sorts.retain(|s| s.property != *property);
            changed |= self.sorts.len() < sorts;
            changed |= self.group_by.take_if(|g| g.property == *property).is_some();
        }
        changed
    }

    pub fn uses(&self, property: &PropertyId) -> bool {
        self.columns.contains(property)
            || self.filter.uses(property)
            || self.sorts.iter().any(|s| s.property == *property)
            || self.group_by.as_ref().is_some_and(|g| g.property == *property)
    }
}

/// One section of a grouped view.
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    /// `None` for the items that have no value for the grouped property.
    pub value: Value,
    pub title: String,
    /// Indices into the items, sorted.
    pub items: Vec<usize>,
}

/// A view evaluated over the library.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Evaluated {
    /// Every matching item, once, in order: sorted, and by section when grouped.
    pub order: Vec<usize>,
    /// Empty when the view isn't grouped.
    pub sections: Vec<Section>,
}

/// Applies `view` and a search to `items`, which are in library order. Every word of the search
/// has to appear in the title or one of the view's columns.
pub fn evaluate(view: &View, catalog: &Catalog, items: &[Item], search: &str) -> Evaluated {
    let words: Vec<String> = search.split_whitespace().map(str::to_lowercase).collect();
    let mut order: Vec<usize> = (0..items.len())
        .filter(|&i| {
            let item = &items[i];
            // What's in a series is only listed where it's asked for by type, and so are people and
            // highlights.
            (if view.types.is_empty() {
                item.parent.is_none() && item.person.is_none() && item.highlight.is_none()
            } else {
                view.types.contains(&item.item_type)
            }) && view.filter.matches(catalog, item)
                && item.matches(catalog, &view.columns, &words)
        })
        .collect();
    // Stable, so ties keep library order.
    order.sort_by(|&a, &b| {
        view.sorts.iter().fold(Ordering::Equal, |ord, sort| {
            let value = |i: usize| items[i].value(sort.property.as_str());
            ord.then_with(|| none_last(value(a), value(b), sort.direction))
        })
    });
    let property = view.group_by.as_ref().and_then(|g| Some((catalog.get(&g.property)?, g.direction)));
    let Some((property, direction)) = property else {
        return Evaluated { order, sections: Vec::new() };
    };
    let mut sections: Vec<Section> = Vec::new();
    let mut index: HashMap<GroupKey, usize> = HashMap::new();
    for &i in &order {
        for value in group_values(items[i].value(property.id.as_str()), property.kind) {
            let at = *index.entry(GroupKey::of(&value)).or_insert_with(|| {
                let title = match &value {
                    Value::None => format!("No {}", property.name.to_lowercase()),
                    v => property.kind.display(v),
                };
                sections.push(Section { value, title, items: Vec::new() });
                sections.len() - 1
            });
            sections[at].items.push(i);
        }
    }
    sections.sort_by(|a, b| none_last(&a.value, &b.value, direction));
    // An item in several groups comes once, in its first.
    let mut seen = vec![false; items.len()];
    let order = sections
        .iter()
        .flat_map(|s| s.items.iter().copied())
        .filter(|&i| !std::mem::replace(&mut seen[i], true))
        .collect();
    Evaluated { order, sections }
}

/// The values an item groups under: one per list item, `None` alone when it has none.
fn group_values(value: &Value, kind: Kind) -> Vec<Value> {
    match value {
        Value::List(items) => items.iter().cloned().map(Value::Text).collect(),
        // Exact lengths and sizes would make a group per file.
        Value::Number(n) if kind == Kind::Duration => vec![Value::Number((n / 60.0).floor() * 60.0)],
        Value::Number(n) if kind == Kind::Size => vec![Value::Number((n / 1e9).floor() * 1e9)],
        v => vec![v.clone()],
    }
}

/// What makes two values one group: text ignoring case, numbers by their bits.
#[derive(PartialEq, Eq, Hash)]
enum GroupKey {
    None,
    Text(String),
    Number(u64),
    Date(PartialDate),
}

impl GroupKey {
    fn of(v: &Value) -> GroupKey {
        match v {
            Value::None => GroupKey::None,
            Value::Text(_) | Value::List(_) => {
                GroupKey::Text(v.texts().iter().map(|s| text_key(s)).collect::<Vec<_>>().join("\u{1f}"))
            }
            Value::Number(n) => GroupKey::Number(n.to_bits()),
            Value::Date(d) => GroupKey::Date(*d),
        }
    }
}

/// Sorts by `direction`, with items missing the value last either way.
fn none_last(a: &Value, b: &Value, direction: Direction) -> Ordering {
    match (a.is_none(), b.is_none()) {
        (false, false) => direction.apply(a.compare(b)),
        _ => a.compare(b),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item::tests::item;
    use crate::query::{Condition, Conjunction, Node, Operator};

    fn library() -> Vec<Item> {
        use ItemType::{Book, Movie};
        vec![
            item(
                Movie,
                &[("title", &["Alien"]), ("year", &["1979"]), ("genre", &["Horror", "SF"]), ("duration", &["7020.4"])],
            ),
            item(
                Book,
                &[
                    ("title", &["Dune"]),
                    ("published", &["1965-08"]),
                    ("genre", &["sf"]),
                    ("author", &["Frank Herbert"]),
                ],
            ),
            item(Movie, &[("title", &["Stalker"]), ("year", &["1979"]), ("duration", &["9720"])]),
            item(Book, &[("title", &["Zone"]), ("author", &["Ann", "Bo"]), ("published", &["2008-08-20"])]),
        ]
    }

    fn cond(property: &str, op: Operator, value: &str) -> Node {
        Node::Condition(Condition { property: property.into(), op, value: value.into() })
    }

    fn run(view: &View, search: &str) -> Vec<String> {
        let lib = library();
        evaluate(view, &Catalog::default(), &lib, search).order.iter().map(|&i| lib[i].title().to_owned()).collect()
    }

    fn filtered(children: Vec<Node>) -> Vec<String> {
        let mut view = View::new("v", []);
        view.filter.children = children;
        run(&view, "")
    }

    #[test]
    fn a_view_lists_its_types_in_library_order() {
        assert_eq!(run(&View::new("All", []), ""), ["Alien", "Dune", "Stalker", "Zone"]);
        assert_eq!(run(&View::new("Books", [ItemType::Book]), ""), ["Dune", "Zone"]);
    }

    #[test]
    fn conditions_combine_in_nested_groups() {
        let either = Group {
            conjunction: Conjunction::Or,
            children: vec![cond("genre", Operator::Has, "SF"), cond("author", Operator::Has, "ann")],
        };
        let mut view = View::new("v", []);
        view.filter.children = vec![cond("year", Operator::Lt, "2000"), Node::Group(either)];
        assert_eq!(run(&view, ""), ["Alien", "Dune"], "a book's year comes from its date");
        view.filter.conjunction = Conjunction::Not;
        assert_eq!(run(&view, ""), Vec::<String>::new());
    }

    #[test]
    fn unfinished_unreadable_and_orphaned_conditions_filter_nothing() {
        let conditions = vec![
            cond("genre", Operator::Has, " "),
            cond("year", Operator::Gt, "19x"),
            cond("deleted-one", Operator::Is, "x"),
        ];
        assert_eq!(filtered(conditions).len(), 4);
        let Node::Condition(c) = cond("year", Operator::Gt, "19x") else { unreachable!() };
        assert!(c.is_invalid(&Catalog::default()));
    }

    #[test]
    fn a_filter_is_edited_by_path() {
        let catalog = Catalog::default();
        let year = catalog.find("year").unwrap();
        let mut root = Group { children: vec![cond("genre", Operator::Has, "SF")], ..Group::default() };
        root.children.push(Node::Group(Group {
            conjunction: Conjunction::Or,
            children: vec![Node::Condition(Condition::new(year))],
        }));
        let Some(Node::Condition(c)) = root.node_mut(&[1, 0]) else { panic!("a condition") };
        assert_eq!((c.op, c.value.as_str()), (Operator::Is, ""));
        (c.op, c.value) = (Operator::Ge, "2000".into());
        assert_eq!((root.summary(&catalog).as_str(), root.condition_count()), ("Genre has SF and (Year ≥ 2000)", 2));
        let Some(Node::Condition(c)) = root.node_mut(&[1, 0]) else { panic!("a condition") };
        c.set_property(catalog.find("Author").unwrap());
        assert_eq!(c.op, Operator::Has, "a list has no ≥");
        assert!(root.group_mut(&[0]).is_none() && root.remove(&[4]).is_none());
        assert!(root.remove(&[1, 0]).is_some() && root.group_mut(&[1]).unwrap().children.is_empty());
    }

    #[test]
    fn missing_values_are_empty_and_only_match_is_not() {
        assert_eq!(filtered(vec![cond("genre", Operator::IsEmpty, "")]), ["Stalker", "Zone"]);
        assert_eq!(filtered(vec![cond("duration", Operator::IsNot, "1:57:00")]), ["Dune", "Stalker", "Zone"]);
        assert_eq!(filtered(vec![cond("duration", Operator::Gt, "2:00:00")]), ["Stalker"]);
    }

    #[test]
    fn a_year_covers_the_dates_in_it() {
        assert_eq!(filtered(vec![cond("published", Operator::Is, "1965")]), ["Dune"]);
        assert_eq!(filtered(vec![cond("published", Operator::Is, "2008-08")]), ["Zone"]);
        assert_eq!(filtered(vec![cond("published", Operator::Gt, "2008")]), Vec::<String>::new());
        assert_eq!(filtered(vec![cond("published", Operator::Ge, "2008")]), ["Zone"]);
        assert_eq!(filtered(vec![cond("published", Operator::Le, "1965")]), ["Dune"]);
    }

    #[test]
    fn sorts_apply_in_order_with_missing_values_last_both_ways() {
        let mut view = View::new("v", []);
        let sort = |property: &str, direction| Sort { property: property.into(), direction };
        view.sorts = vec![sort("duration", Direction::Desc)];
        assert_eq!(run(&view, ""), ["Stalker", "Alien", "Dune", "Zone"]);
        view.sorts = vec![sort("year", Direction::Desc), sort("title", Direction::Desc)];
        assert_eq!(run(&view, ""), ["Zone", "Stalker", "Alien", "Dune"]);
    }

    #[test]
    fn grouping_by_a_list_puts_an_item_under_each_value_and_lists_it_once() {
        let lib = library();
        let mut view = View::new("v", []);
        view.group_by = Some(GroupBy { property: "genre".into(), direction: Direction::Asc });
        let result = evaluate(&view, &Catalog::default(), &lib, "");
        let groups: Vec<(&str, usize)> = result.sections.iter().map(|s| (s.title.as_str(), s.items.len())).collect();
        assert_eq!(groups, [("Horror", 1), ("SF", 2), ("No genre", 2)]);
        assert_eq!(result.order, [0, 1, 2, 3]);
    }

    #[test]
    fn search_reads_the_title_and_the_columns() {
        let view = View::new("Books", [ItemType::Book]);
        assert_eq!(run(&view, "herb DUNE"), ["Dune"]);
        assert_eq!(run(&view, "bo zone"), ["Zone"]);
        assert!(run(&view, "horror").is_empty());
    }
}
