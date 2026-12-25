//! Filters: a group's conjunction (all, any or none of the following are true) over conditions
//! and nested groups.

use serde::{Deserialize, Serialize};

use crate::item::Item;
use crate::property::{Catalog, Property, PropertyId};
use crate::value::{Kind, Value, text_key};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Conjunction {
    #[default]
    And,
    Or,
    /// None of the following are true.
    Not,
}

impl Conjunction {
    pub const ALL: [Conjunction; 3] = [Conjunction::And, Conjunction::Or, Conjunction::Not];

    pub fn label(self) -> &'static str {
        match self {
            Conjunction::And => "All the following are true",
            Conjunction::Or => "Any of the following are true",
            Conjunction::Not => "None of the following are true",
        }
    }

    pub fn from_label(label: &str) -> Option<Conjunction> {
        Conjunction::ALL.into_iter().find(|c| c.label() == label)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Operator {
    Is,
    IsNot,
    Contains,
    DoesNotContain,
    StartsWith,
    EndsWith,
    /// For lists: one of the items is the value.
    Has,
    /// For lists: none of the items is the value.
    HasNot,
    Lt,
    Le,
    Gt,
    Ge,
    IsEmpty,
    IsNotEmpty,
}

impl Operator {
    /// The operators a kind offers, the first being the default.
    pub fn for_kind(kind: Kind) -> &'static [Operator] {
        use Operator::*;
        match kind {
            Kind::Text => &[Is, IsNot, Contains, DoesNotContain, StartsWith, EndsWith, IsEmpty, IsNotEmpty],
            Kind::Notes => &[Contains, DoesNotContain, IsEmpty, IsNotEmpty],
            Kind::List => &[Has, HasNot, Contains, DoesNotContain, IsEmpty, IsNotEmpty],
            Kind::Number | Kind::Duration | Kind::Size | Kind::Date | Kind::Time | Kind::DateTime => {
                &[Is, IsNot, Lt, Le, Gt, Ge, IsEmpty, IsNotEmpty]
            }
        }
    }

    pub fn label(self, kind: Kind) -> &'static str {
        use Operator::*;
        let dated = matches!(kind, Kind::Date | Kind::Time | Kind::DateTime);
        match self {
            Lt if dated => "is before",
            Le if dated => "is on or before",
            Gt if dated => "is after",
            Ge if dated => "is on or after",
            Is => "is",
            IsNot => "is not",
            Contains => "contains",
            DoesNotContain => "does not contain",
            StartsWith => "starts with",
            EndsWith => "ends with",
            Has => "has",
            HasNot => "does not have",
            Lt => "<",
            Le => "≤",
            Gt => ">",
            Ge => "≥",
            IsEmpty => "is empty",
            IsNotEmpty => "is not empty",
        }
    }

    pub fn from_label(kind: Kind, label: &str) -> Option<Operator> {
        Operator::for_kind(kind).iter().copied().find(|o| o.label(kind) == label)
    }

    /// Whether it compares against a value someone types.
    pub fn takes_value(self) -> bool {
        !matches!(self, Operator::IsEmpty | Operator::IsNotEmpty)
    }

    /// Whether it names one value exactly, so a renamed value has to be renamed here too.
    fn is_exact(self) -> bool {
        matches!(self, Operator::Is | Operator::IsNot | Operator::Has | Operator::HasNot)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Condition {
    pub property: PropertyId,
    pub op: Operator,
    /// As typed.
    pub value: String,
}

impl Condition {
    /// A condition on `property` that waits for its value.
    pub fn new(property: &Property) -> Condition {
        Condition { property: property.id.clone(), op: Operator::for_kind(property.kind)[0], value: String::new() }
    }

    /// Switches the property, keeping the operator when the new kind offers it.
    pub fn set_property(&mut self, property: &Property) {
        let ops = Operator::for_kind(property.kind);
        if !ops.contains(&self.op) {
            self.op = ops[0];
        }
        self.property = property.id.clone();
    }

    /// One line, such as "Year ≥ 2000".
    fn summary(&self, catalog: &Catalog) -> String {
        let Some(property) = catalog.get(&self.property) else { return "a deleted property".into() };
        let start = format!("{} {}", property.name, self.op.label(property.kind));
        match self.value.trim() {
            _ if !self.op.takes_value() => start,
            "" => format!("{start} …"),
            v => format!("{start} {v}"),
        }
    }

    /// Whether it's complete enough to filter by. One still waiting for its value, or on a
    /// property that no longer exists, matches everything.
    fn is_active(&self, catalog: &Catalog) -> bool {
        catalog.get(&self.property).is_some() && (!self.op.takes_value() || !self.value.trim().is_empty())
    }

    /// Whether the typed value can't be read for this property (a word where a year goes).
    pub fn is_invalid(&self, catalog: &Catalog) -> bool {
        self.is_active(catalog)
            && self.op.takes_value()
            && catalog.get(&self.property).is_some_and(|p| p.kind.parse(&self.value).is_none())
    }

    fn matches(&self, catalog: &Catalog, item: &Item) -> bool {
        let Some(property) = catalog.get(&self.property) else {
            return true;
        };
        let value = item.value(self.property.as_str());
        match self.op {
            Operator::IsEmpty => return value.is_none(),
            Operator::IsNotEmpty => return !value.is_none(),
            _ => {}
        }
        // A value that can't be read filters nothing out, so a half-typed number doesn't empty
        // the list.
        let Some(want) = property.kind.parse(&self.value) else {
            return true;
        };
        match want {
            Value::Text(_) | Value::List(_) => self.matches_text(value),
            Value::Number(want) => {
                let Value::Number(have) = value else {
                    return self.op == Operator::IsNot;
                };
                // Durations compare by whole seconds, as shown.
                let have = if property.kind == Kind::Duration { have.floor() } else { *have };
                self.in_range(have, want, want)
            }
            Value::Date(want) => {
                let Value::Date(have) = value else {
                    return self.op == Operator::IsNot;
                };
                // "2020" is every day of that year, so a date in it is 2020 and isn't after it.
                self.in_range(have.start() as f64, want.start() as f64, (want.end() - 1) as f64)
            }
            Value::None => true,
        }
    }

    /// Compares against the closed range from `first` to `last`, a single number being both.
    fn in_range(&self, have: f64, first: f64, last: f64) -> bool {
        match self.op {
            Operator::Is => (first..=last).contains(&have),
            Operator::IsNot => !(first..=last).contains(&have),
            Operator::Lt => have < first,
            Operator::Le => have <= last,
            Operator::Gt => have > last,
            Operator::Ge => have >= first,
            _ => false,
        }
    }

    fn matches_text(&self, value: &Value) -> bool {
        let want = text_key(&self.value);
        let any = |f: &dyn Fn(&str) -> bool| value.texts().iter().any(|s| f(&text_key(s)));
        match self.op {
            Operator::Is | Operator::Has => any(&|s| s == want),
            Operator::IsNot | Operator::HasNot => !any(&|s| s == want),
            Operator::Contains => any(&|s| s.contains(&want)),
            Operator::DoesNotContain => !any(&|s| s.contains(&want)),
            Operator::StartsWith => any(&|s| s.starts_with(&want)),
            Operator::EndsWith => any(&|s| s.ends_with(&want)),
            _ => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Node {
    Condition(Condition),
    Group(Group),
}

impl Node {
    fn is_active(&self, catalog: &Catalog) -> bool {
        match self {
            Node::Condition(c) => c.is_active(catalog),
            Node::Group(g) => g.children.iter().any(|n| n.is_active(catalog)),
        }
    }

    fn matches(&self, catalog: &Catalog, item: &Item) -> bool {
        match self {
            Node::Condition(c) => c.matches(catalog, item),
            Node::Group(g) => g.matches(catalog, item),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Group {
    pub conjunction: Conjunction,
    pub children: Vec<Node>,
}

impl Group {
    /// An empty group matches everything, whatever its conjunction, as an empty filter does.
    pub fn matches(&self, catalog: &Catalog, item: &Item) -> bool {
        let mut active = self.children.iter().filter(|n| n.is_active(catalog)).peekable();
        if active.peek().is_none() {
            return true;
        }
        match self.conjunction {
            Conjunction::And => active.all(|n| n.matches(catalog, item)),
            Conjunction::Or => active.any(|n| n.matches(catalog, item)),
            Conjunction::Not => !active.any(|n| n.matches(catalog, item)),
        }
    }

    /// The group as one line, such as "Year ≥ 2000 and (Genre has Jazz or …)".
    pub fn summary(&self, catalog: &Catalog) -> String {
        let parts: Vec<String> = self
            .children
            .iter()
            .map(|n| match n {
                Node::Condition(c) => c.summary(catalog),
                Node::Group(g) => format!("({})", g.summary(catalog)),
            })
            .collect();
        match self.conjunction {
            Conjunction::And => parts.join(" and "),
            Conjunction::Or => parts.join(" or "),
            Conjunction::Not => format!("not ({})", parts.join(" or ")),
        }
    }

    /// Conditions in this group and every group inside it.
    pub fn condition_count(&self) -> usize {
        let count = |n: &Node| match n {
            Node::Condition(_) => 1,
            Node::Group(g) => g.condition_count(),
        };
        self.children.iter().map(count).sum()
    }

    /// The node at `path`, each step an index into a group's children.
    pub fn node_mut(&mut self, path: &[usize]) -> Option<&mut Node> {
        let (&first, rest) = path.split_first()?;
        match (self.children.get_mut(first)?, rest) {
            (node, []) => Some(node),
            (Node::Group(g), rest) => g.node_mut(rest),
            (Node::Condition(_), _) => None,
        }
    }

    /// The group at `path`, this one when it's empty.
    pub fn group_mut(&mut self, path: &[usize]) -> Option<&mut Group> {
        if path.is_empty() {
            return Some(self);
        }
        match self.node_mut(path)? {
            Node::Group(g) => Some(g),
            Node::Condition(_) => None,
        }
    }

    pub fn remove(&mut self, path: &[usize]) -> Option<Node> {
        let (&last, parent) = path.split_last()?;
        let group = self.group_mut(parent)?;
        (last < group.children.len()).then(|| group.children.remove(last))
    }

    pub fn uses(&self, property: &PropertyId) -> bool {
        self.children.iter().any(|n| match n {
            Node::Condition(c) => c.property == *property,
            Node::Group(g) => g.uses(property),
        })
    }

    /// Has conditions on a property ask what its new kind can answer. Says whether any changed.
    pub(crate) fn fit_kind(&mut self, property: &PropertyId, kind: Kind) -> bool {
        self.children.iter_mut().fold(false, |changed, n| {
            changed
                | match n {
                    Node::Group(g) => g.fit_kind(property, kind),
                    Node::Condition(c) if c.property != *property => false,
                    Node::Condition(c) => {
                        let ops = Operator::for_kind(kind);
                        // The nearest there is: a list has what a text is.
                        let op = match c.op {
                            op if ops.contains(&op) => op,
                            Operator::Is if ops.contains(&Operator::Has) => Operator::Has,
                            Operator::IsNot if ops.contains(&Operator::HasNot) => Operator::HasNot,
                            Operator::Has if ops.contains(&Operator::Is) => Operator::Is,
                            Operator::HasNot if ops.contains(&Operator::IsNot) => Operator::IsNot,
                            Operator::IsNot | Operator::HasNot => Operator::DoesNotContain,
                            _ => ops[0],
                        };
                        std::mem::replace(&mut c.op, op) != op
                    }
                }
        })
    }

    /// Follows a renamed value in conditions that name it exactly. Says whether any did.
    pub(crate) fn rename_value(&mut self, property: &PropertyId, from: &str, to: &str) -> bool {
        self.children.iter_mut().fold(false, |changed, n| {
            changed
                | match n {
                    Node::Group(g) => g.rename_value(property, from, to),
                    Node::Condition(c) => {
                        let hit = c.property == *property && c.op.is_exact() && text_key(&c.value) == text_key(from);
                        if hit {
                            c.value = to.to_owned();
                        }
                        hit
                    }
                }
        })
    }
}
