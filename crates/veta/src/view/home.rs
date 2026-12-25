//! The Home tab: what to go on with, what's new, something to pick, and what the library is made
//! of. And the page of a director, a genre or a decade, which its lists lead to.

use rune::{GrowthSpec, ScrollPos, ScrollSpec};

use super::content::{Look, card};
use super::*;
use crate::app::Shape;
use crate::app::home::{Shelf, Strip, Top};

const PAD: f32 = 28.0;
/// Cards in a strip.
const CARD_W: f32 = 148.0;
const PORTRAIT: f32 = 2.0 / 3.0;
/// The least a list of the most common is wide.
const LIST_W: f32 = 196.0;
const LIST_GAP: f32 = 28.0;

pub fn page(s: &App, p: &Palette, cx: &mut Cx<App>) -> El {
    if s.library.items().is_empty() {
        return content::welcome(s, p);
    }
    let inner = cx.layout_with("home-page", |r| (r[2] / 4.0).round() * 4.0).unwrap_or(1180.0) - 2.0 * PAD;
    let at = s.home.scroll.clone();
    let body = col()
        .key("home-body")
        .w_full()
        .px(PAD)
        .pt(20.0)
        .pb(44.0)
        .gap(32.0)
        .children(Strip::ALL.into_iter().filter_map(|strip| cards(s, strip, inner, p)))
        .children(picks(s, inner, p))
        .child(figures(s, p))
        .child(lists(s, inner, p));
    let offer = films::offer(s, p).map(|offer| el().w_full().px(PAD - 20.0).pt(16.0).child(offer));
    col().w_full().h_full().children(offer).child(
        col()
            .key("home-page")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec { stick_bottom: false })
            .on_scroll_offset(move |pos: ScrollPos| {
                at.set(pos.offset[1]);
            })
            .child(body),
    )
}

fn look(width: f32, under: Option<String>) -> Look {
    Look { width, ratio: PORTRAIT, is_listed: false, under }
}

fn heading(title: &str, p: &Palette) -> El {
    text(title.to_owned()).font(HEADING).color(p.tx)
}

/// A row of cards that scrolls sideways, when there are any.
fn cards(s: &App, strip: Strip, inner: f32, p: &Palette) -> Option<El> {
    let items = s.home.items(strip);
    if items.is_empty() {
        return None;
    }
    let key = strip.key();
    let at = s.home.strips[strip as usize].clone();
    let cards = items.iter().map(|&n| {
        let item = &s.library.items()[n];
        // Where someone is in a series says more here than who made it.
        let next = s.library.next_in(item).filter(|_| strip == Strip::Continued);
        let next = next.and_then(|i| i.label()).map(|label| format!("Next: {label}"));
        let left = match item.item_type.is_read() {
            true => item.progress().map(|part| format!("{}% read", (part * 100.0).floor())),
            false => item.place.and_then(|place| item.heard(place)).map(|(behind, all)| {
                format!("{} left", Kind::Duration.display(&Value::Number((all - behind).floor())))
            }),
        };
        card(
            s,
            format!("{key}-{}", item.id),
            item,
            look(CARD_W, next.or(left.filter(|_| strip == Strip::Continued))),
            p,
        )
    });
    let is_longer = items.len() as f32 * (CARD_W + CARD_GAP) - CARD_GAP > inner;
    let arrow = |forward: bool| {
        let (word, glyph) = if forward { ("Forward", &icons::FORWARD) } else { ("Back", &icons::BACK) };
        icon_button(format!("{key}-{}", word.to_lowercase()), glyph, word, p)
            .on_press(move |s: &mut App, tx: &mut Tx| s.page_strip(strip, forward, tx))
    };
    let arrows = is_longer.then(|| row().gap(2.0).child(arrow(false)).child(arrow(true)));
    let viewport = col()
        .key(key)
        .w_full()
        .scroll_x()
        .on_scroll_offset(move |pos: ScrollPos| {
            at.set([pos.offset[0], pos.viewport[0]]);
        })
        .child(row().gap(CARD_GAP).items_start().children(cards));
    let head = row().w_full().h(24.0).center_y().child(heading(strip.title(), p).grow(1.0)).children(arrows);
    Some(col().key(format!("{key}-section")).w_full().gap(10.0).child(head).child(viewport))
}

