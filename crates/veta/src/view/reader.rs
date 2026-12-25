//! A book that's open: its pages, with what's around them kept to two thin bars.

use rune::{Align, Drag, GrowthSpec, Phase, ScrollSpec, Span, WheelEvent, rich};
use veta_core::property::PropertyId;

use super::toolbar::{opener, select};
use super::*;
use crate::app::home::FINISHED;
use crate::app::reading::Side;
use crate::app::{Cell, Panel, Target};
use crate::reader::{Card, Facing, Look, Paper, Reader, SIZES, Spot, Width, color_of};

const BAR: f32 = 44.0;
const FOOT: f32 = 34.0;
const SIDE_W: f32 = 320.0;
const LINE: f32 = 30.0;
const HIT: f32 = 64.0;
/// How wide a highlight's card is, and a footnote's.
const CARD_W: f32 = 320.0;
const NOTE_W: f32 = 400.0;
const SELECTED_W: f32 = 330.0;
/// The room they'd like under what they're about. With less they go over it, if there's more there.
const CARD_H: f32 = 230.0;
/// What's above and below a card's edges, up to the pages' own.
const APART: f32 = 8.0;
/// The book's own typeface, in the list of them.
const OWN: &str = "The book's own";

pub fn page(s: &App, item: &Item, p: &Palette, kit: &Kit, layer: &mut Vec<El>) -> El {
    let Some(reader) = &s.reading.open else {
        return col().key("reader").w_full().h_full().fill(s.prefs.look.paper.colors(p).0);
    };
    col()
        .key("reader")
        .w_full()
        .h_full()
        .child(bar(s, reader, item, p, kit, layer))
        .child(pages(s, reader, item, p, kit))
        .child(foot(reader, p))
}

fn bar(s: &App, reader: &Reader, item: &Item, p: &Palette, kit: &Kit, layer: &mut Vec<El>) -> El {
    let tool = |key: &'static str, glyph, help: &str, on: bool| {
        let button = icon_button(key, glyph, help, p).size(30.0, 30.0);
        if on { button.fill(p.ui.alpha(0.6)) } else { button }
    };
    let contents = (!reader.contents.is_empty()).then(|| {
        tool("reader-contents", &icons::LIST, "Contents (T)", s.reading.side == Some(Side::Contents))
            .on_press(|s: &mut App| s.toggle_contents())
    });
    let is_searching = s.reading.side == Some(Side::Search);
    let search = tool("reader-search", &rune_kit::glyphs::SEARCH, "Search in the book (Ctrl+F)", is_searching)
        .on_press(move |s: &mut App| s.show_side((!is_searching).then_some(Side::Search)));
    let is_listing = s.reading.side == Some(Side::Highlights);
    let marks = tool("reader-highlights", &icons::MARKER, "Highlights (H)", is_listing)
        .on_press(|s: &mut App| s.toggle_highlights());
    let look = tool("look", &icons::LETTERS, "How pages look", s.panel == Some(Panel::Look));
    let look = opener(s, kit, layer, Panel::Look, look, &|above| look_body(s, reader, p, kit, above));
    let more = tool("reader-more", &icons::MORE, "More", s.panel == Some(Panel::Book));
    let more = opener(s, kit, layer, Panel::Book, more, &|_| book_body(s, item, p));
    let chapter = reader.heading.and_then(|n| reader.contents.get(n)).map(|h| h.title.clone());
    let title = row()
        .key("reader-title")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(8.0)
        .justify_center()
        .center_y()
        .child(text(item.title().to_owned()).font(TITLE).color(p.tx2).truncate().shrink())
        .children(
            chapter
                .filter(|c| c != item.title())
                .map(|c| text(format!("·  {c}")).key("reader-chapter").font(TITLE).color(p.tx3).truncate().shrink()),
        );
    row()
        .key("reader-bar")
        .w_full()
        .h(BAR)
        .px(10.0)
        .gap(4.0)
        .center_y()
        .fill(p.bg2)
        .child(row().w(190.0).gap(4.0).center_y().child(back_button(s, p).max_w(150.0)).children(contents))
        .child(title)
        .child(row().w(190.0).gap(4.0).center_y().justify_end().child(marks).child(search).child(look).child(more))
        .child(el().pin(Some(0.0), None, Some(0.0), Some(0.0)).h(1.0).fill(p.ui.alpha(0.6)))
}

