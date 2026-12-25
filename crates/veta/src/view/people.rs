//! A person's page: what they did, and who with. And their name as a link wherever it is.

use veta_core::property::PropertyId;

use super::*;
use crate::app::Menu;

const WORK_W: f32 = 112.0;

/// Whether a property names people.
pub fn names_people(property: &PropertyId) -> bool {
    veta_core::PARTS.iter().any(|(part, _, _)| *part == property.as_str())
}

/// Someone's name, leading to their page.
pub fn link(e: El, item: veta_core::item::ItemId, name: &str) -> El {
    let shown = name.to_owned();
    e.cursor(Cursor::Pointer)
        .role("link")
        .focusable(true)
        .preserve_focus_on_press(true)
        .label(name.to_owned())
        .on_press(move |s: &mut App| s.show_named(item, &shown))
}

/// The line under something's title, with whoever made it as links: "2000 · Edward Yang".
pub fn byline(s: &App, item: &Item, p: &Palette) -> Option<El> {
    let part = match item.item_type {
        ItemType::Movie => id::DIRECTOR,
        ItemType::Show => id::CREATOR,
        ItemType::Album | ItemType::Audio => id::ARTIST,
        ItemType::Book | ItemType::Document | ItemType::Audiobook | ItemType::Comic => id::AUTHOR,
        _ => return None,
    };
    let names = item.value(part).texts();
    if names.is_empty() {
        return None;
    }
    let word = |t: String| text(t).font(HEADING).color(p.tx2);
    let mut line = row().key("item-byline").flex_wrap().items_baseline();
    for (n, name) in names.iter().take(6).enumerate() {
        if n > 0 {
            line = line.child(word(",".into())).child(el().w(5.0));
        }
        let name_el = word(name.clone()).key(format!("by-{n}")).radius(3.0).hover(p.ui.alpha(0.4));
        line =
            line.child(if s.library.person(item.id, name).is_some() { link(name_el, item.id, name) } else { name_el });
    }
    let year = shown(Kind::Number, item.value(id::FIRST_PUBLISHED));
    let year = year.or_else(|| shown(Kind::Number, item.value(id::YEAR)));
    let parts = item.is_series().then(|| parts_of(s, item)).flatten();
    let rest = [year.filter(|_| item.item_type != ItemType::Comic), parts].into_iter().flatten();
    Some(line.children(rest.enumerate().map(|(n, t)| word(format!("  ·  {t}")).key(format!("by-more-{n}")))))
}

/// What a person's page has below their properties.
pub fn works(s: &App, person: &Item, p: &Palette) -> Vec<El> {
    let id = person.id;
    let mut out = Vec::new();
    let joined = person.person.as_ref().map(|p| p.joined.clone()).unwrap_or_default();
    if !joined.is_empty() {
        let names = joined.into_iter().enumerate().map(|(n, (key, name))| {
            let shown = name.clone();
            let undo = icon_button(format!("separate-{n}"), &rune_kit::glyphs::CLOSE, "This is somebody else", p)
                .on_press(move |s: &mut App| s.separate(id, &key, &shown));
            row()
                .pl(10.0)
                .pr(3.0)
                .py(2.0)
                .gap(4.0)
                .center_y()
                .radius(5.0)
                .fill(p.ui.alpha(0.3))
                .child(text(name).font(BODY).color(p.tx))
                .child(undo)
        });
        let title = text("Names you joined").font(GROUP).color(p.tx);
        out.push(col().key("joined").w_full().gap(6.0).child(title).child(row().gap(6.0).flex_wrap().children(names)));
    }
    for (heading, works) in s.works(person) {
        let count = works.len();
        let cards = works.into_iter().map(|work| {
            let year = shown(Kind::Number, work.item.value(id::FIRST_PUBLISHED))
                .or_else(|| shown(Kind::Number, work.item.value(id::YEAR)));
            let also = work.also.iter().map(|r| r.to_lowercase()).collect::<Vec<_>>().join(", ");
            let also = (!also.is_empty()).then(|| format!("also {also}"));
            let under = [year, also].into_iter().flatten().collect::<Vec<_>>().join("  ·  ");
            card(s, id, work.item, under, p)
        });
        let title = row()
            .gap(8.0)
            .items_baseline()
            .child(text(heading).font(HEADING).color(p.tx))
            .child(text(count.to_string()).font(NUM).color(p.tx3));
        out.push(
            col()
                .key(format!("works-{heading}"))
                .w_full()
                .gap(10.0)
                .child(title)
                .child(row().w_full().gap(16.0).flex_wrap().items_start().children(cards.collect::<Vec<_>>())),
        );
    }
    let company = s.company(person);
    if !company.is_empty() {
        let names = company.into_iter().map(|(other, count)| {
            let to = other.id;
            row()
                .key(format!("with-{to}"))
                .px(10.0)
                .py(5.0)
                .gap(7.0)
                .center_y()
                .radius(5.0)
                .fill(p.ui.alpha(0.3))
                .hover(p.ui.alpha(0.5))
                .cursor(Cursor::Pointer)
                .role("link")
                .focusable(true)
                .label(other.title().to_owned())
                .on_press(move |s: &mut App| s.show_item(to))
                .child(text(other.title().to_owned()).font(BODY).color(p.tx))
                .child(text(count.to_string()).font(NUM).color(p.tx3))
        });
        let title = text("Often with").font(HEADING).color(p.tx);
        out.push(
            col().key("company").w_full().gap(10.0).child(title).child(row().gap(6.0).flex_wrap().children(names)),
        );
    }
    out
}

fn card(s: &App, person: veta_core::item::ItemId, item: &Item, under: String, p: &Palette) -> El {
    let id = item.id;
    let square = item.item_type.is_heard() || item.item_type == ItemType::Game;
    let ratio = if square { 1.0 } else { 2.0 / 3.0 };
    col()
        .key(format!("work-{id}"))
        .w(WORK_W)
        .gap(2.0)
        .cursor(Cursor::Pointer)
        .role("link")
        .focusable(true)
        .label(item.title().to_owned())
        .on_press(move |s: &mut App| s.show_item(id))
        .on_secondary_press(move |s: &mut App, at, _| s.menu = Some((Menu::Work { person, item: id }, at)))
        .child(artwork(s, picture(s, item), item, ratio, p).w_full())
        .child(el().h(4.0))
        .child(text(item.title().to_owned()).font(TITLE).color(p.tx).max_lines(2))
        .children((!under.is_empty()).then(|| text(under).font(SMALL).color(p.tx3).max_lines(2)))
}