/// One row of things nobody has started, shuffled.
fn picks(s: &App, inner: f32, p: &Palette) -> Option<El> {
    if s.home.pickable.is_empty() {
        return None;
    }
    let label = |t: ItemType| match t {
        ItemType::Book => "Books",
        ItemType::Show => "Shows",
        ItemType::Comic => "Comics",
        ItemType::Album => "Albums",
        ItemType::Audiobook => "Audiobooks",
        ItemType::Game => "Games",
        _ => "Movies",
    };
    let options: Vec<_> = s.home.pickable.iter().map(|&t| (t.code(), label(t), None)).collect();
    let choose = (options.len() > 1).then(|| {
        segments("pick", &options, s.home.pick.code(), p, |s: &mut App, code| {
            if let Some(t) = ItemType::from_code(code) {
                s.set_pick(t);
            }
        })
    });
    let shuffle = button("shuffle", &icons::SHUFFLE, "Shuffle", false, p).on_press(|s: &mut App| s.shuffle_picks());
    let head = row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(heading("Pick something", p).grow(1.0))
        .children(choose)
        .child(shuffle);
    let fit = (((inner + CARD_GAP) / (CARD_W + CARD_GAP)).floor() as usize).max(1);
    // As wide as the row allows, so it ends flush with the page.
    let width = (inner - CARD_GAP * (fit - 1) as f32) / fit as f32;
    let cards = s.home.picks.iter().take(fit).map(|&n| {
        let item = &s.library.items()[n];
        card(s, format!("pick-{}", item.id), item, look(width, None), p)
    });
    let cards = row().key("picks").w_full().gap(CARD_GAP).items_start().children(cards);
    Some(col().key("picks-section").w_full().gap(10.0).child(head).child(cards))
}

/// What's in the library, in figures.
fn figures(s: &App, p: &Palette) -> El {
    let tiles = s.home.totals.iter().map(|(label, figure)| {
        col()
            .key(format!("total-{label}"))
            .grow(1.0)
            .min_w(96.0)
            .px(14.0)
            .py(10.0)
            .gap(1.0)
            .radius(6.0)
            .fill(p.ui.alpha(0.28))
            .child(text(figure.clone()).font(VIEW_TITLE).color(p.tx))
            .child(text(*label).font(SMALL).color(p.tx3).truncate())
    });
    let tiles = row().w_full().gap(10.0).flex_wrap().children(tiles);
    col().key("totals").w_full().gap(10.0).child(heading("Your library", p)).child(tiles)
}

/// The most common directors, genres and so on, each leading to its page.
fn lists(s: &App, inner: f32, p: &Palette) -> El {
    let columns = (((inner + LIST_GAP) / (LIST_W + LIST_GAP)).floor() as usize).clamp(1, s.home.tops.len().max(1));
    let width = (inner - LIST_GAP * (columns - 1) as f32) / columns as f32;
    let lists = s.home.tops.iter().map(|top| list(top, p).w(width));
    row().key("tops").w_full().gap(LIST_GAP).flex_wrap().items_start().children(lists)
}

fn list(top: &Top, p: &Palette) -> El {
    let most = top.entries.iter().map(|(_, n)| *n).max().unwrap_or(1) as f32;
    let entries = top.entries.iter().enumerate().map(|(n, (shelf, count))| {
        let (title, shelf) = (shelf.title(), shelf.clone());
        let part = el().h_full().w_frac(*count as f32 / most).radius(4.0).fill(p.selected.alpha(0.16));
        row()
            .key(format!("top-{}-{n}", top.title.to_lowercase()))
            .w_full()
            .h(28.0)
            .px(8.0)
            .gap(8.0)
            .center_y()
            .radius(4.0)
            .hover(p.ui.alpha(0.35))
            .cursor(Cursor::Pointer)
            .role("link")
            .focusable(true)
            .label(format!("{title}, {count}"))
            .on_press(move |s: &mut App| match &shelf {
                Shelf::Value(property, name) if people::names_people(property) => s.show_anyone(name),
                shelf => s.show_shelf(shelf.clone()),
            })
            .child(el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).child(part))
            .child(text(title).font(BODY).color(p.tx).grow(1.0).shrink().truncate())
            .child(text(count.to_string()).font(NUM).color(p.tx3))
    });
    let title = text(top.title).font(GROUP).color(p.tx3).pb(4.0);
    col().key(format!("top-{}", top.title.to_lowercase())).gap(3.0).child(title).children(entries)
}