/// The pages, on paper that fills the window.
fn pages(s: &App, reader: &Reader, item: &Item, p: &Palette, kit: &Kit) -> El {
    let own = *p;
    let sheets = reader.sheets.iter().enumerate().map(|(n, sheet)| {
        el().key(format!("sheet{n}"))
            .pin(Some(sheet.x), Some(0.0), None, None)
            .size(sheet.size[0], sheet.size[1])
            .pixels(&sheet.pixels)
            .instant_changes()
            .inert()
    });
    let turn = |key: &'static str, glyph, help: &str, forward: bool| {
        let left = (!forward).then_some(14.0);
        let button = icon_button(key, glyph, help, p)
            .size(36.0, 36.0)
            .radius(18.0)
            .fill(p.bg2.alpha(0.85))
            .on_press(move |s: &mut App| s.turn_page(forward));
        // As a strip as high as the page, so the button is in its middle.
        el().pin(left, Some(0.0), (forward).then_some(14.0), Some(0.0)).center_y().child(button.group_opacity(0.0, 1.0))
    };
    let area = el()
        .key("reader-pages")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .fill(s.prefs.look.paper.colors(p).0)
        .clip_soft(0.0)
        .hover_group()
        .cursor(if reader.link.is_some() { Cursor::Pointer } else { Cursor::Text })
        .role("document")
        .label("Pages")
        .on_layout_tx(move |s: &mut App, r, tx: &mut Tx| {
            s.set_book_area([r[2], r[3]], tx.scale(), own, tx);
        })
        .on_drag(|s: &mut App, d: &mut Drag, tx: &mut Tx| s.page_drag(d, tx))
        .on_wheel(|s: &mut App, e: WheelEvent, _| {
            let by = if e.dy.abs() >= e.dx.abs() { e.dy } else { e.dx };
            if by != 0.0 && !e.momentum {
                s.page_wheel(by, e.precise);
            }
            true
        })
        .on_pointer_move_local(|s: &mut App, e, tx| {
            let Some(reader) = &mut s.reading.open else { return };
            let link = reader.link_at([e.x, e.y]);
            if link == reader.link {
                return tx.live_only();
            }
            reader.link = link;
        })
        .children(sheets.collect::<Vec<_>>())
        .child(turn("page-back", &icons::BACK, "Page before (←)", false))
        .child(turn("page-on", &icons::FORWARD, "Next page (→)", true));
    let notes = reader.notes.iter().map(|&(id, [x, y])| {
        // As light as the text's own margin allows, so it doesn't draw the eye while reading.
        let ink = s.prefs.look.paper.colors(p).1.alpha(0.55);
        el().key(format!("note-on-{id}"))
            .pin(Some(x - 11.0), Some(y - 11.0), None, None)
            .size(22.0, 22.0)
            .center()
            .radius(4.0)
            .hover(ink.alpha(0.14))
            .cursor(Cursor::Pointer)
            .role("button")
            .label("Note")
            .on_press(move |s: &mut App| s.with_book(|r| r.set_card(Some(Card::Highlight(id)))))
            .child(icon(&icons::NOTE, 13.0).color(ink))
    });
    let card = reader.card().and_then(|(card, at)| match card {
        Card::Note(note) => Some(footnote(reader, note, at, p)),
        Card::Highlight(id) => Some(highlighted(s, reader, s.library.item(*id)?, at, p, kit)),
    });
    let selection = reader.selection.filter(|_| card.is_none());
    let area = area
        .children(notes.collect::<Vec<_>>())
        .children(selection.map(|at| selected(reader, at, &s.prefs.color, p)))
        .children(card);
    match s.reading.side {
        None => area,
        // It's gone once a chapter is chosen, so it can cover the page.
        Some(Side::Contents) => area.child(contents(reader, p)),
        // What's found has to be seen beside it, and so has what's highlighted.
        Some(Side::Search) => row().w_full().grow(1.0).min_h(0.0).child(search(reader, p)).child(area.h_full()),
        Some(Side::Highlights) => {
            row().w_full().grow(1.0).min_h(0.0).child(marked_list(s, item, p)).child(area.h_full())
        }
    }
}

