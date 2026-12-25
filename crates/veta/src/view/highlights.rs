//! Highlights wherever they're shown: as a card in a view, on a page of their own, on their book's page,
//! and beside its pages.

use rune::ScrollSpec;
use veta_core::COLORS;
use veta_core::item::ItemId;

use super::content::Look;
use super::*;
use crate::app::Menu;
use crate::reader::color_of;

const QUOTE: TextStyle = TextStyle::new(14.0, 450.0);
const LARGE_QUOTE: TextStyle = TextStyle::new(18.0, 450.0);
const LINE: f32 = 20.0;
const CARD_PAD: f32 = 14.0;
/// How many a book's page lists before it leads to the rest.
const LISTED: usize = 6;

/// The colors there are, to choose one. The one it has is ringed.
pub fn colors(key: &str, current: Option<usize>, p: &Palette, choose: impl Fn(&mut App, &str) + Clone + 'static) -> El {
    let dots = COLORS.into_iter().enumerate().map(|(n, name)| {
        let is_on = current == Some(n);
        let choose = choose.clone();
        el().key(format!("{key}-{}", name.to_lowercase()))
            .size(24.0, 24.0)
            .center()
            .radius(12.0)
            .border(2.0, if is_on { p.tx } else { p.tx.alpha(0.0) })
            .hover(p.ui.alpha(0.5))
            .cursor(Cursor::Pointer)
            .role("radio")
            .checked(is_on)
            .label(name)
            .help(name)
            .on_press(move |s: &mut App| choose(s, name))
            .child(el().size(16.0, 16.0).radius(8.0).fill(p.highlight(n)))
    });
    row().key(key.to_owned()).gap(2.0).center_y().role("radiogroup").label("Color").children(dots)
}

/// Its book, and the chapter it's in.
pub fn source(item: &Item) -> String {
    let of = |id: &str| item.value(id).texts().first().cloned();
    [of(id::BOOK), of(id::CHAPTER_TITLE)].into_iter().flatten().collect::<Vec<_>>().join("  ·  ")
}

/// The words where there isn't much room: with a new line between paragraphs, and not an empty one.
fn words_of(item: &Item) -> String {
    item.title().replace("\n\n", "\n")
}

fn note(item: &Item) -> Option<&String> {
    item.value(id::NOTE).texts().first()
}

/// A few lines of a note, after a mark that says it is one.
fn noted(note: &str, lines: usize, p: &Palette) -> El {
    row()
        .key("quote-note")
        .w_full()
        .gap(6.0)
        .items_start()
        .child(el().pt(2.0).child(icon(&icons::NOTE, 12.0).color(p.tx3)))
        .child(text(note.to_owned()).font(BODY).color(p.tx2).wrap().max_lines(lines).shrink().min_w(0.0))
}

