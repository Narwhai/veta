//! What the app remembers about itself, in `prefs.json` in its config folder. What's about the
//! library is in the library.

use rune::prefs::Prefs as Store;
use rune::rune_json::Value as Json;
use veta_core::online::{Service, Titles};
use veta_core::query::ViewId;

use crate::app::Tab;
use crate::app::graph::Saved;
use crate::palette::{Appearance, Theme};
use crate::reader::Look;

/// How wide cards aim to be in a grid that hasn't its own size, in points.
pub const CARD_SIZE: f32 = 168.0;
pub const CARD_SIZES: std::ops::RangeInclusive<f32> = 110.0..=340.0;

pub struct Prefs {
    store: Store,
    pub theme: Theme,
    pub appearance: Appearance,
    pub tab: Tab,
    pub view: Option<ViewId>,
    /// Whether each service is asked, in the order of `Service::ALL`. `None` until someone has said.
    asked: [Option<bool>; 3],
    /// Which title films go by.
    pub titles: Titles,
    /// How books look when they're read.
    pub look: Look,
    /// How loud, from 0 to 1.
    pub volume: f32,
    /// Whether the queue shows beside the page and not over it.
    pub is_queue_pinned: bool,
    /// Where the graph looks, and what it shows.
    pub graph: Saved,
    /// Whether a view of everyone was made once.
    pub people: bool,
    /// The same of every highlight.
    pub highlights: bool,
    /// What words were highlighted in last.
    pub color: String,
    /// Someone's own key for TMDB, empty without one.
    pub tmdb_key: String,
}

impl Prefs {
    pub fn open() -> Prefs {
        Prefs::from(Store::open("veta"))
    }

    /// Nothing reaches the disk: tests and headless runs. They're mostly about the library, so
    /// that's where they start.
    pub fn memory() -> Prefs {
        Prefs { tab: Tab::Library, people: true, highlights: true, ..Prefs::from(Store::memory()) }
    }

    fn from(store: Store) -> Prefs {
        let text = |key: &str| match &store.get(key) {
            Some(Json::String(s)) => Some(s.clone()),
            _ => None,
        };
        let theme = text("theme").and_then(|id| Theme::ALL.into_iter().find(|t| t.id() == id)).unwrap_or_default();
        let appearance = text("appearance").and_then(|id| Appearance::ALL.into_iter().find(|a| a.id() == id));
        let view = text("view").and_then(|id| ViewId::parse(&id));
        let tab = text("tab").and_then(|id| Tab::ALL.into_iter().find(|t| t.id() == id)).unwrap_or_default();
        let asked = Service::ALL.map(|s| text(service_key(s)).map(|on| on == "on"));
        let (people, highlights) = (text("people").is_some(), text("highlights").is_some());
        let color = text("highlight_color").filter(|c| veta_core::COLORS.contains(&c.as_str()));
        let volume = text("volume").and_then(|v| v.parse().ok()).filter(|v| (0.0..=1.0).contains(v));
        let is_queue_pinned = text("queue").is_some_and(|q| q == "pinned");
        let graph = text("graph").map(|line| Saved::read(&line)).unwrap_or_default();
        let tmdb_key = text("tmdb_key").unwrap_or_default();
        let titles = text("titles").and_then(|id| Titles::ALL.into_iter().find(|t| t.id() == id)).unwrap_or_default();
        Prefs {
            tab,
            titles,
            theme,
            appearance: appearance.unwrap_or_default(),
            view,
            asked,
            look: text("look").and_then(|look| serde_json::from_str(&look).ok()).unwrap_or_default(),
            volume: volume.unwrap_or(0.8),
            is_queue_pinned,
            graph,
            people,
            highlights,
            color: color.unwrap_or_else(|| veta_core::COLORS[0].to_owned()),
            tmdb_key,
            store,
        }
    }

    /// Whether a service is asked, once someone has said.
    pub fn asks(&self, service: Service) -> Option<bool> {
        self.asked[service as usize]
    }

    pub fn ask(&mut self, service: Service, on: bool) {
        self.asked[service as usize] = Some(on);
    }

    /// Saves the current values. Losing one costs a click, so a failure is only worth a line.
    pub fn save(&mut self) {
        let mut entries = vec![("theme", self.theme.id().to_owned()), ("appearance", self.appearance.id().to_owned())];
        entries.push(("tab", self.tab.id().to_owned()));
        entries.extend(self.view.map(|v| ("view", v.to_string())));
        for service in Service::ALL {
            let on = self.asks(service);
            entries.extend(on.map(|on| (service_key(service), if on { "on" } else { "off" }.to_owned())));
        }
        entries.push(("titles", self.titles.id().to_owned()));
        entries.extend(self.people.then(|| ("people", "welcomed".to_owned())));
        entries.extend(self.highlights.then(|| ("highlights", "welcomed".to_owned())));
        entries.push(("highlight_color", self.color.clone()));
        entries.push(("graph", self.graph.line()));
        entries.push(("volume", self.volume.to_string()));
        entries.extend(serde_json::to_string(&self.look).ok().map(|look| ("look", look)));
        entries.push(("queue", if self.is_queue_pinned { "pinned" } else { "floating" }.to_owned()));
        entries.push(("tmdb_key", self.tmdb_key.clone()));
        for (key, value) in entries {
            if let Err(e) = self.store.set(key, &Json::String(value)) {
                eprintln!("Couldn't save preferences: {e}");
            }
        }
    }
}

/// What a service is for, which names its preference and its widgets.
pub fn service_key(service: Service) -> &'static str {
    match service {
        Service::Tmdb => "films",
        Service::MangaUpdates => "comics",
        Service::OpenLibrary => "books",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_set_is_there_the_next_time() {
        let mut prefs = Prefs::from(Store::memory());
        assert!(!prefs.people && !prefs.highlights);
        assert_eq!(prefs.color, veta_core::COLORS[0]);
        (prefs.people, prefs.highlights) = (true, true);
        (prefs.color, prefs.volume, prefs.tab) = ("Green".to_owned(), 0.25, Tab::Graph);
        prefs.look.size = 1.5;
        prefs.save();
        let again = Prefs::from(prefs.store);
        assert!(again.people && again.highlights, "a view that was deleted doesn't come back");
        assert_eq!((again.color.as_str(), again.volume, again.look.size), ("Green", 0.25, 1.5));
        assert!(again.tab == Tab::Graph);
    }
}