/// Puts a card this wide by what it's about: under it, or over it where there's more room.
fn beside(card: El, reader: &Reader, at: Spot, width: f32, height: f32, p: &Palette) -> El {
    let [w, h] = reader.size();
    let left = (at.x - width / 2.0).clamp(APART, (w - width - APART).max(APART));
    let (over, under) = (at.top - 2.0 * APART, h - at.foot - 2.0 * APART);
    let is_under = under >= height.min(over);
    let card = card
        .max_w(width)
        .max_h(if is_under { under } else { over }.max(90.0))
        .radius(8.0)
        .fill(p.bg2)
        .border(1.0, p.ui)
        .shadow(0.0, 10.0, Color::BLACK.alpha(0.25))
        .cursor(Cursor::Default)
        // What's pressed on it isn't pressed on the page.
        .on_press(|_: &mut App| {})
        .on_wheel(|_: &mut App, _: WheelEvent, _| false);
    match is_under {
        true => card.pin(Some(left), Some(at.foot + APART), None, None),
        false => card.pin(Some(left), None, None, Some(h - at.top + APART)),
    }
}

/// What can be done with the text that's selected, under it.
fn selected(reader: &Reader, at: Spot, last: &str, p: &Palette) -> El {
    let colors =
        highlights::colors("highlight-in", None, p, |s: &mut App, color| _ = s.highlight_selected(Some(color)));
    let note = button("highlight-note", &icons::NOTE, "Note", false, p)
        .help(format!("Highlight it and write a note (N). H only highlights, in {}.", last.to_lowercase()))
        .on_press(|s: &mut App, tx: &mut Tx| s.note_down(tx));
    let copy = button("copy-text", &icons::COPY, "Copy", false, p).help("Copy (Ctrl+C)").on_press(
        |s: &mut App, tx: &mut Tx| {
            tx.copy(s.reading.open.as_ref().and_then(Reader::selected).unwrap_or_default());
            s.with_book(|r| _ = r.unselect());
        },
    );
    let line = el().w(1.0).h(18.0).fill(p.ui);
    let tools = row().padding(5.0).gap(6.0).center_y().child(colors).child(line).child(note).child(copy);
    beside(tools.key("selected-text"), reader, at, SELECTED_W, 40.0, p)
}

/// What there's to a highlight: its color, and what someone wrote about it.
fn highlighted(s: &App, reader: &Reader, item: &Item, at: Spot, p: &Palette, kit: &Kit) -> El {
    let id = item.id;
    let words = item.title().to_owned();
    let copy = icon_button("mark-copy", &icons::COPY, "Copy the words", p)
        .on_press(move |_: &mut App, tx: &mut Tx| tx.copy(words.clone()));
    let page = icon_button("mark-page", &icons::OPEN, "Its own page, with properties", p)
        .on_press(move |s: &mut App| s.show_item(id));
    let remove = icon_button("mark-remove", &icons::TRASH, "Remove the highlight", p)
        .on_press(move |s: &mut App| s.remove_highlights(&[id]));
    let head = row()
        .w_full()
        .gap(2.0)
        .center_y()
        .child(highlights::colors("mark", Some(color_of(item)), p, move |s, color| s.recolor(id, color)))
        .child(el().grow(1.0))
        .child(copy)
        .child(page)
        .child(remove);
    let cell = Cell::Value(PropertyId::from(self::id::NOTE));
    let editor = s.editor.as_ref().filter(|e| e.target == Target::Item(id) && e.cell == cell);
    let note = match (editor, item.value(self::id::NOTE).texts().first()) {
        (Some(editor), _) => row().w_full().child(properties::note_field(editor, &cell, kit)),
        (None, note) => {
            let ink = if note.is_some() { p.tx } else { p.tx3 };
            let shown = note.cloned().unwrap_or_else(|| "Write a note…".to_owned());
            let shown = text(shown).font(BODY).color(ink).wrap().shrink().min_w(0.0);
            row()
                .key("mark-note")
                .w_full()
                .px(6.0)
                .py(5.0)
                .radius(4.0)
                .hover(p.ui.alpha(0.3))
                .cursor(Cursor::Text)
                .role("button")
                .focusable(true)
                .label("Edit the note")
                .on_press(move |s: &mut App, tx: &mut Tx| s.edit_note(id, tx))
                .child(shown)
        }
    };
    let note = col().w_full().min_h(0.0).shrink().scroll(ScrollSpec { stick_bottom: false }).child(note);
    let card = col().key("highlight-card").w(CARD_W).padding(8.0).gap(6.0).child(head).child(note);
    beside(card, reader, at, CARD_W, CARD_H, p)
}

