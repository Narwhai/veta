//! What the Home tab shows. It's worked out when the library changes, not each time it's drawn.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};

use rune::{Live, Tx};
use veta_core::item::Item;
use veta_core::property::{ItemType, PropertyId, id};
use veta_core::query::{Condition, Node, Operator, View};
use veta_core::value::{PartialDate, Value, text_key};
use veta_core::{Library, has_status};

use super::{App, Page};

/// How many things a row of cards has.
const IN_A_ROW: usize = 20;
/// How many names a list of the most common has.
const LISTED: usize = 8;

/// Home's rows of cards that scroll sideways.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Strip {
    Continued,
    Opened,
    Added,
}

impl Strip {
    pub const ALL: [Strip; 3] = [Strip::Continued, Strip::Opened, Strip::Added];

    pub fn key(self) -> &'static str {
        match self {
            Strip::Continued => "strip-continued",
            Strip::Opened => "strip-opened",
            Strip::Added => "strip-added",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Strip::Continued => "Continue",
            Strip::Opened => "Recently opened",
            Strip::Added => "Recently added",
        }
    }
}

/// Everything in the library with one thing in common.
#[derive(Clone, Debug, PartialEq)]
pub enum Shelf {
    /// A value of a property that holds text: a director, a genre.
    Value(PropertyId, String),
    /// By the year it starts in.
    Decade(u32),
}

impl Shelf {
    pub fn title(&self) -> String {
        match self {
            Shelf::Value(_, value) => value.clone(),
            Shelf::Decade(year) => format!("{year}s"),
        }
    }

    pub fn holds(&self, item: &Item) -> bool {
        match self {
            Shelf::Value(property, value) => {
                item.value(property.as_str()).texts().iter().any(|v| text_key(v) == text_key(value))
            }
            Shelf::Decade(start) => decade(item) == Some(*start),
        }
    }

    /// A view that lists the same.
    pub fn view(&self) -> View {
        let is = |property: PropertyId, op, value| Node::Condition(Condition { property, op, value });
        let mut view = View::new(self.title(), []);
        view.filter.children = match self {
            Shelf::Value(property, value) => vec![is(property.clone(), Operator::Has, value.clone())],
            Shelf::Decade(start) => vec![
                is(id::YEAR.into(), Operator::Ge, start.to_string()),
                is(id::YEAR.into(), Operator::Lt, (start + 10).to_string()),
            ],
        };
        view
    }
}

/// The most common values of something, with how many items have each.
pub struct Top {
    pub title: &'static str,
    pub entries: Vec<(Shelf, usize)>,
}

/// Items are by index into the library's.
pub struct Home {
    /// In progress, the one opened last first.
    pub continued: Vec<usize>,
    /// The others, the last first.
    pub opened: Vec<usize>,
    pub added: Vec<usize>,
    /// Films, shows, books or comics nobody has started, shuffled.
    pub picks: Vec<usize>,
    /// The kinds there's something to pick from.
    pub pickable: Vec<ItemType>,
    pub pick: ItemType,
    seed: u64,
    /// Labels and figures.
    pub totals: Vec<(&'static str, String)>,
    pub tops: Vec<Top>,
    /// How far each strip is scrolled, and its width.
    pub strips: [Live<[f32; 2]>; 3],
    pub scroll: Live<f32>,
}

impl Home {
    pub(super) fn new() -> Home {
        Home {
            continued: Vec::new(),
            opened: Vec::new(),
            added: Vec::new(),
            picks: Vec::new(),
            pickable: Vec::new(),
            pick: ItemType::Movie,
            seed: 1,
            totals: Vec::new(),
            tops: Vec::new(),
            strips: std::array::from_fn(|_| Live::new([0.0; 2])),
            scroll: Live::new(0.0),
        }
    }

    pub fn items(&self, strip: Strip) -> &[usize] {
        match strip {
            Strip::Continued => &self.continued,
            Strip::Opened => &self.opened,
            Strip::Added => &self.added,
        }
    }

