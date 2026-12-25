//! The window: the sidebar of views, and beside it the active view, an item's page or settings.

mod content;
mod films;
mod filters;
mod graph;
mod header;
mod highlights;
mod home;
mod item;
mod managing;
mod menus;
mod merging;
mod people;
mod picking;
mod player;
mod properties;
mod reader;
mod series;
mod settings;
mod sidebar;
mod table;
mod toolbar;
mod tracks;

use rune::{
    Color, Cursor, Cx, El, Icon, Image, PointerButton, Spring, SurfaceFit, TextStyle, Tx, col, el, icon, row, text,
};
use rune_kit::{Kit, PaletteSeed, TextInput};
use veta_core::item::{File, Item};
use veta_core::online::Size;
use veta_core::property::{ItemType, id};
use veta_core::value::{Kind, Value};

use crate::app::{App, Page, Row, Tab};
use crate::art::Subject;
use crate::icons;
use crate::palette::Palette;

pub use content::CARD_GAP;
pub use filters::start_filter;

/// The smallest window the app lays out in.
pub const MIN_SIZE: (f32, f32) = (760.0, 460.0);
const SNAPPY: Spring = Spring::new(0.25, 0.0);

const PAGE_TITLE: TextStyle = TextStyle::new(27.0, 700.0);
const VIEW_TITLE: TextStyle = TextStyle::new(17.0, 650.0);
const HEADING: TextStyle = TextStyle::new(15.0, 600.0);
const TITLE: TextStyle = TextStyle::new(13.0, 500.0);
const BODY: TextStyle = TextStyle::new(13.0, 400.0);
const GROUP: TextStyle = TextStyle::new(12.5, 600.0);
const SMALL: TextStyle = TextStyle::new(11.5, 400.0);
const NUM: TextStyle = TextStyle::new(11.5, 400.0).features("'tnum' 1");

pub fn view(s: &App, cx: &mut Cx<App>) -> El {
    let p = s.prefs.theme.palette(s.prefs.appearance.dark(cx.system_dark()));
    let kit = Kit::from_palette(PaletteSeed { bg: p.bg2, fg: p.tx, accent: p.accent });
    let mut layer = Vec::new();
    let page = match (&s.page, s.open_item()) {
        (Page::Item(_), Some(found)) => item::page(s, found, &p, &kit, &mut layer),
        (Page::Reading(id), _) => match s.library.item(*id) {
            Some(book) => reader::page(s, book, &p, &kit, &mut layer),
            None => el(),
        },
        (Page::Settings, _) => settings::page(s, &p, &kit),
        (Page::Home, _) => home::page(s, &p, cx),
        (Page::Graph, _) => graph::page(s, &p, &kit, &mut layer),
        (Page::Shelf(shelf), _) => home::shelf_page(s, shelf, &p, cx),
        (Page::Matches, _) => films::matches_page(s, &p, &kit),
        (Page::Picked, _) => picking::page(s, &p, &kit, &mut layer),
        (Page::Property(id), _) if s.library.catalog().get(id).is_some() => {
            s.library.catalog().get(id).map_or_else(el, |property| managing::page(s, property, &p, &kit))
        }
        _ => col()
            .w_full()
            .h_full()
            .child(toolbar::toolbar(s, &p, cx, &kit, &mut layer))
            .children(films::offer(s, &p))
            .child(content::content(s, &p, cx))
            .children(picking::bar(s, &p)),
    };
    let is_reading = matches!(s.page, Page::Reading(_));
    let sidebar = (s.tab() == Some(Tab::Library) && !is_reading).then(|| sidebar::sidebar(s, &p, &kit));
    let below = row()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .children(sidebar)
        .child(col().key("page").grow(1.0).shrink().min_w(0.0).h_full().child(page))
        .children(player::queue(s, &p));
    let body = col()
        .key("window")
        .w_full()
        .h_full()
        .fill(p.bg)
        // A book has the window to itself.
        .children((!is_reading).then(|| header::header(s, &p)))
        .child(below)
        .children(player::bar(s, &p))
        // The mouse's back button, anywhere a control doesn't take it.
        .pointer_buttons([PointerButton::Back])
        .on_press(|s: &mut App, tx: &mut Tx| {
            if tx.button() == PointerButton::Back && !s.is_at_root() {
                s.go_back(tx);
            }
        })
        .accepts_files(|path| path.is_dir())
        .on_drop_files(|s: &mut App, files, _| s.add_folders(files.iter().cloned()));
    layer.extend(notice(s, &p));
    menus::menu(s, &kit, &mut layer);
    rune_kit::root(body, layer)
}