/// Everything by a director, of a genre, from a decade.
pub fn shelf_page(s: &App, shelf: &Shelf, p: &Palette, cx: &mut Cx<App>) -> El {
    let items = s.on_shelf(shelf);
    let what = match shelf {
        Shelf::Value(property, _) => s.library.catalog().get(property).map_or("", |p| p.name.as_str()),
        Shelf::Decade(_) => "Decade",
    };
    let first = items.first().map(|&n| s.library.items()[n].item_type);
    let is_one_kind = items.iter().all(|&n| Some(s.library.items()[n].item_type) == first);
    let kind = first.filter(|_| is_one_kind).map_or("item".to_owned(), |t| t.label().to_lowercase());
    let count = format!("{} {kind}{}", items.len(), if items.len() == 1 { "" } else { "s" });
    let kept = shelf.clone();
    let keep = button("keep-shelf", &icons::PLUS, "Make a view of this", false, p)
        .on_press(move |s: &mut App, tx: &mut Tx| s.keep_shelf(&kept, tx));
    let renamed = match shelf {
        Shelf::Value(id, value) if s.library.catalog().get(id).is_some_and(|p| p.has_names()) => {
            Some((id.clone(), value.clone()))
        }
        _ => None,
    };
    let rename = renamed.map(|(id, value)| {
        button("rename-shelf", &icons::EDIT, "Rename…", false, p)
            .on_press(move |s: &mut App, tx: &mut Tx| s.rename_from(&id, &value, tx))
    });
    let head = col().w_full().px(PAD).pt(10.0).pb(16.0).gap(10.0).child(back_button(s, p)).child(
        row()
            .w_full()
            .gap(12.0)
            .center_y()
            .child(
                col()
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .gap(2.0)
                    .child(text(shelf.title()).key("shelf-title").font(PAGE_TITLE).color(p.tx).truncate())
                    .child(text(format!("{what}  ·  {count}")).key("shelf-about").font(BODY).color(p.tx3)),
            )
            .children(rename)
            .child(keep),
    );
    let inner = cx.layout_with("shelf", |r| (r[2] / 4.0).round() * 4.0).unwrap_or(1180.0) - 2.0 * PAD;
    let columns = (((inner + CARD_GAP) / (CARD_W + 20.0 + CARD_GAP)).round() as usize).max(1);
    let is_music = !items.is_empty() && items.iter().all(|&n| s.library.items()[n].item_type.is_heard());
    let ratio = if is_music { Shape::Square } else { Shape::Portrait }.ratio();
    let width = (inner - CARD_GAP * (columns - 1) as f32) / columns as f32;
    let p = *p;
    let count = items.len().div_ceil(columns);
    let rows = col()
        .key("shelf-rows")
        .w_full()
        .px(PAD)
        .pb(24.0)
        .growth(GrowthSpec::default())
        .virtual_rows(
            count,
            width / ratio + 80.0,
            |_: &App, n| format!("shelf-row{n}").into(),
            move |s: &App, n| {
                let line = &items[(n * columns).min(items.len())..((n + 1) * columns).min(items.len())];
                let cards = line
                    .iter()
                    .filter_map(|&n| s.library.items().get(n))
                    .map(|item| card(s, format!("shelf-{}", item.id), item, Look { ratio, ..look(width, None) }, &p));
                row()
                    .key(format!("shelf-row{n}"))
                    .w_full()
                    .gap(CARD_GAP)
                    .pb(CARD_GAP)
                    .items_start()
                    .children(cards.collect::<Vec<_>>())
            },
        )
        .virtual_rows_version(s.version);
    let grid = col().key("shelf").w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec { stick_bottom: false }).child(rows);
    col().key("shelf-page").w_full().h_full().child(head).child(grid)
}