/// A footnote where it's referred to, so nobody loses their page over it.
fn footnote(reader: &Reader, note: &chapbook_reader::Note, at: Spot, p: &Palette) -> El {
    let to = note.href.clone();
    let go = text("Go to it")
        .key("footnote-go")
        .font(SMALL)
        .color(p.accent)
        .cursor(Cursor::Pointer)
        .role("link")
        .focusable(true)
        .on_press(move |s: &mut App, tx: &mut Tx| {
            s.close_card();
            s.follow_link(&to, tx);
        });
    let head = row()
        .w_full()
        .center_y()
        .child(text(format!("Note {}", note.label)).font(SMALL).color(p.tx3).grow(1.0))
        .child(go);
    let paragraphs = note.paragraphs.iter().enumerate().map(|(n, runs)| {
        let mut words = String::new();
        let mut slanted = Vec::new();
        for run in runs {
            let from = words.len();
            words.push_str(&run.text);
            if run.italic {
                slanted.push(Span { italic: true, ..Span::new(from, words.len()) });
            }
        }
        rich(words, slanted)
            .key(format!("footnote{n}"))
            .font(TextStyle::new(14.0, 400.0).lh(20.0))
            .color(p.tx)
            .wrap()
            .selectable(true)
    });
    let body = col()
        .key("footnote-text")
        .w_full()
        .gap(8.0)
        .min_h(0.0)
        .shrink()
        .scroll(ScrollSpec { stick_bottom: false })
        .children(paragraphs);
    let card = col().key("footnote").w(NOTE_W).px(14.0).py(11.0).gap(7.0).child(head).child(body);
    beside(card, reader, at, NOTE_W, CARD_H, p)
}

/// The book's highlights beside its pages, by chapter.
fn marked_list(s: &App, item: &Item, p: &Palette) -> El {
    let id = item.id;
    let count = s.library.highlights_in(id).count();
    let title = match count {
        0 => "Highlights".to_owned(),
        1 => "1 highlight".to_owned(),
        n => format!("{n} highlights"),
    };
    let copy = (count > 0).then(|| {
        icon_button("copy-highlights", &icons::COPY, "Copy them as Markdown", p)
            .on_press(move |s: &mut App, tx: &mut Tx| s.copy_highlights(id, tx))
    });
    let head = row()
        .w_full()
        .h(44.0)
        .pl(16.0)
        .pr(10.0)
        .gap(2.0)
        .center_y()
        .child(text(title).key("highlight-count").font(HEADING).color(p.tx).grow(1.0))
        .children(copy)
        .child(close(p));
    let rows = highlights::list("listed", s.library.highlights_in(id), 5, p);
    let empty = (count == 0).then(|| {
        let how = "Select some words to highlight them, or to write a note about them. They're listed here, and in a view of all your books' highlights.";
        text(how).font(BODY).color(p.tx3).wrap().px(10.0)
    });
    let rows = col().key("listed-rows").w_full().px(6.0).pb(12.0).gap(1.0).children(rows).children(empty);
    let list = col().key("listed").w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec { stick_bottom: false });
    side("reader-marks", false, head, list.child(rows), p)
}