/// What the app has to say, at the bottom of the window until it's dismissed.
fn notice(s: &App, p: &Palette) -> Option<El> {
    let notice = s.notice.as_ref()?;
    let button = |key: &'static str, label: &'static str, ink: Color| {
        text(label)
            .key(key)
            .font(TITLE)
            .color(ink)
            .px(8.0)
            .py(4.0)
            .radius(4.0)
            .hover(p.ui.alpha(0.5))
            .cursor(Cursor::Pointer)
            .role("button")
    };
    let undo = notice
        .undo
        .is_some()
        .then(|| button("notice-undo", "Undo", p.accent).on_press(|s: &mut App, tx: &mut Tx| s.undo(tx)));
    let toast = row()
        .key("notice")
        .role("alert")
        .max_w(620.0)
        .py(8.0)
        .pl(14.0)
        .pr(8.0)
        .gap(6.0)
        .radius(8.0)
        .center_y()
        .fill(p.bg2)
        .border(1.0, p.ui)
        .shadow(0.0, 8.0, Color::BLACK.alpha(0.22))
        .child(text(notice.text.clone()).key("notice-text").font(BODY).color(p.tx).wrap().shrink())
        .children(undo)
        .child(button("notice-dismiss", "Dismiss", p.tx2).on_press(|s: &mut App| s.notice = None));
    let bottom = if s.now_playing().is_some() { player::BAR_H + 14.0 } else { 20.0 };
    Some(row().key("notice-row").pin(Some(24.0), None, Some(24.0), Some(bottom)).justify_center().child(toast))
}

/// A row's key: unique per group, since an item can be in several.
pub fn row_key(s: &App, row: Row) -> String {
    let within = |section: Option<usize>| section.map_or(String::new(), |n| format!("-in{n}"));
    match row {
        Row::Header(n) => format!("group{n}"),
        Row::Grid { start, section } => format!("cards{start}{}", within(section)),
        Row::Item { index, section } => format!("row-{}{}", s.library.all()[index].id, within(section)),
    }
}

// What an item looks like

fn type_icon(t: ItemType) -> &'static Icon {
    match t {
        ItemType::Book => &icons::BOOK,
        ItemType::Document => &icons::DOCUMENT,
        ItemType::Movie => &icons::MOVIE,
        ItemType::Show | ItemType::Episode => &icons::EPISODE,
        ItemType::Comic | ItemType::Volume => &icons::COMIC,
        ItemType::Video => &icons::VIDEO,
        ItemType::Album => &icons::ALBUM,
        ItemType::Audiobook => &icons::AUDIOBOOK,
        ItemType::Audio => &icons::AUDIO,
        ItemType::Game => &icons::GAME,
        ItemType::Person => &icons::PERSON,
        ItemType::Highlight => &icons::MARKER,
    }
}

/// The line under a title: who wrote it, when it's from, which episode it is.
fn byline(s: &App, item: &Item) -> String {
    let shown = |id: &str, kind: Kind| Some(kind.display(item.value(id))).filter(|s| !s.is_empty());
    let parts = match item.item_type {
        ItemType::Book => vec![shown(id::AUTHOR, Kind::List)],
        ItemType::Document => vec![shown(id::AUTHOR, Kind::List), shown(id::YEAR, Kind::Number)],
        ItemType::Movie => vec![shown(id::YEAR, Kind::Number), shown(id::DIRECTOR, Kind::List)],
        ItemType::Show => vec![shown(id::YEAR, Kind::Number), parts_of(s, item)],
        ItemType::Comic => vec![shown(id::AUTHOR, Kind::List), parts_of(s, item)],
        ItemType::Episode | ItemType::Volume => vec![shown(id::SERIES, Kind::Text), item.label()],
        ItemType::Video => vec![shown(id::DURATION, Kind::Duration), shown(id::YEAR, Kind::Number)],
        ItemType::Album => vec![shown(id::ARTIST, Kind::List), shown(id::YEAR, Kind::Number)],
        ItemType::Audiobook => vec![shown(id::AUTHOR, Kind::List), shown(id::DURATION, Kind::Duration)],
        ItemType::Audio => vec![shown(id::ARTIST, Kind::List), shown(id::DURATION, Kind::Duration)],
        ItemType::Game => vec![shown(id::PLATFORM, Kind::Text), shown(id::YEAR, Kind::Number)],
        // Their page says the rest.
        ItemType::Person => vec![item.value(id::ROLE).texts().first().cloned(), works_of(item)],
        ItemType::Highlight => vec![Some(highlights::source(item))],
    };
    parts.into_iter().flatten().collect::<Vec<_>>().join("  ·  ")
}

