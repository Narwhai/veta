//! What the active view lists: a grid of pictures or a table, in groups if it has them. Only the
//! rows on screen are built, and one stays as built until something in it changes.

use rune::{Align, GrowthSpec, ImageId, ScrollPos, ScrollSpec, memo};
use veta_core::query::{Layout, Section};

use super::*;
use crate::app::Menu;

pub const CARD_GAP: f32 = 20.0;
const PAD: f32 = 20.0;
const HEADER_H: f32 = 38.0;
/// A card's height below its picture: two lines of title and one more.
const CARD_TEXT: f32 = 62.0;

pub fn content(s: &App, p: &Palette, cx: &mut Cx<App>) -> El {
    if s.library.items().is_empty() {
        return welcome(s, p);
    }
    if s.shown.order.is_empty() {
        let (title, detail) = match s.search.text.trim() {
            "" => ("Nothing here yet", format!("Nothing in the library matches the filters of “{}”.", s.view().name)),
            words => ("No matches", format!("Nothing in “{}” matches “{words}”.", s.view().name)),
        };
        return message(None, title, &detail, p);
    }
    let grid = s.view().layout == Layout::Grid;
    // Rounded, so a window dragged wider rebuilds the cards every few points instead of each one.
    let width = cx.layout_with("items", |r| (r[2] / 4.0).round() * 4.0).unwrap_or(900.0);
    let inner = width - 2.0 * PAD;
    let card_w = (inner - CARD_GAP * (s.columns - 1) as f32) / s.columns as f32;
    let ratio = s.shape.ratio();
    let estimate = if grid { card_w / ratio + CARD_TEXT + CARD_GAP } else { table::ROW_H };
    let p = *p;
    let look = (s.prefs.theme.id(), p.dark);
    let rows = col()
        .key("rows")
        .w_full()
        .px(if grid { PAD } else { table::PAD })
        .pt(if grid { 4.0 } else { 0.0 })
        .pb(24.0)
        .growth(GrowthSpec::default())
        .virtual_rows(
            s.rows.len(),
            estimate,
            |s: &App, n| row_key(s, s.rows[n]).into(),
            move |s: &App, n| {
                let key = row_key(s, s.rows[n]);
                match s.rows[n] {
                    Row::Header(g) => {
                        let section = &s.shown.sections[g];
                        let open = !s.collapsed.contains(&section.title);
                        memo(key.clone(), (s.version, open, look), || header(key, g, section, open, &p))
                    }
                    Row::Grid { start, section } => {
                        let cards = s.cards(start, section);
                        let version = (s.version, card_w.to_bits(), marks(s, cards), pictures(s, cards), look);
                        memo(key.clone(), version, || {
                            let cards = s.cards(start, section).iter().map(|&i| &s.library.all()[i]).map(|i| {
                                card(
                                    s,
                                    format!("card-{}", i.id),
                                    i,
                                    Look { width: card_w, ratio, is_listed: true, under: None },
                                    &p,
                                )
                            });
                            row().key(key).w_full().gap(CARD_GAP).pb(CARD_GAP).items_start().children(cards)
                        })
                    }
                    Row::Item { index, .. } => {
                        let is_selected = selected_in(s, &[index]).is_some();
                        let version = (s.version, marks(s, &[index]), width.to_bits(), look);
                        memo(key.clone(), version, || {
                            table::item_row(s, key, &s.library.all()[index], n, is_selected, &p)
                        })
                    }
                }
            },
        )
        .virtual_rows_version(s.version);
    let viewport = col()
        .key("items")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .scroll_margin(HEADER_H)
        .on_scroll_offset({
            let at = s.scroll.clone();
            move |pos: ScrollPos| {
                at.set(pos.offset);
            }
        })
        .on_layout_tx(move |s: &mut App, r, tx: &mut Tx| {
            // Refitting the columns moves every card: land it at once instead of sliding.
            tx.instant();
            s.set_grid_width(r[2] - 2.0 * PAD);
        });
    if grid { viewport.child(rows) } else { table::framed(s, viewport, rows, width, &p) }
}

/// Which of `items` the keyboard is on and which are picked, and whether a press picks.
fn marks(s: &App, items: &[usize]) -> (Option<usize>, Vec<bool>, bool) {
    let is_picked = |i: &usize| s.picked.contains(&s.library.all()[*i].id);
    (selected_in(s, items), items.iter().map(is_picked).collect(), s.is_picking())
}

/// Which of `items` is selected.
fn selected_in(s: &App, items: &[usize]) -> Option<usize> {
    let selected = s.selected?;
    items.iter().copied().find(|&i| s.library.all()[i].id == selected)
}

/// The pictures cards show, so they're built again when one arrives.
fn pictures(s: &App, items: &[usize]) -> Vec<Option<ImageId>> {
    let shown = |i: &usize| s.art.as_ref()?.shown(&subjects(s, &s.library.all()[*i]));
    items.iter().map(shown).collect()
}