fn foot(reader: &Reader, p: &Palette) -> El {
    let left = match reader.pages_left() {
        _ if reader.is_at_end() => "The end".to_owned(),
        Some(0) => "Last page of this chapter".to_owned(),
        Some(1) => "1 page left in this chapter".to_owned(),
        Some(n) => format!("{n} pages left in this chapter"),
        None => String::new(),
    };
    let part = reader.progress() as f32;
    let ticks = reader.starts();
    // More would be a line of their own.
    let ticks = ticks.iter().filter(|at| ticks.len() <= 80 && **at > 0.005 && **at < 0.995).map(|at| {
        // Its right edge is where the part starts.
        let mark = el().pin(None, Some(0.0), Some(0.0), None).size(1.0, 8.0).fill(p.tx3.alpha(0.55));
        el().pin(Some(0.0), Some(6.0), None, None).w_frac(*at).h(8.0).inert().child(mark)
    });
    let track = el()
        .key("reader-progress")
        .role("slider")
        .label("How far through the book")
        .a11y_value(format!("{}%", (part * 100.0).floor()))
        .focusable(true)
        .grow(1.0)
        .h(20.0)
        .center_y()
        .cursor(Cursor::Pointer)
        .on_step(|s: &mut App, steps, _| s.turn_page(steps > 0))
        .on_drag(|s: &mut App, d: &mut Drag, _: &mut Tx| {
            let to = (d.x / d.w.max(1.0)).clamp(0.0, 1.0);
            if d.phase == Phase::Up && !d.cancelled() {
                s.with_book(|r| r.go_to_progress(to));
            }
        })
        .child(
            el().w_full().h(3.0).radius(1.5).fill(p.ui.alpha(0.8)).child(
                el().h_full()
                    .w_frac(part)
                    .radius(1.5)
                    .fill(p.accent)
                    .motion(SNAPPY)
                    .child(el().size(9.0, 9.0).radius(4.5).fill(p.accent).pin(None, Some(-3.0), Some(-4.5), None)),
            ),
        )
        .children(ticks);
    let back = reader.can_go_back().then(|| {
        text("Back to where you were")
            .key("reader-return")
            .font(SMALL)
            .color(p.accent)
            .px(6.0)
            .py(3.0)
            .radius(4.0)
            .hover(p.ui.alpha(0.5))
            .cursor(Cursor::Pointer)
            .role("button")
            .help("Alt+←")
            .on_press(|s: &mut App| s.with_book(|r| _ = r.go_back()))
    });
    row()
        .key("reader-foot")
        .w_full()
        .h(FOOT)
        .px(16.0)
        .gap(14.0)
        .center_y()
        .fill(p.bg2)
        .child(text(left).key("pages-left").font(SMALL).color(p.tx3).w(190.0).truncate())
        .child(track)
        .children(back)
        .child(
            text(format!("{}%", (part * 100.0).floor()))
                .key("read-part")
                .font(NUM)
                .color(p.tx2)
                .w(40.0)
                .align(Align::End),
        )
        .child(el().pin(Some(0.0), Some(0.0), Some(0.0), None).h(1.0).fill(p.ui.alpha(0.6)))
}

/// A panel at the left, over the page or beside it.
fn side(key: &'static str, is_over: bool, head: El, body: El, p: &Palette) -> El {
    let panel = col().key(key).w(SIDE_W).fill(p.bg2);
    let panel = match is_over {
        true => panel.pin(Some(12.0), Some(12.0), None, Some(12.0)).radius(7.0).border(1.0, p.ui.alpha(0.7)).shadow(
            0.0,
            10.0,
            Color::BLACK.alpha(0.28),
        ),
        false => panel.h_full().child(el().pin(None, Some(0.0), Some(0.0), Some(0.0)).w(1.0).fill(p.ui.alpha(0.7))),
    };
    panel
        .cursor(Cursor::Default)
        // What's pressed on it isn't pressed on the page.
        .on_press(|_: &mut App| {})
        .on_wheel(|_: &mut App, _: WheelEvent, _| false)
        .child(head)
        .child(body)
}