/// "8 films", or "5 works" of several sorts.
fn works_of(item: &Item) -> Option<String> {
    let Value::Number(count) = item.value(id::WORKS) else { return None };
    let word = match item.value(id::APPEARS_IN).texts() {
        [one] => one.to_lowercase(),
        _ => "works".to_owned(),
    };
    let word = if *count == 1.0 { word.trim_end_matches('s').to_owned() } else { word };
    Some(format!("{count} {word}"))
}

/// What an item's picture can be of, the best first: the poster of the film it is, else its file.
fn subjects<'a>(s: &'a App, item: &'a Item) -> Vec<Subject<'a>> {
    if let Some(person) = &item.person {
        // Someone nobody has a picture of looks like what they did last.
        let face = person.portrait.as_deref().map(|path| Subject::Film(path, Size::Poster));
        let last = person.works.first().and_then(|(_, work)| s.library.item(*work));
        return face.into_iter().chain(last.into_iter().flat_map(|work| subjects(s, work))).collect();
    }
    if let Some(highlight) = &item.highlight {
        return s.library.item(highlight.book).map(|book| subjects(s, book)).unwrap_or_default();
    }
    let poster = item.film().and_then(|f| f.poster.as_deref()).map(|path| Subject::Film(path, Size::Poster));
    // A book's own cover is the one someone has, and a comic's first page is larger than any.
    let has_own = !item.item_type.is_watched();
    let (poster, cover) = if has_own { (None, poster) } else { (poster, None) };
    let still = item.still.as_deref().map(|path| Subject::Film(path, Size::Still));
    // A series looks like its first volume.
    let first = s.library.children(item).next().and_then(Item::main_file);
    poster.into_iter().chain(still).chain(item.main_file().or(first).map(Subject::File)).chain(cover).collect()
}

/// "3 of 30 episodes", or "22 volumes" when that's all of them, or who knows.
fn parts_of(s: &App, item: &Item) -> Option<String> {
    let word = if item.item_type == ItemType::Show { "episode" } else { "volume" };
    let count = item.children.len();
    // There's no telling how many volumes someone's chapters are.
    let is_volume = |i: &Item| !i.value(id::SERIES_NUMBER).is_none();
    let is_counted = item.item_type == ItemType::Show || s.library.children(item).all(is_volume);
    let total = item.film().and_then(|f| f.total()).filter(|n| is_counted && *n as usize > count);
    let plural = if total.unwrap_or(count as u32) == 1 { "" } else { "s" };
    (count > 0).then(|| match total {
        Some(total) => format!("{count} of {total} {word}{plural}"),
        None => format!("{count} {word}{plural}"),
    })
}

fn picture(s: &App, item: &Item) -> Option<Image> {
    s.art.as_ref()?.first(&subjects(s, item)).filter(|i| i.error().is_none())
}

/// An item's picture as large as its page shows it.
fn large_picture(s: &App, item: &Item) -> Option<Image> {
    let scene = item.still.as_deref().map(|path| Subject::Film(path, Size::Scene));
    let subjects: Vec<Subject> = scene.into_iter().chain(subjects(s, item)).collect();
    s.art.as_ref()?.first(&subjects).filter(|i| i.error().is_none())
}

/// An item's picture in a box `ratio` times as wide as it's high, or its type's icon while
/// it loads or when there is none. The caller sizes it.
fn artwork(s: &App, image: Option<Image>, item: &Item, ratio: f32, p: &Palette) -> El {
    ringed_artwork(s, image, item, ratio, None, p)
}

