//! What the app remembers about itself, in `prefs.json` in its config folder. What's about the
//! library is in the library.

use rune::prefs::Prefs as Store;
use rune::rune_json::Value as Json;
use veta_core::query::ViewId;

use crate::palette::{Appearance, Theme};

/// How wide cards aim to be in a grid that hasn't its own size, in points.
pub const CARD_SIZE: f32 = 168.0;
pub const CARD_SIZES: std::ops::RangeInclusive<f32> = 110.0..=340.0;

pub struct Prefs {
    store: Store,
    pub theme: Theme,
    pub appearance: Appearance,
    pub view: Option<ViewId>,
}

impl Prefs {
    pub fn open() -> Prefs {
        Prefs::from(Store::open("veta"))
    }

    /// Nothing reaches the disk: tests and headless runs.
    pub fn memory() -> Prefs {
        Prefs::from(Store::memory())
    }

    fn from(store: Store) -> Prefs {
        let text = |key: &str| match &store.get(key) {
            Some(Json::String(s)) => Some(s.clone()),
            _ => None,
        };
        let theme = text("theme").and_then(|id| Theme::ALL.into_iter().find(|t| t.id() == id)).unwrap_or_default();
        let appearance = text("appearance").and_then(|id| Appearance::ALL.into_iter().find(|a| a.id() == id));
        let view = text("view").and_then(|id| ViewId::parse(&id));
        Prefs { theme, appearance: appearance.unwrap_or_default(), view, store }
    }

    /// Saves the current values. Losing one costs a click, so a failure is only worth a line.
    pub fn save(&mut self) {
        let mut entries = vec![("theme", self.theme.id().to_owned()), ("appearance", self.appearance.id().to_owned())];
        entries.extend(self.view.map(|v| ("view", v.to_string())));
        for (key, value) in entries {
            if let Err(e) = self.store.set(key, &Json::String(value)) {
                eprintln!("Couldn't save preferences: {e}");
            }
        }
    }
}