fn close(p: &Palette) -> El {
    icon_button("side-close", &rune_kit::glyphs::CLOSE, "Close (Esc)", p).on_press(|s: &mut App| s.show_side(None))
}

fn contents(reader: &Reader, p: &Palette) -> El {
    let own = *p;
    let head = row()
        .w_full()
        .h(44.0)
        .pl(16.0)
        .pr(10.0)
        .center_y()
        .child(text("Contents").font(HEADING).color(p.tx).grow(1.0))
        .child(close(p));
    let rows = col()
        .key("contents-rows")
        .w_full()
        .px(8.0)
        .pb(8.0)
        .growth(GrowthSpec::default())
        .virtual_rows(
            reader.contents.len(),
            LINE,
            |_: &App, n| format!("heading{n}").into(),
            move |s: &App, n| match s.reading.open.as_ref().and_then(|r| Some((r, r.contents.get(n)?))) {
                Some((reader, heading)) => {
                    let is_here = reader.heading == Some(n);
                    row()
                        .key(format!("heading{n}"))
                        .w_full()
                        .h(LINE)
                        .pl(8.0 + 14.0 * heading.depth.min(6) as f32)
                        .pr(8.0)
                        .center_y()
                        .radius(4.0)
                        .fill(own.ui.alpha(if is_here { 0.45 } else { 0.0 }))
                        .hover(own.ui.alpha(0.3))
                        .cursor(Cursor::Pointer)
                        .role("link")
                        .label(heading.title.clone())
                        .help(heading.title.clone())
                        .on_press(move |s: &mut App| {
                            s.with_book(|r| r.go_to_heading(n));
                            s.show_side(None);
                        })
                        .child(
                            text(heading.title.clone())
                                .font(if heading.depth == 0 { TITLE } else { BODY })
                                .color(if is_here { own.accent } else { own.tx })
                                .truncate(),
                        )
                }
                None => el(),
            },
        )
        .virtual_rows_version(reader.contents.len());
    let list = col().key("contents-list").w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec { stick_bottom: false });
    side("contents", true, head, list.child(rows), p)
}

fn search(reader: &Reader, p: &Palette) -> El {
    let own = *p;
    let found = &reader.search;
    let kit = Kit::from_palette(PaletteSeed { bg: p.bg2, fg: p.tx, accent: p.accent });
    let input = TextInput::new(&found.input)
        .placeholder("Search in the book")
        .label("Search in the book")
        .leading_icon(&rune_kit::glyphs::SEARCH)
        .width(Some(SIDE_W - 66.0))
        .on_edit(|s: &mut App| s.search_input())
        .on_change(|s: &mut App, _| s.with_book(Reader::start_search))
        .on_key(|s: &mut App, ev, tx| match ev.key {
            rune::Key::Enter => {
                s.with_book(|r| r.step_hit(!ev.mods.shift));
                true
            }
            rune::Key::Escape => {
                tx.blur();
                s.show_side(None);
                true
            }
            _ => false,
        })
        .build(&kit)
        .key("book-search");
    let count = match found.hits.len() {
        _ if !found.has_asked() => String::new(),
        0 if found.is_running() => "Searching…".to_owned(),
        0 => "Not found in this book".to_owned(),
        n if found.is_running() => format!("{n} so far…"),
        1 => "Found once".to_owned(),
        n => format!("Found {n} times"),
    };
    let head = col()
        .w_full()
        .padding(12.0)
        .gap(8.0)
        .child(row().w_full().gap(6.0).center_y().child(input).child(close(p)))
        .children((!count.is_empty()).then(|| text(count).key("found-count").font(SMALL).color(p.tx3)));
    let rows = col()
        .key("found-rows")
        .w_full()
        .px(8.0)
        .pb(8.0)
        .growth(GrowthSpec::default())
        .virtual_rows(
            found.hits.len(),
            HIT,
            |_: &App, n| format!("found{n}").into(),
            move |s: &App, n| match s.reading.open.as_ref().and_then(|r| Some((r, r.search.hits.get(n)?))) {
                Some((reader, hit)) => {
                    let (from, to) = hit.match_range;
                    let byte = |at: u32| hit.context.char_indices().nth(at as usize).map_or(hit.context.len(), |c| c.0);
                    let mark = rune::TextHighlight::new(byte(from)..byte(to), own.accent.alpha(0.3));
                    let chapter = reader.chapter_of(hit.locator).unwrap_or_default().to_owned();
                    col()
                        .key(format!("found{n}"))
                        .w_full()
                        .h(HIT)
                        .px(8.0)
                        .py(6.0)
                        .gap(2.0)
                        .radius(4.0)
                        .fill(own.ui.alpha(if reader.search.at == Some(n) { 0.45 } else { 0.0 }))
                        .hover(own.ui.alpha(0.3))
                        .cursor(Cursor::Pointer)
                        .role("link")
                        .label(hit.context.clone())
                        .on_press(move |s: &mut App| s.with_book(|r| r.go_to_hit(n)))
                        .child(
                            text(hit.context.clone()).font(BODY).color(own.tx).max_lines(2).text_highlights(vec![mark]),
                        )
                        .child(text(chapter).font(SMALL).color(own.tx3).truncate())
                }
                None => el(),
            },
        )
        .virtual_rows_version((found.hits.len(), found.at));
    let list = col().key("found-list").w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec { stick_bottom: false });
    side("book-find", false, head, list.child(rows), p)
}