/// The same with a line around it, whatever its shape.
fn ringed_artwork(s: &App, image: Option<Image>, item: &Item, ratio: f32, ring: Option<Color>, p: &Palette) -> El {
    let ring = ring.map(|ink| {
        let out = Some(-3.0);
        el().key("ring").pin(out, out, out, out).radius(6.5).border(2.0, ink)
    });
    // A person's is round, so nobody takes it for a thing.
    if item.person.is_some() {
        let face = el().aspect_ratio(1.0).radius(1000.0).fill(p.ui.alpha(0.45));
        let face = match image {
            Some(image) => face.pixels_fit(image.pixels(), SurfaceFit::Fill),
            None => face.center().child(icon(&icons::PERSON, 30.0).key("placeholder").color(p.tx3)),
        };
        let ring = ring.map(|r| r.radius(1000.0));
        return face.children(ring);
    }
    // Books come in every shape, with the title across all of it, and albums are square: those are
    // shown whole, standing on the same line. A little is still cropped, so most are the same size.
    let size = image.as_ref().map(|i| i.pixels().size()).filter(|(w, h)| *w > 0 && *h > 0);
    let own = size.map(|(w, h)| w as f32 / h as f32).filter(|own| (own / ratio - 1.0).abs() > 0.08);
    if let (Some(image), Some(own)) = (&image, own.filter(|_| !item.item_type.is_watched())) {
        let whole = el().key("whole").aspect_ratio(own).radius(4.0).pixels_fit(image.pixels(), SurfaceFit::Fill);
        let whole = if own > ratio { whole.w_full() } else { whole.h_full() }.children(ring);
        let faded = if s.library.is_available(item) { 1.0 } else { 0.4 };
        return col().aspect_ratio(ratio).radius(4.0).justify_end().items_center().opacity(faded).child(whole);
    }
    let base = el().aspect_ratio(ratio).radius(4.0).fill(p.ui.alpha(0.45));
    let base = if s.library.is_available(item) { base } else { base.opacity(0.4) };
    let base = match image {
        Some(image) => base.pixels_fit(image.pixels(), SurfaceFit::Fill),
        None => base.center().child(icon(type_icon(item.item_type), 30.0).key("placeholder").color(p.tx3)),
    };
    base.children(ring)
}

/// The parts of `content` that `words` (lowercased) match, marked.
fn marked(e: El, content: &str, words: &[String], p: &Palette) -> El {
    // Lowercasing can change a letter's length in bytes, so only text it leaves alone is marked.
    let folded = content.to_lowercase();
    if folded.len() != content.len() {
        return e;
    }
    let found = words
        .iter()
        .filter(|w| !w.is_empty())
        .flat_map(|w| folded.match_indices(w.as_str()).map(|(at, m)| at..at + m.len()));
    let marks = found.filter(|r| content.is_char_boundary(r.start) && content.is_char_boundary(r.end));
    e.text_highlights(marks.map(|r| rune::TextHighlight::new(r, p.accent.alpha(0.28))).collect::<Vec<_>>())
}

fn search_words(s: &App) -> Vec<String> {
    s.search.text.split_whitespace().map(str::to_lowercase).collect()
}

// Controls

fn icon_button(key: impl Into<String>, glyph: &'static Icon, help: &str, p: &Palette) -> El {
    el().key(key.into())
        .size(24.0, 24.0)
        .radius(4.0)
        .center()
        .hover(p.ui.alpha(0.6))
        .press(p.ui)
        .cursor(Cursor::Pointer)
        .role("button")
        .label(help.to_owned())
        .help(help.to_owned())
        .child(icon(glyph, 14.0).color(p.tx3))
}

/// A button with a word on it. The main one on a page is filled with the accent.
fn button(key: impl Into<String>, glyph: &'static Icon, label: &str, main: bool, p: &Palette) -> El {
    let (fill, ink, glyph_ink) =
        if main { (p.accent, p.on_accent, p.on_accent) } else { (p.ui.alpha(0.45), p.tx, p.tx2) };
    row()
        .key(key.into())
        .h(30.0)
        .px(12.0)
        .gap(7.0)
        .radius(5.0)
        .center_y()
        .fill(fill)
        .hover(if main { Color::WHITE.alpha(0.12) } else { p.ui.alpha(0.6) })
        .press_scale(0.98)
        .cursor(Cursor::Pointer)
        .role("button")
        .focusable(true)
        .label(label.to_owned())
        .child(icon(glyph, 14.0).color(glyph_ink))
        .child(text(label.to_owned()).font(TITLE).color(ink))
}

fn back_button(s: &App, p: &Palette) -> El {
    let to = match s.previous() {
        Some(Page::Home) => "Home".to_owned(),
        Some(Page::Graph) => "Graph".to_owned(),
        Some(Page::Settings) => "Settings".to_owned(),
        Some(Page::Matches) => "To check".to_owned(),
        Some(Page::Picked) => format!("{} items", s.picked.len()),
        Some(Page::Property(id)) => s.library.catalog().get(id).map_or("Back", |p| &p.name).to_owned(),
        Some(Page::Shelf(shelf)) => shelf.title(),
        Some(Page::Item(id) | Page::Reading(id)) => s.library.item(*id).map_or("Back", Item::title).to_owned(),
        Some(Page::View) | None => s.view().name.clone(),
    };
    row()
        .key("back")
        .self_start()
        .h(28.0)
        .pl(6.0)
        .pr(10.0)
        .gap(4.0)
        .radius(4.0)
        .center_y()
        .hover(p.ui.alpha(0.45))
        .cursor(Cursor::Pointer)
        .role("button")
        .label("Back")
        .help("Back (Esc)")
        .on_press(|s: &mut App, tx: &mut Tx| s.go_back(tx))
        .child(icon(&icons::BACK, 16.0).color(p.tx2))
        .child(text(to).font(TITLE).color(p.tx2))
}

