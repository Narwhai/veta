//! An item's page: its picture, what it is, its properties, and the files it comes in.

use rune::ScrollSpec;

use super::toolbar::select;
use super::*;
use crate::files;

/// How large the picture is: a book's cover by its width, a film's still by its own shape.
const COVER_W: f32 = 220.0;
const STILL_W: f32 = 340.0;

pub fn page(s: &App, item: &Item, p: &Palette, kit: &Kit, layer: &mut Vec<El>) -> El {
    let id = item.id;
    let image = picture(s, item);
    let is_book = item.item_type == ItemType::Book;
    let has_poster = item.film().is_some_and(|f| f.poster.is_some());
    let ratio =
        image.as_ref().map(|i| i.pixels().size()).filter(|(w, h)| *w > 0 && *h > 0).map(|(w, h)| w as f32 / h as f32);
    let ratio = ratio.unwrap_or(if is_book || has_poster { 2.0 / 3.0 } else { 16.0 / 9.0 }).clamp(0.5, 2.6);
    let width = if ratio < 1.0 { COVER_W } else { STILL_W };
    let art = artwork(image, item, ratio, p).key("item-art").w(width);

    let open = button("item-open", &icons::OPEN, if is_book { "Read" } else { "Watch" }, true, p)
        .help("Open in its app (Ctrl+O)");
    let open = match item.is_available() {
        true => open.on_press(move |s: &mut App| s.open(id)),
        false => open.disabled(true).opacity(0.5),
    };
    let folder =
        button("item-reveal", &icons::FOLDER, "Show in folder", false, p).on_press(move |s: &mut App| s.reveal(id));
    // What was measured, just below, has a video's length.
    let under = if item.item_type == ItemType::Video { String::new() } else { byline(item) };
    let types = ItemType::ALL.map(ItemType::label);
    let kind = select(s, kit, layer, "item-type".into(), &types, item.item_type.label(), 104.0, move |s, label| {
        if let Some(t) = ItemType::ALL.into_iter().find(|t| t.label() == label) {
            s.set_type(id, t);
        }
    });
    let about = col()
        .key("item-about")
        .grow(1.0)
        .shrink()
        .min_w(260.0)
        .gap(6.0)
        .child(text(item.title().to_owned()).key("item-title").font(PAGE_TITLE).color(p.tx).wrap().selectable(true))
        .children((!under.is_empty()).then(|| text(under).key("item-byline").font(HEADING).color(p.tx2).wrap()))
        .child(
            row()
                .pt(2.0)
                .gap(10.0)
                .center_y()
                .child(kind)
                .child(text(measured(item)).key("item-measured").font(BODY).color(p.tx3).wrap().shrink()),
        )
        .child(
            row().pt(8.0).pb(8.0).gap(8.0).flex_wrap().child(open).child(folder).children(films::actions(s, item, p)),
        )
        .children(films::chooser(s, item, p, kit).map(|c| el().w_full().pb(8.0).child(c)))
        .child(divider(p))
        .child(properties::properties(s, item, p, kit, layer));
    let body = col()
        .key("item-body")
        .w_full()
        .max_w(1080.0)
        .px(28.0)
        .pt(10.0)
        .pb(40.0)
        .gap(14.0)
        .child(back_button(s, p))
        .child(row().w_full().gap(28.0).items_start().child(art).child(about))
        .child(files_section(item, p));
    col().key("item-page").w_full().h_full().scroll(ScrollSpec { stick_bottom: false }).child(body)
}

/// What was measured from its files: "2:32:10 · 1080p · H.264 · MKV · 4.1 GB".
fn measured(item: &Item) -> String {
    let parts = [
        (id::DURATION, Kind::Duration),
        (id::RESOLUTION, Kind::Text),
        (id::VIDEO_CODEC, Kind::Text),
        (id::FORMAT, Kind::List),
        (id::SIZE, Kind::Size),
    ];
    parts.into_iter().filter_map(|(id, kind)| shown(kind, item.value(id))).collect::<Vec<_>>().join("  ·  ")
}

fn files_section(item: &Item, p: &Palette) -> El {
    let several = item.files.len() > 1;
    let title = if several { format!("{} files", item.files.len()) } else { "File".to_owned() };
    let rows = item.files.iter().enumerate().map(|(n, file)| {
        let (id, to_open, to_show) = (file.id, file.path.clone(), file.path.clone());
        let name = file.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let folder = file.path.parent().map(|f| f.display().to_string()).unwrap_or_default();
        let gone = file.missing_since.is_some();
        let words = col()
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .gap(1.0)
            .child(text(name).font(BODY).color(if gone { p.tx3 } else { p.tx }).truncate())
            .child(text(folder).font(SMALL).color(p.tx3).truncate());
        let size = match gone {
            true => text("Not found").font(SMALL).color(p.red),
            false => text(Kind::Size.display(&Value::Number(file.size as f64))).font(NUM).color(p.tx3),
        };
        let open = icon_button(format!("file{n}-open"), &icons::OPEN, "Open in its app", p)
            .on_press(move |s: &mut App| s.act_on_file(&to_open, files::open));
        let show = icon_button(format!("file{n}-show"), &icons::FOLDER, "Show in folder", p)
            .on_press(move |s: &mut App| s.act_on_file(&to_show, files::reveal));
        let split = several.then(|| {
            icon_button(format!("file{n}-split"), &icons::SPLIT, "This isn't the same thing: give it its own page", p)
                .on_press(move |s: &mut App| s.split(id))
        });
        row()
            .key(format!("file{n}"))
            .w_full()
            .px(12.0)
            .py(7.0)
            .gap(8.0)
            .center_y()
            .radius(5.0)
            .fill(p.ui.alpha(0.2))
            .child(words)
            .child(size)
            .children((!gone).then_some(open))
            .child(show)
            .children(split)
    });
    col().key("item-files").w_full().pt(8.0).gap(6.0).child(text(title).font(GROUP).color(p.tx)).children(rows)
}