fn header(key: String, n: usize, section: &Section, open: bool, p: &Palette) -> El {
    let title = section.title.clone();
    let keep = key.clone();
    let turn = if open { std::f32::consts::FRAC_PI_2 } else { 0.0 };
    row()
        .key(key)
        .w_full()
        .h(HEADER_H)
        .gap(8.0)
        .center_y()
        .fill(p.bg)
        .sticky_top(0.0)
        .stuck_shadow(rune::Shadow { x: 0.0, y: 1.0, blur: 0.0, spread: 0.0, color: p.ui.alpha(0.8), inset: false })
        .role("button")
        .expanded(open)
        .label(format!("{title}, {}", section.items.len()))
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut App, tx: &mut Tx| {
            s.toggle_group(&title);
            tx.keep_on_screen(&keep);
        })
        .on_secondary_press(move |s: &mut App, at, _| s.menu = Some((Menu::Section(n), at)))
        .child(icon(&rune_kit::glyphs::TRIANGLE_RIGHT, 12.0).color(p.tx3).icon_rotation(turn).motion(SNAPPY))
        .child(
            text(section.title.clone())
                .font(GROUP)
                .color(if section.value.is_none() { p.tx3 } else { p.tx })
                .truncate()
                .shrink(),
        )
        .child(text(section.items.len().to_string()).font(NUM).color(p.tx3))
}

/// How a card looks.
pub struct Look {
    pub width: f32,
    pub ratio: f32,
    /// One that's in the view's list shows the selection and what the search found.
    pub is_listed: bool,
    /// Said under the title instead of the byline.
    pub under: Option<String>,
}

/// An item as a card.
pub fn card(s: &App, key: String, item: &Item, look: Look, p: &Palette) -> El {
    if item.highlight.is_some() {
        return highlights::card(s, key, item, look, p);
    }
    let Look { width, ratio, is_listed, under } = look;
    let id = item.id;
    let under = under.unwrap_or_else(|| byline(s, item));
    let (glyph, word) = match s.plays(item) {
        true if s.is_playing(id) => (&icons::PAUSE, "Pause"),
        true => (&icons::PLAY, "Play"),
        false if s.readable(item).is_some() => (&icons::BOOK, "Read"),
        false => (&icons::OPEN, "Open"),
    };
    let words = if is_listed { search_words(s) } else { Vec::new() };
    let open = el()
        .key("open")
        .pin(None, None, Some(8.0), Some(8.0))
        .size(34.0, 34.0)
        .radius(17.0)
        .center()
        .fill(p.accent)
        .group_opacity(if s.is_playing(id) { 1.0 } else { 0.0 }, 1.0)
        .hover(Color::WHITE.alpha(0.14))
        .press_scale(0.92)
        .cursor(Cursor::Pointer)
        .role("button")
        .label(format!("{word} {}", item.title()))
        .help(if word == "Open" { "Open in its app" } else { word })
        .on_press(move |s: &mut App| s.open(id))
        .child(icon(glyph, 15.0).color(p.on_accent));
    let is_selected = is_listed && (s.selected == Some(id) || s.picked.contains(&id));
    let ring = is_selected.then_some(p.accent);
    let art = ringed_artwork(s, picture(s, item), item, ratio, ring, p).w_full();
    let is_there = s.library.is_available(item);
    let art = match is_there {
        true => art
            .child(
                el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .radius(4.0)
                    .fill(Color::WHITE.alpha(0.07))
                    .group_opacity(0.0, 1.0),
            )
            .child(open),
        false => art,
    };
    // At the bottom, where every cover stands, and across from the Open button.
    let pick = is_listed.then(|| el().pin(Some(8.0), None, None, Some(8.0)).child(picking::pick_box(s, id, 22.0, p)));
    let art = art.children(pick);
    let missing = (!is_there).then(|| text("Not found").font(SMALL).color(p.red));
    let card = col()
        .key(key)
        .w(width)
        .gap(2.0)
        .hover_group()
        .cursor(Cursor::Pointer)
        .role("link")
        .label(if under.is_empty() { item.title().to_owned() } else { format!("{}, {under}", item.title()) })
        .on_secondary_press(move |s: &mut App, at, _| {
            s.selected = Some(id);
            s.menu = Some((Menu::Item(id), at));
        })
        .child(art)
        .child(el().h(6.0))
        .child(marked(text(item.title().to_owned()), item.title(), &words, p).font(TITLE).color(p.tx).max_lines(2))
        .children(
            (!under.is_empty())
                .then(|| marked(text(under.clone()), &under, &words, p).font(SMALL).color(p.tx3).truncate()),
        )
        .children(missing);
    if is_listed { picking::pressable(card, id) } else { card.on_press(move |s: &mut App| s.show_item(id)) }
}

pub fn welcome(s: &App, p: &Palette) -> El {
    if s.scan.is_some() {
        return message(None, "Looking through your folders…", "What's in them shows up here once it's been read.", p);
    }
    let (title, detail) = match s.library.roots().is_empty() {
        true => (
            "Add your first folder",
            "Pick a folder of books, films or music, or drop one here. Veta only reads your files; it never moves or changes them.",
        ),
        false => (
            "Nothing found yet",
            "Your folders have no books, comics, videos or music that Veta knows. Add another folder?",
        ),
    };
    let add = button("welcome-add", &icons::FOLDER, "Add folder…", true, p)
        .on_press(|s: &mut App, tx: &mut Tx| s.choose_folder(tx));
    message(Some(add), title, detail, p)
}

fn message(action: Option<El>, title: &str, detail: &str, p: &Palette) -> El {
    col()
        .key("message")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .center()
        .gap(8.0)
        .pb(60.0)
        .child(text(title.to_owned()).key("message-title").font(HEADING).color(p.tx))
        .child(text(detail.to_owned()).font(BODY).color(p.tx3).max_w(380.0).wrap().align(Align::Center))
        .children(action.map(|a| el().pt(10.0).child(a)))
}