/// Size, typeface, spacing, width and paper.
fn look_body(s: &App, reader: &Reader, p: &Palette, kit: &Kit, above: &mut Vec<El>) -> El {
    let look = &s.prefs.look;
    let line = |label: &str, control: El| {
        row()
            .w_full()
            .h(32.0)
            .gap(10.0)
            .center_y()
            .child(text(label.to_owned()).font(BODY).color(p.tx2).w(64.0))
            .child(el().grow(1.0))
            .child(control)
    };
    let step = |key: &'static str, sign: &'static str, help: &str, by: f32| {
        el().key(key)
            .size(34.0, 26.0)
            .center()
            .child(text(sign).font(TextStyle::new(if by > 0.0 { 17.0 } else { 12.5 }, 600.0)).color(p.tx))
            .radius(4.0)
            .fill(p.ui.alpha(0.4))
            .hover(p.ui.alpha(0.6))
            .cursor(Cursor::Pointer)
            .role("button")
            .label(help.to_owned())
            .help(help.to_owned())
            .on_press(move |s: &mut App| s.resize_text(by))
    };
    let percent = format!("{}%", (look.size.clamp(*SIZES.start(), *SIZES.end()) * 100.0).round());
    let size = row()
        .gap(8.0)
        .center_y()
        .child(step("text-smaller", "A", "Smaller (Ctrl+-)", -0.05))
        .child(text(percent).key("text-size").font(NUM).color(p.tx2).w(40.0).align(Align::Center))
        .child(step("text-larger", "A", "Larger (Ctrl+=)", 0.05));
    let faces = reader.faces();
    let options: Vec<&str> = std::iter::once(OWN).chain(faces.iter().map(String::as_str)).collect();
    let font = look.font.as_deref().unwrap_or(OWN);
    let font = select(s, kit, above, "text-font".into(), &options, font, 190.0, |s, chosen| {
        let font = (chosen != OWN).then(|| chosen.to_owned());
        s.change_look(|look| look.font = font);
    });
    let spacings =
        [("own", "Book's", None), ("tight", "Tight", None), ("even", "Even", None), ("loose", "Loose", None)];
    let spacing = match look.spacing {
        None => "own",
        Some(s) if s < 1.4 => "tight",
        Some(s) if s < 1.65 => "even",
        Some(_) => "loose",
    };
    let spacing = segments("text-spacing", &spacings, spacing, p, |s: &mut App, chosen| {
        let spacing = match chosen {
            "tight" => Some(1.3),
            "even" => Some(1.5),
            "loose" => Some(1.8),
            _ => None,
        };
        s.change_look(|look| look.spacing = spacing);
    });
    let widths = [("narrow", "Narrow", None), ("medium", "Medium", None), ("wide", "Wide", None)];
    let width = match look.width {
        Width::Narrow => "narrow",
        Width::Medium => "medium",
        Width::Wide => "wide",
    };
    let width = segments("text-width", &widths, width, p, |s: &mut App, chosen| {
        let width = match chosen {
            "narrow" => Width::Narrow,
            "wide" => Width::Wide,
            _ => Width::Medium,
        };
        s.change_look(|look| look.width = width);
    });
    let facings = [("auto", "As fits", None), ("one", "One", None), ("two", "Two", None)];
    let facing = match look.facing {
        Facing::Auto => "auto",
        Facing::One => "one",
        Facing::Two => "two",
    };
    let facing = segments("pages-shown", &facings, facing, p, |s: &mut App, chosen| {
        let facing = match chosen {
            "one" => Facing::One,
            "two" => Facing::Two,
            _ => Facing::Auto,
        };
        s.change_look(|look| look.facing = facing);
    });
    let papers = Paper::ALL.into_iter().map(|paper| {
        let (ground, ink) = paper.colors(p);
        let is_on = look.paper == paper;
        col()
            .key(format!("paper-{}", paper.name().to_lowercase().replace(' ', "-")))
            .grow(1.0)
            .h(44.0)
            .center()
            .radius(6.0)
            .fill(ground)
            .border(if is_on { 2.0 } else { 1.0 }, if is_on { p.accent } else { p.ui2.alpha(0.6) })
            .cursor(Cursor::Pointer)
            .role("radio")
            .checked(is_on)
            .label(paper.name())
            .on_press(move |s: &mut App| s.change_look(|look| look.paper = paper))
            .child(text(paper.name()).font(SMALL).color(ink))
    });
    let justify = check_row("text-justify".into(), "Even right edge, with hyphens", look.is_justified, p)
        .on_press(|s: &mut App| s.change_look(|look| look.is_justified ^= true));
    let styles = check_row("book-styles".into(), "The book's own styles", look.has_book_styles, p)
        .on_press(|s: &mut App| s.change_look(|look| look.has_book_styles ^= true));
    let reset = (*look != Look::default()).then(|| {
        menu_row("look-reset", &icons::UNDO, "As it was at first", p)
            .on_press(|s: &mut App| s.change_look(|look| *look = Look::default()))
    });
    col()
        .w(352.0)
        .padding(12.0)
        .gap(6.0)
        .child(row().w_full().gap(6.0).pb(4.0).children(papers))
        .child(line("Size", size))
        .child(line("Typeface", font))
        .child(line("Lines", spacing))
        .child(line("Width", width))
        .child(line("Pages", facing))
        .child(justify)
        .child(styles)
        .children(reset)
}

