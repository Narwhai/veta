//! Themes: named colour palettes with a light and a dark mode, and the appearance that picks one.
//! They're Peri's, so the two look like one family.

use rune::Color;
use rune::color::srgb_decode;
use serde::{Deserialize, Serialize};
use veta_core::property::ItemType;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub dark: bool,
    /// Window background.
    pub bg: Color,
    /// Raised surfaces: the sidebar.
    pub bg2: Color,
    /// Borders, tracks, hover and selection fills.
    pub ui: Color,
    /// Strong UI strokes.
    pub ui2: Color,
    /// Tinted UI accent.
    pub ui3: Color,
    pub tx: Color,
    pub tx2: Color,
    pub tx3: Color,
    pub red: Color,
    /// The app's accent: buttons, toggles, focus.
    pub accent: Color,
    /// Text and icons drawn on an `accent` fill.
    pub on_accent: Color,
    /// The selected option of a segmented control.
    pub selected: Color,
    /// The track behind a segmented control's options, and their hover.
    pub track: Color,
    /// The Home, Library and Graph tabs' icons.
    pub tabs: [Color; 3],
}

/// What words are marked with, in the order of [`veta_core::COLORS`].
pub const HIGHLIGHTS: [u32; 5] = [0xfacc15, 0x4ade80, 0x60a5fa, 0xf472b6, 0xa78bfa];

/// `0xRRGGBB` in sRGB to Rune's linear colour.
fn rgb(hex: u32) -> Color {
    let channel = |shift: u32| srgb_decode(((hex >> shift) & 0xff) as f32 / 255.0);
    Color { r: channel(16), g: channel(8), b: channel(0), a: 1.0 }
}

impl Palette {
    /// A highlight's colour, by its place among them.
    pub fn highlight(&self, color: usize) -> Color {
        rgb(HIGHLIGHTS[color.min(HIGHLIGHTS.len() - 1)])
    }

    /// A type's own colour, for telling things apart on the graph.
    pub fn of_type(&self, item_type: ItemType) -> Color {
        let (dark, light) = match item_type {
            ItemType::Movie => (0x60a5fa, 0x2563eb),
            ItemType::Show | ItemType::Episode => (0x22d3ee, 0x0e7490),
            ItemType::Video => (0x818cf8, 0x4f46e5),
            ItemType::Book => (0xf59e0b, 0xb45309),
            ItemType::Audiobook => (0xfcd34d, 0xa16207),
            ItemType::Document => (0x94a3b8, 0x475569),
            ItemType::Comic | ItemType::Volume => (0xf472b6, 0xbe185d),
            ItemType::Album => (0x34d399, 0x047857),
            ItemType::Audio => (0xa3e635, 0x4d7c0f),
            ItemType::Game => (0xc084fc, 0x7e22ce),
            ItemType::Person => (0xa1a1aa, 0x52525b),
            ItemType::Highlight => (0xfacc15, 0xa16207),
        };
        rgb(if self.dark { dark } else { light })
    }

    /// A list value's chip colours: (fill, text), for every List property.
    pub fn list_chip(&self) -> (Color, Color) {
        // Lift the dark-mode label so it stays readable over the tinted fill.
        let ink = if self.dark { self.selected.mix(Color::WHITE, 0.14) } else { self.selected };
        (self.selected.alpha(0.14), ink)
    }

    /// The Bolis theme's palette in one mode: the Tone palette from `gray-color-scheme/color-palette.json`.
    fn bolis(dark: bool) -> Palette {
        if dark {
            Palette {
                dark,
                bg: rgb(0x0b0b0c),
                bg2: rgb(0x18191a),
                ui: rgb(0x2e3134),
                ui2: rgb(0x777d83),
                ui3: rgb(0x425d7e),
                tx: rgb(0xedeeef),
                tx2: rgb(0x98a0a5),
                tx3: rgb(0x6b6f74),
                red: rgb(0xe9434b),
                accent: rgb(0x3d85f3),
                on_accent: rgb(0x0b0b0c),
                selected: rgb(0x599b94),
                track: rgb(0x2e3134),
                tabs: [rgb(0xc7693c), rgb(0x3d85f3), rgb(0x9560fd)],
            }
        } else {
            Palette {
                dark,
                bg: rgb(0xedeeef),
                bg2: rgb(0xdee0e2),
                ui: rgb(0xc0c4c9),
                ui2: rgb(0x6d7279),
                ui3: rgb(0x7696be),
                tx: rgb(0x0b0b0c),
                tx2: rgb(0x4b5257),
                tx3: rgb(0x7c8085),
                red: rgb(0xc4182d),
                accent: rgb(0x155fca),
                on_accent: Color::WHITE,
                selected: rgb(0x2a6e67),
                track: rgb(0xc0c4c9),
                tabs: [rgb(0xa34918), rgb(0x155fca), rgb(0x8000fa)],
            }
        }
    }