    pub(super) fn update(&mut self, library: &Library) {
        // Episodes and volumes are their series'.
        let items = library.items();
        /// The items for which `rank` has a value, the highest first.
        fn ranked<T: Ord>(items: &[Item], rank: impl Fn(&Item) -> Option<T>) -> Vec<usize> {
            let mut found: Vec<(T, usize)> = items
                .iter()
                .enumerate()
                .filter(|(_, i)| i.parent.is_none())
                .filter_map(|(n, i)| Some((rank(i)?, n)))
                .collect();
            found.sort_by(|(a, _), (b, _)| b.cmp(a));
            found.into_iter().map(|(_, n)| n).take(IN_A_ROW).collect()
        }
        // A book that's heard again is still finished, but it's gone on with too.
        let is_begun = |i: &Item| has_status(i, IN_PROGRESS) || i.place.is_some();
        self.continued = ranked(items, |i| is_begun(i).then_some((i.opened, i.added)));
        // What's in progress is right above.
        self.opened = ranked(items, |i| i.opened.filter(|_| !is_begun(i)));
        self.added = ranked(items, |i| Some(i.added));

        let is_new = |i: &Item| {
            let status = i.value(id::STATUS);
            (status.is_none() || has_status(i, PLANNED)) && i.opened.is_none() && library.is_available(i)
        };
        let offered = [
            ItemType::Movie,
            ItemType::Show,
            ItemType::Book,
            ItemType::Comic,
            ItemType::Album,
            ItemType::Audiobook,
            ItemType::Game,
        ];
        self.pickable = offered.into_iter().filter(|t| items.iter().any(|i| i.item_type == *t && is_new(i))).collect();
        if let Some(first) = self.pickable.first().filter(|_| !self.pickable.contains(&self.pick)) {
            self.pick = *first;
        }
        let place = |i: &Item| BuildHasherDefault::<DefaultHasher>::default().hash_one((self.seed, i.id));
        self.picks = ranked(items, |i| (i.item_type == self.pick && is_new(i)).then(|| place(i)));

        self.totals = totals(items);
        self.tops = tops(items);
    }

    /// Another selection to pick from.
    fn shuffle(&mut self) {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        self.seed = now.map_or(self.seed.wrapping_add(1), |d| d.as_nanos() as u64);
    }
}

const PLANNED: &str = "Planned";
pub const IN_PROGRESS: &str = "In progress";
pub const FINISHED: &str = "Finished";

fn decade(item: &Item) -> Option<u32> {
    match item.value(id::YEAR) {
        Value::Number(year) if *year >= 1.0 => Some(*year as u32 / 10 * 10),
        _ => None,
    }
}

/// Every value of a property, by how many items have it.
fn counted(items: &[Item], property: &str) -> Vec<(String, usize)> {
    let mut counts: HashMap<String, (&str, usize)> = HashMap::new();
    for value in items.iter().filter(|i| i.parent.is_none()).flat_map(|i| i.value(property).texts()) {
        counts.entry(text_key(value)).or_insert((value, 0)).1 += 1;
    }
    let mut counts: Vec<(String, usize)> = counts.into_values().map(|(v, n)| (v.to_owned(), n)).collect();
    counts.sort_by(|(a, m), (b, n)| n.cmp(m).then_with(|| text_key(a).cmp(&text_key(b))));
    counts
}

fn totals(items: &[Item]) -> Vec<(&'static str, String)> {
    let of = |t: ItemType| items.iter().filter(|i| i.item_type == t).count();
    let is_watched = |i: &&Item| i.item_type.is_watched();
    let seconds: f64 = items.iter().filter(is_watched).filter_map(|i| i.main_file()?.seconds).sum();
    let finished = items.iter().filter(|i| i.parent.is_none() && has_status(i, FINISHED)).count();
    let figures = [
        ("Movies", of(ItemType::Movie)),
        ("Shows", of(ItemType::Show)),
        ("Videos", of(ItemType::Video)),
        ("Books", of(ItemType::Book)),
        ("Comics", of(ItemType::Comic)),
        ("Documents", of(ItemType::Document)),
        ("Albums", of(ItemType::Album)),
        ("Audiobooks", of(ItemType::Audiobook)),
        ("Games", of(ItemType::Game)),
        ("Hours to watch", (seconds / 3600.0).round() as usize),
        ("Directors", counted(items, id::DIRECTOR).len()),
        ("Authors", counted(items, id::AUTHOR).len()),
        ("Artists", counted(items, id::ARTIST).len()),
        ("Finished", finished),
    ];
    figures.into_iter().filter(|(_, n)| *n > 0).map(|(label, n)| (label, n.to_string())).collect()
}

fn tops(items: &[Item]) -> Vec<Top> {
    let of = |title, property: &str| {
        let entries = counted(items, property).into_iter().take(LISTED);
        Top { title, entries: entries.map(|(v, n)| (Shelf::Value(property.into(), v), n)).collect() }
    };
    let mut decades: HashMap<u32, usize> = HashMap::new();
    items.iter().filter(|i| i.parent.is_none()).filter_map(decade).for_each(|d| *decades.entry(d).or_default() += 1);
    let mut decades: Vec<(u32, usize)> = decades.into_iter().collect();
    decades.sort_by_key(|(d, _)| Reverse(*d));
    let decades = decades.into_iter().take(LISTED).map(|(d, n)| (Shelf::Decade(d), n)).collect();
    let tops = [
        of("Directors", id::DIRECTOR),
        of("Artists", id::ARTIST),
        of("Authors", id::AUTHOR),
        of("Countries", id::COUNTRY),
        of("Genres", id::GENRE),
        Top { title: "Decades", entries: decades },
    ];
    tops.into_iter().filter(|t| !t.entries.is_empty()).collect()
}

impl App {
    pub fn set_pick(&mut self, item_type: ItemType) {
        self.home.pick = item_type;
        self.home.update(&self.library);
    }

