//! Icons on a 24-unit grid, after Lucide's (ISC). Most are Peri's.

use rune::Icon;

macro_rules! line_icon {
    ($id:ident, $name:literal, $($d:literal),+) => {
        pub static $id: Icon = Icon {
            name: $name,
            view: 24.0,
            body: concat!($("<path d=\"", $d, "\" stroke=\"currentColor\" stroke-width=\"1.8\" fill=\"none\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>"),+),
        };
    };
}

// What things are.
line_icon!(
    BOOK,
    "v-book",
    "M5 4.5 H17 A2 2 0 0 1 19 6.5 V20 H7 A2 2 0 0 1 5 18 Z",
    "M5 18 A2 2 0 0 1 7 16 H19",
    "M9 8.5 H15"
);
line_icon!(
    MOVIE,
    "v-movie",
    "M4 5 H20 V19 H4 Z",
    "M8 5 V19",
    "M16 5 V19",
    "M4 9.7 H8",
    "M4 14.3 H8",
    "M16 9.7 H20",
    "M16 14.3 H20"
);
line_icon!(EPISODE, "v-episode", "M3 8 H21 V20 H3 Z", "M8 3.5 L12 8 L16 3.5");
line_icon!(DOCUMENT, "v-document", "M6 3.5 H14 L18.5 8 V20.5 H6 Z", "M14 3.5 V8 H18.5", "M9 12.5 H15.5", "M9 16 H15.5");
line_icon!(COMIC, "v-comic", "M4 4 H20 V20 H4 Z", "M4 11 H20", "M13 4 V11", "M10 11 V20");
line_icon!(VIDEO, "v-video", "M3 6.5 H15.5 V17.5 H3 Z", "M15.5 11 L21 7.5 V16.5 L15.5 13");
line_icon!(
    ALBUM,
    "v-album",
    "M12 3.5 A8.5 8.5 0 1 0 12 20.5 A8.5 8.5 0 1 0 12 3.5 Z",
    "M12 9.5 A2.5 2.5 0 1 0 12 14.5 A2.5 2.5 0 1 0 12 9.5 Z"
);
line_icon!(AUDIOBOOK, "v-audiobook", "M4 19 V13 A8 8 0 0 1 20 13 V19", "M4 14 H8 V20 H4 Z", "M16 14 H20 V20 H16 Z");
line_icon!(
    GAME,
    "v-game",
    "M7 7 H17 A4.5 4.5 0 0 1 21.5 11.5 L21 17 A2.3 2.3 0 0 1 16.8 18 L15.5 15.5 H8.5 L7.2 18 A2.3 2.3 0 0 1 3 17 L2.5 11.5 A4.5 4.5 0 0 1 7 7 Z",
    "M8 9.5 V13.5",
    "M6 11.5 H10",
    "M15.5 11.5 V11.6",
    "M18 10.5 V10.6"
);
line_icon!(
    GRAPH,
    "v-graph",
    "M6 4.5 A2.5 2.5 0 1 0 6 9.5 A2.5 2.5 0 1 0 6 4.5 Z",
    "M18 7.5 A2.5 2.5 0 1 0 18 12.5 A2.5 2.5 0 1 0 18 7.5 Z",
    "M9 15.5 A2.5 2.5 0 1 0 9 20.5 A2.5 2.5 0 1 0 9 15.5 Z",
    "M8.4 7.7 L15.6 9.3",
    "M6.6 9.4 L8.3 15.6",
    "M16.3 11.8 L10.9 16.4"
);
line_icon!(
    PERSON,
    "v-person",
    "M12 4 A4 4 0 1 0 12 12 A4 4 0 1 0 12 4 Z",
    "M4.5 20.5 C4.5 16.5 8 14.5 12 14.5 C16 14.5 19.5 16.5 19.5 20.5"
);
line_icon!(AUDIO, "v-audio", "M4 10 V14", "M8 7 V17", "M12 4 V20", "M16 8 V16", "M20 10 V14");
line_icon!(
    EVERYTHING,
    "v-everything",
    "M12 3.5 L21 8.5 L12 13.5 L3 8.5 Z",
    "M3.5 12.5 L12 17.2 L20.5 12.5",
    "M3.5 16.5 L12 21.2 L20.5 16.5"
);
line_icon!(MIXED, "v-mixed", "M4 4 H11 V20 H4 Z", "M14 4 H20 V11 H14 Z", "M14 14 H20 V20 H14 Z");