/// One pill per option, the current one tinted. Options with an icon show it alone.
fn segments(
    key: &'static str,
    options: &[(&'static str, &'static str, Option<&'static Icon>)],
    current: &str,
    p: &Palette,
    choose: impl Fn(&mut App, &str) + Clone + 'static,
) -> El {
    let mut bar = row()
        .key(key)
        .h(28.0)
        .padding(2.0)
        .gap(2.0)
        .radius(5.0)
        .fill(p.track.alpha(0.45))
        .role("radiogroup")
        .label(key)
        .focus_group();
    for &(value, label, glyph) in options {
        let on = value == current;
        let choose = choose.clone();
        let ink = if on { p.selected } else { p.tx2 };
        let option = row()
            .key(format!("{key}-{value}"))
            .h(24.0)
            .px(if glyph.is_some() { 7.0 } else { 10.0 })
            .radius(4.0)
            .center()
            .fill(if on { p.selected.alpha(if p.dark { 0.24 } else { 0.18 }) } else { p.bg.alpha(0.0) })
            .hover(p.track.alpha(0.3))
            .cursor(Cursor::Pointer)
            .role("radio")
            .checked(on)
            .focusable(true)
            .label(label)
            .motion(SNAPPY)
            .on_press(move |s: &mut App| choose(s, value));
        bar = bar.child(match glyph {
            Some(glyph) => option.help(label).child(icon(glyph, 15.0).color(ink)),
            None => option.child(text(label).font(TITLE).color(ink)),
        });
    }
    bar
}

fn menu_row(key: impl Into<String>, glyph: &'static Icon, label: &str, p: &Palette) -> El {
    row()
        .key(key.into())
        .h(30.0)
        .px(8.0)
        .gap(8.0)
        .center_y()
        .radius(4.0)
        .hover(p.ui.alpha(0.35))
        .press(p.ui.alpha(0.6))
        .cursor(Cursor::Pointer)
        .role("button")
        .label(label.to_owned())
        .child(icon(glyph, 14.0).color(p.tx2))
        .child(text(label.to_owned()).font(BODY).color(p.tx2))
}

/// A row that's on or off, with its check mark.
fn check_row(key: String, label: &str, on: bool, p: &Palette) -> El {
    let mark = icon(&rune_kit::glyphs::CHECK_SMALL, 14.0).color(p.accent).opacity(if on { 1.0 } else { 0.0 });
    row()
        .key(key)
        .w_full()
        .h(30.0)
        .px(8.0)
        .gap(8.0)
        .center_y()
        .radius(4.0)
        .hover(p.ui.alpha(0.35))
        .cursor(Cursor::Pointer)
        .role("checkbox")
        .checked(on)
        .label(label.to_owned())
        .child(el().w(14.0).center().child(mark))
        .child(text(label.to_owned()).font(BODY).color(if on { p.tx } else { p.tx2 }).grow(1.0).shrink().truncate())
}

fn hint(s: &str, p: &Palette) -> El {
    text(s.to_owned()).font(SMALL).color(p.tx3).wrap().w_full().px(4.0).py(4.0)
}

fn divider(p: &Palette) -> El {
    el().w_full().h(1.0).fill(p.ui.alpha(0.6))
}

/// A field for a name that's being changed: Enter saves it, Escape doesn't, leaving saves it.
fn name_field(
    edit: &rune::TextEdit,
    label: &str,
    kit: &Kit,
    input: impl Fn(&mut App) -> &mut rune::TextEdit + 'static,
    finish: fn(&mut App),
    cancel: fn(&mut App),
) -> El {
    TextInput::new(edit)
        .label(label.to_owned())
        .width(None)
        .height(26.0)
        .on_edit(input)
        .on_submit(move |s: &mut App, _| finish(s))
        .on_focus_change(move |s: &mut App, focused, _| {
            if !focused {
                finish(s);
            }
        })
        .on_key(move |s: &mut App, ev, _| {
            let is_escape = ev.key == rune::Key::Escape;
            if is_escape {
                cancel(s);
            }
            is_escape
        })
        .build(kit)
        .grow(1.0)
        .shrink()
        .min_w(0.0)
}

/// Text for a value in a table or a menu, `None` when it has none.
fn shown(kind: Kind, value: &Value) -> Option<String> {
    Some(kind.display(value)).filter(|s| !s.is_empty())
}