    pub fn shuffle_picks(&mut self) {
        self.home.shuffle();
        self.home.update(&self.library);
    }

    /// Scrolls a strip by about its width: back or forward.
    pub fn page_strip(&self, strip: Strip, forward: bool, tx: &mut Tx) {
        let [at, width] = self.home.strips[strip as usize].get();
        let by = (width * 0.85).max(100.0);
        let to = if forward { at + by } else { at - by };
        tx.scroll_to(strip.key(), to.max(0.0), 0.0);
    }

    /// Puts Home back where it was left.
    pub(super) fn restore_home(&self, tx: &mut Tx) {
        tx.scroll_to_instant("home-page", 0.0, self.home.scroll.get());
        for strip in Strip::ALL {
            tx.scroll_to_instant(strip.key(), self.home.strips[strip as usize].get()[0], 0.0);
        }
    }

    pub fn show_shelf(&mut self, shelf: Shelf) {
        self.go_to(Page::Shelf(shelf));
    }

    /// What's on a shelf, the oldest first.
    pub fn on_shelf(&self, shelf: &Shelf) -> Vec<usize> {
        let items = self.library.items();
        let mut found: Vec<usize> =
            (0..items.len()).filter(|&n| items[n].parent.is_none() && shelf.holds(&items[n])).collect();
        let from = |i: &Item| match (i.value(id::RELEASED), i.value(id::PUBLISHED), i.value(id::YEAR)) {
            (Value::Date(day), ..) | (_, Value::Date(day), _) => Some(day.start()),
            (.., Value::Number(year)) => PartialDate::parse(&(*year as u32).to_string()).map(PartialDate::start),
            _ => None,
        };
        // Stable, so a day's are in library order.
        found.sort_by_key(|&n| from(&items[n]).map_or((1, 0), |at| (0, at)));
        found
    }

    /// Makes a view of a shelf and shows it.
    pub fn keep_shelf(&mut self, shelf: &Shelf, tx: &mut Tx) {
        let mut view = shelf.view();
        view.name = self.free_name(&view.name);
        self.add_view(view, tx);
    }
}