    /// Peri. pairs warm off-white or charcoal surfaces with the original Ladder peridot accents (seeded from #93a043).
    fn peri(dark: bool) -> Palette {
        if dark {
            let bg = rgb(0x111110);
            Palette {
                dark,
                bg,
                bg2: rgb(0x1d1d1c),
                ui: rgb(0x424241),
                ui2: rgb(0x636362),
                ui3: rgb(0x4a5204),
                tx: rgb(0xaaaaa8),
                tx2: rgb(0x878786),
                tx3: rgb(0x636362),
                red: rgb(0xf0695d),
                accent: rgb(0x889601),
                on_accent: bg,
                selected: rgb(0x98a71e),
                track: rgb(0x424241),
                tabs: [rgb(0x889601); 3],
            }
        } else {
            let bg = rgb(0xf7f3eb);
            Palette {
                dark,
                bg,
                bg2: rgb(0xebe6dd),
                ui: rgb(0xb5b5b3),
                ui2: rgb(0x8a8a88),
                ui3: rgb(0xa2b147),
                tx: rgb(0x484847),
                tx2: rgb(0x646463),
                tx3: rgb(0x898987),
                red: rgb(0xb3261e),
                accent: rgb(0x5f6909),
                on_accent: bg,
                selected: rgb(0x515a06),
                track: rgb(0xb5b5b3),
                tabs: [rgb(0x5f6909); 3],
            }
        }
    }

    /// The Leftovers Ladder scales: n-3 for the page, teal for primary actions and
    /// magenta for selections, with neutral raised surfaces instead of the teal-tinted n-2 and
    /// neutral segmented controls, whose selected option is always magenta.
    fn leftovers(dark: bool) -> Palette {
        if dark {
            let bg = rgb(0x242627);
            let accent = rgb(0x55e1d1);
            let selected = rgb(0xfface6);
            Palette {
                dark,
                bg,
                bg2: rgb(0x303030),
                ui: rgb(0x60797c),
                ui2: rgb(0x87a0a2),
                ui3: rgb(0x19948a),
                tx: rgb(0xe2fcfe),
                tx2: rgb(0xb4cccf),
                tx3: rgb(0x87a0a2).mix(rgb(0xb4cccf), 0.2),
                red: rgb(0xffaaa2),
                accent,
                on_accent: bg,
                selected,
                track: rgb(0x747474),
                tabs: [rgb(0x24c8b7), accent, selected],
            }
        } else {
            let bg = rgb(0xfffaf6);
            let accent = rgb(0x005c57);
            let selected = rgb(0x8d136e);
            Palette {
                dark,
                bg,
                bg2: rgb(0xeeeae6),
                ui: rgb(0x859495),
                ui2: rgb(0x606e6f),
                ui3: rgb(0x15998e),
                tx: rgb(0x252f30),
                tx2: rgb(0x404d4e),
                tx3: rgb(0x606e6f).mix(rgb(0x404d4e), 0.2),
                red: rgb(0x861c17),
                accent,
                on_accent: bg,
                selected,
                track: rgb(0x94918d),
                tabs: [rgb(0x00786f), accent, selected],
            }
        }
    }
}

/// A named colour theme, with a light and a dark palette.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    Bolis,
    Peri,
    Leftovers,
}

impl Theme {
    pub const ALL: [Theme; 3] = [Theme::Bolis, Theme::Peri, Theme::Leftovers];

    /// The value saved in the preferences.
    pub fn id(self) -> &'static str {
        match self {
            Theme::Bolis => "bolis",
            Theme::Peri => "peri",
            Theme::Leftovers => "leftovers",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Theme::Bolis => "Bolis",
            Theme::Peri => "Peri.",
            Theme::Leftovers => "Leftovers",
        }
    }

    pub fn palette(self, dark: bool) -> Palette {
        match self {
            Theme::Bolis => Palette::bolis(dark),
            Theme::Peri => Palette::peri(dark),
            Theme::Leftovers => Palette::leftovers(dark),
        }
    }
}

/// Whether the app is light, dark, or follows the system.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Appearance {
    Light,
    Dark,
    #[default]
    System,
}

impl Appearance {
    pub const ALL: [Appearance; 3] = [Appearance::Light, Appearance::Dark, Appearance::System];

    /// The value saved in the preferences.
    pub fn id(self) -> &'static str {
        match self {
            Appearance::Light => "light",
            Appearance::Dark => "dark",
            Appearance::System => "system",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Appearance::Light => "Light",
            Appearance::Dark => "Dark",
            Appearance::System => "System",
        }
    }

    /// Whether to draw dark, given the system's setting.
    pub fn dark(self, system_dark: bool) -> bool {
        match self {
            Appearance::Light => false,
            Appearance::Dark => true,
            Appearance::System => system_dark,
        }
    }
}