/// One as a card of a view: the words themselves, as there's no picture of them.
pub fn card(s: &App, key: String, item: &Item, look: Look, p: &Palette) -> El {
    let id = item.id;
    let height = look.width / look.ratio;
    let words = if look.is_listed { search_words(s) } else { Vec::new() };
    let is_selected = look.is_listed && (s.selected == Some(id) || s.picked.contains(&id));
    let note = note(item);
    // The source has two lines at the foot, and a note takes up to two over them.
    let taken = 2.0 * CARD_PAD + 44.0 + if note.is_some() { 44.0 } else { 0.0 };
    let lines = ((height - taken) / LINE).floor().max(2.0) as usize;
    let hue = p.highlight(color_of(item));
    let of = |id: &str| item.value(id).texts().first().cloned().unwrap_or_default();
    let (book, chapter) = (of(id::BOOK), of(id::CHAPTER_TITLE));
    let quote = words_of(item);
    let open = el()
        .key("open")
        .pin(None, None, Some(8.0), Some(8.0))
        .size(34.0, 34.0)
        .radius(17.0)
        .center()
        .fill(p.accent)
        .group_opacity(0.0, 1.0)
        .hover(Color::WHITE.alpha(0.14))
        .press_scale(0.92)
        .cursor(Cursor::Pointer)
        .role("button")
        .label("Read it in the book")
        .help("Read it in the book")
        .on_press(move |s: &mut App| s.open(id))
        .child(icon(&icons::BOOK, 15.0).color(p.on_accent));
    let pick =
        look.is_listed.then(|| el().pin(None, Some(8.0), Some(8.0), None).child(picking::pick_box(s, id, 22.0, p)));
    let ring = is_selected.then(|| {
        let out = Some(-3.0);
        el().key("ring").pin(out, out, out, out).radius(9.5).border(2.0, p.accent)
    });
    let card = col()
        .key(key)
        .size(look.width, height)
        .radius(7.0)
        .fill(p.bg2)
        .hover_group()
        .hover(p.ui.alpha(0.25))
        .cursor(Cursor::Pointer)
        .role("link")
        .label(format!("{quote}, {}", source(item)))
        .on_secondary_press(move |s: &mut App, at, _| {
            s.selected = Some(id);
            s.menu = Some((Menu::Item(id), at));
        })
        .child(el().pin(Some(7.0), Some(CARD_PAD), None, Some(CARD_PAD)).w(3.0).radius(1.5).fill(hue))
        .child(
            col()
                .w_full()
                .h_full()
                .pl(CARD_PAD + 4.0)
                .pr(CARD_PAD)
                .py(CARD_PAD)
                .gap(8.0)
                .child(marked(text(quote.clone()), &quote, &words, p).font(QUOTE).color(p.tx).wrap().max_lines(lines))
                .children(note.map(|n| noted(n, 2, p)))
                .child(el().grow(1.0))
                .child(
                    col()
                        .w_full()
                        .gap(1.0)
                        .child(marked(text(book.clone()), &book, &words, p).font(SMALL).color(p.tx2).truncate())
                        .children((!chapter.is_empty()).then(|| text(chapter).font(SMALL).color(p.tx3).truncate())),
                ),
        )
        .children(pick)
        .child(open)
        .children(ring);
    if look.is_listed { picking::pressable(card, id) } else { card.on_press(move |s: &mut App| s.show_item(id)) }
}

/// One in a list: the words beside their color, with the note under them.
pub fn quote(key: String, item: &Item, lines: usize, p: &Palette) -> El {
    let id = item.id;
    row()
        .key(key)
        .w_full()
        .px(10.0)
        .py(9.0)
        .gap(11.0)
        .radius(5.0)
        .hover_group()
        .hover(p.ui.alpha(0.3))
        .cursor(Cursor::Pointer)
        .role("link")
        .focusable(true)
        .label(item.title().to_owned())
        .on_press(move |s: &mut App| s.read_at(id))
        .on_secondary_press(move |s: &mut App, at, _| s.menu = Some((Menu::Item(id), at)))
        .child(el().w(3.0).radius(1.5).fill(p.highlight(color_of(item))))
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(5.0)
                .child(text(words_of(item)).font(BODY).color(p.tx).wrap().max_lines(lines))
                .children(note(item).map(|n| noted(n, 4, p))),
        )
}

/// The name of a chapter, over what's highlighted in it.
pub fn chapter(key: String, name: &str, p: &Palette) -> El {
    text(name.to_owned()).key(key).font(SMALL).color(p.tx3).px(10.0).pt(8.0).pb(2.0).truncate()
}

/// A book's highlights, by chapter.
pub fn list<'a>(key: &str, items: impl Iterator<Item = &'a Item>, lines: usize, p: &Palette) -> Vec<El> {
    let (mut rows, mut under) = (Vec::new(), None);
    for item in items {
        let name = item.value(id::CHAPTER_TITLE).texts().first();
        if name != under {
            rows.extend(name.map(|name| chapter(format!("{key}-under-{}", item.id), name, p)));
            under = name;
        }
        rows.push(quote(format!("{key}-{}", item.id), item, lines, p));
    }
    rows
}