// What can be done.
line_icon!(SORT, "v-sort", "M7 4 V20", "M3.5 16.5 L7 20 L10.5 16.5", "M17 20 V4", "M13.5 7.5 L17 4 L20.5 7.5");
line_icon!(GROUP, "v-group", "M4 5 H20 V10 H4 Z", "M4 14 H20 V19 H4 Z");
line_icon!(FILTER, "v-filter", "M3 6 H21", "M7 12 H17", "M10 18 H14");
line_icon!(PLUS, "v-plus", "M12 5 V19", "M5 12 H19");
line_icon!(LIST, "v-list", "M9 6 H20", "M9 12 H20", "M9 18 H20", "M4.5 6 V6.1", "M4.5 12 V12.1", "M4.5 18 V18.1");
line_icon!(TRASH, "v-trash", "M4 7 H20", "M9 7 V4.5 H15 V7", "M6 7 L7 20 H17 L18 7", "M10 11 V16", "M14 11 V16");
line_icon!(EDIT, "v-edit", "M4 20 H8 L19 9 L15 5 L4 16 Z", "M13 7 L17 11");
line_icon!(COLLAPSE, "v-collapse", "M7 9 L12 4 L17 9", "M7 15 L12 20 L17 15");
line_icon!(EXPAND, "v-expand", "M7 4 L12 9 L17 4", "M7 20 L12 15 L17 20");
line_icon!(BACK, "v-back", "M15 5 L8 12 L15 19");
line_icon!(COLUMNS, "v-columns", "M3 5 H21 V19 H3 Z", "M9 5 V19", "M15 5 V19");
line_icon!(FOLDER, "v-folder", "M3 7 V18 H19 L21.5 10.5 H7 L4.5 18", "M3 7 V5 H9 L11 7 H18 V10.5");
line_icon!(SETTINGS, "v-settings", "M4 7 H14", "M18 7 H20", "M14 5 V9", "M4 17 H6", "M10 17 H20", "M10 15 V19");
line_icon!(OPEN, "v-open", "M15 3 H21 V9", "M10 14 L21 3", "M18 13 V19 H5 V6 H11");
line_icon!(
    GRID_SMALL,
    "v-grid-small",
    "M5 5 H10 V10 H5 Z",
    "M14 5 H19 V10 H14 Z",
    "M5 14 H10 V19 H5 Z",
    "M14 14 H19 V19 H14 Z"
);
line_icon!(GRID_LARGE, "v-grid-large", "M4 4 H20 V20 H4 Z");
line_icon!(UNDO, "v-undo", "M8 5 L4 9 L8 13", "M4 9 H14 A5.5 5.5 0 0 1 14 20 H9");
line_icon!(
    RESCAN,
    "v-rescan",
    "M4 11 A8 8 0 0 1 18.5 7.5 L20 9",
    "M20 4.5 V9 H15.5",
    "M20 13 A8 8 0 0 1 5.5 16.5 L4 15",
    "M4 19.5 V15 H8.5"
);
line_icon!(SPLIT, "v-split", "M12 20 V13 L5 6", "M12 13 L19 6", "M5 11 V6 H10", "M14 6 H19 V11");
line_icon!(MERGE, "v-merge", "M12 4 V11 L5 19", "M12 11 L19 19", "M8.5 7.5 L12 4 L15.5 7.5");
line_icon!(ALERT, "v-alert", "M12 4 L21 19.5 H3 Z", "M12 10 V14.5", "M12 17 V17.1");
line_icon!(HOUSE, "v-house", "M4 10.5 L12 4 L20 10.5", "M6 9 V19.5 H10 V14.5 H14 V19.5 H18 V9");
line_icon!(LIBRARY, "v-library", "M5 4.5 V19.5", "M9.5 8 V19.5", "M14 5 V19.5", "M17 5.5 L21 19");
line_icon!(FORWARD, "v-forward", "M9 5 L16 12 L9 19");
line_icon!(
    SHUFFLE,
    "v-shuffle",
    "M3 7 H7 C11 7 12 17 16 17 H21",
    "M3 17 H7 C8.7 17 9.8 15.4 10.8 13.6",
    "M13.4 9.8 C14.2 8.2 15 7 16 7 H21",
    "M18 4 L21 7 L18 10",
    "M18 14 L21 17 L18 20"
);
line_icon!(SEARCH, "v-search", "M10.5 4 A6.5 6.5 0 1 0 10.5 17 A6.5 6.5 0 1 0 10.5 4 Z", "M15.3 15.3 L20.5 20.5");
line_icon!(LINK, "v-link", "M14 4 H20 V10", "M20 4 L11 13", "M18 14 V20 H4 V6 H10");
/// TMDB's own, unchanged: its terms want it wherever its data is credited.
pub static TMDB_LOGO: Icon = Icon::svg("tmdb-logo", include_str!("tmdb.svg"));
pub static GRIP: Icon = Icon {
    name: "v-grip",
    view: 24.0,
    body: r#"<circle cx="9" cy="5.5" r="1.7" fill="currentColor"/><circle cx="9" cy="12" r="1.7" fill="currentColor"/><circle cx="9" cy="18.5" r="1.7" fill="currentColor"/><circle cx="15" cy="5.5" r="1.7" fill="currentColor"/><circle cx="15" cy="12" r="1.7" fill="currentColor"/><circle cx="15" cy="18.5" r="1.7" fill="currentColor"/>"#,
};