/// What else can be done with the book.
fn book_body(s: &App, item: &Item, p: &Palette) -> El {
    let id = item.id;
    let is_finished = veta_core::has_status(item, FINISHED);
    let mark = if is_finished { "Not finished" } else { "Mark as finished" };
    let act = |key: &'static str, glyph, label: &str, act: fn(&mut App, veta_core::item::ItemId)| {
        menu_row(key, glyph, label, p).w_full().on_press(move |s: &mut App| {
            s.close_panel();
            act(s, id);
        })
    };
    let path = s.reading.open.as_ref().and_then(|r| item.files.iter().find(|f| f.id == r.file)).map(|f| f.path.clone());
    let elsewhere = path.map(|path| {
        menu_row("book-elsewhere", &icons::OPEN, "Open in another app", p).w_full().on_press(move |s: &mut App| {
            s.close_panel();
            s.open_file(id, &path);
        })
    });
    col()
        .w(230.0)
        .padding(6.0)
        .child(act("book-page", &icons::BOOK, "The book's page", |s, id| s.show_item(id)))
        .child(menu_row("book-finished", &rune_kit::glyphs::CHECK_SMALL, mark, p).w_full().on_press(
            move |s: &mut App| {
                s.close_panel();
                s.set_status(&[id], (!is_finished).then_some(FINISHED));
            },
        ))
        .children(elsewhere)
        .child(act("book-reveal", &icons::FOLDER, "Show in folder", |s, id| s.reveal(id)))
}