/// What's highlighted in a book, on its page.
pub fn section(s: &App, book: &Item, p: &Palette) -> Option<El> {
    let id = book.id;
    let count = s.library.highlights_in(id).count();
    if count == 0 {
        return None;
    }
    let title = if count == 1 { "1 highlight".to_owned() } else { format!("{count} highlights") };
    let copy = icon_button("copy-highlights", &icons::COPY, "Copy them as Markdown", p)
        .on_press(move |s: &mut App, tx: &mut Tx| s.copy_highlights(id, tx));
    let more = (count > LISTED).then(|| {
        el().px(10.0).pt(4.0).child(
            text(format!("All {count}, beside the book"))
                .key("more-highlights")
                .font(TITLE)
                .color(p.accent)
                .cursor(Cursor::Pointer)
                .role("link")
                .focusable(true)
                .on_press(move |s: &mut App| s.read_highlights(id)),
        )
    });
    let head = row().w_full().gap(6.0).center_y().child(text(title).font(GROUP).color(p.tx)).child(copy);
    Some(
        col()
            .key("item-highlights")
            .w_full()
            .max_w(780.0)
            .pt(8.0)
            .gap(2.0)
            .child(head)
            .children(list("highlight", s.library.highlights_in(id).take(LISTED), 4, p))
            .children(more),
    )
}

/// A highlight's own page.
pub fn page(s: &App, item: &Item, p: &Palette, kit: &Kit, layer: &mut Vec<El>) -> El {
    let id = item.id;
    let book = item.highlight.as_ref().and_then(|h| s.library.item(h.book));
    let art = book.map(|book| {
        let of = book.id;
        let image = large_picture(s, book);
        let ratio = image.as_ref().map(|i| i.pixels().size()).filter(|(w, h)| *w > 0 && *h > 0);
        let ratio = ratio.map_or(2.0 / 3.0, |(w, h)| w as f32 / h as f32).clamp(0.5, 1.2);
        artwork(s, image, book, ratio, p)
            .key("highlight-cover")
            .w(150.0)
            .cursor(Cursor::Pointer)
            .role("link")
            .label(book.title().to_owned())
            .on_press(move |s: &mut App| s.show_item(of))
    });
    let from = book.map(|book| {
        let of = book.id;
        let title = text(book.title().to_owned())
            .key("highlight-book")
            .font(HEADING)
            .color(p.accent)
            .truncate()
            .shrink()
            .cursor(Cursor::Pointer)
            .role("link")
            .focusable(true)
            .on_press(move |s: &mut App| s.show_item(of));
        let chapter = item.value(id::CHAPTER_TITLE).texts().first();
        let chapter = chapter.map(|c| text(format!("  ·  {c}")).font(HEADING).color(p.tx2).truncate().shrink());
        row().w_full().center_y().child(title).children(chapter)
    });
    let is_there = book.is_some_and(|b| s.readable(b).is_some());
    let read = button("highlight-read", &icons::BOOK, "Read it in the book", true, p).help("Ctrl+O");
    let read = match is_there {
        true => read.on_press(move |s: &mut App| s.read_at(id)),
        false => read.disabled(true).opacity(0.5),
    };
    let words = item.title().to_owned();
    let copy = button("highlight-copy", &icons::COPY, "Copy", false, p)
        .on_press(move |_: &mut App, tx: &mut Tx| tx.copy(words.clone()));
    let remove = button("highlight-remove", &icons::TRASH, "Remove", false, p)
        .on_press(move |s: &mut App| s.remove_highlights(&[id]));
    let about = col()
        .key("item-about")
        .grow(1.0)
        .shrink()
        .min_w(260.0)
        .gap(12.0)
        .child(
            row().w_full().gap(16.0).child(el().w(4.0).radius(2.0).fill(p.highlight(color_of(item)))).child(
                text(item.title().to_owned())
                    .key("item-title")
                    .font(LARGE_QUOTE)
                    .color(p.tx)
                    .wrap()
                    .selectable(true)
                    .shrink()
                    .min_w(0.0),
            ),
        )
        .children(from)
        .child(row().pb(4.0).gap(8.0).flex_wrap().child(read).child(copy).child(remove))
        .child(divider(p))
        .child(properties::properties(s, item, p, kit, layer));
    let body = col()
        .key("item-body")
        .w_full()
        .max_w(900.0)
        .px(28.0)
        .pt(10.0)
        .pb(40.0)
        .gap(18.0)
        .child(back_button(s, p))
        .child(row().w_full().gap(28.0).items_start().children(art).child(about));
    col().key("item-page").w_full().h_full().scroll(ScrollSpec { stick_bottom: false }).child(body)
}

/// Whether something is a highlight.
pub fn is_one(s: &App, id: ItemId) -> bool {
    s.library.item(id).is_some_and(|i| i.highlight.is_some())
}
