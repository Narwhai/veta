//! An item's page: its picture, what it is, its properties, and the files it comes in.

use rune::ScrollSpec;

use super::toolbar::select;
use super::*;

/// How large the picture is: a book's cover by its width, a film's still by its own shape.
const COVER_W: f32 = 220.0;
const STILL_W: f32 = 340.0;
const SQUARE_W: f32 = 270.0;

pub fn page(s: &App, item: &Item, p: &Palette, kit: &Kit, layer: &mut Vec<El>) -> El {
    if item.highlight.is_some() {
        return highlights::page(s, item, p, kit, layer);
    }
    let id = item.id;
    let image = large_picture(s, item);
    let (is_read, is_heard) = (item.item_type.is_read(), item.item_type.is_heard());
    let has_poster = item.film().is_some_and(|f| f.poster.is_some());
    let ratio =
        image.as_ref().map(|i| i.pixels().size()).filter(|(w, h)| *w > 0 && *h > 0).map(|(w, h)| w as f32 / h as f32);
    let is_square = is_heard || item.person.is_some() || item.item_type == ItemType::Game;
    let usual = match (is_square, is_read || has_poster) {
        (true, _) => 1.0,
        (_, true) => 2.0 / 3.0,
        _ => 16.0 / 9.0,
    };
    let ratio = ratio.filter(|_| item.person.is_none()).unwrap_or(usual).clamp(0.5, 2.6);
    let width = match () {
        _ if ratio < 0.9 || item.person.is_some() => COVER_W,
        _ if ratio < 1.2 => SQUARE_W,
        _ => STILL_W,
    };
    let art = artwork(s, image, item, ratio, p).key("item-art").w(width);

    let plays = s.plays(item);
    let verb = match () {
        _ if s.is_playing(id) => "Pause",
        _ if s.is_current(id) => "Continue",
        _ if is_read => "Read",
        _ if is_heard || item.item_type == ItemType::Game => "Play",
        _ => "Watch",
    };
    let reads = s.readable(item).is_some();
    let heard = item.place.filter(|_| plays && !s.is_current(id)).and_then(|place| item.heard(place));
    let read = item.progress().filter(|_| reads);
    let is_begun = heard.is_some() || read.is_some();
    let next = s.next_part.filter(|_| item.is_series()).and_then(|id| s.library.item(id)).and_then(Item::label);
    let word = match next {
        Some(next) => format!("{verb} {next}"),
        None if item.is_series() => format!("{verb} again"),
        None if let Some(part) = read => format!("Continue at {}%", (part * 100.0).floor()),
        None if let Some((behind, _)) = heard => {
            format!("Continue from {}", Kind::Duration.display(&Value::Number(behind.floor())))
        }
        None => verb.to_owned(),
    };
    let (glyph, help) = match plays {
        true if s.is_playing(id) => (&icons::PAUSE, "Pause (Space)"),
        true => (&icons::PLAY, "Play (Ctrl+O)"),
        false if reads => (&icons::BOOK, "Read (Ctrl+O)"),
        false => (&icons::OPEN, "Open in its app (Ctrl+O)"),
    };
    let open = button("item-open", glyph, &word, true, p).help(help);
    let open = match s.library.is_available(item) {
        true => open.on_press(move |s: &mut App| s.open(id)),
        false => open.disabled(true).opacity(0.5),
    };
    let folder =
        button("item-reveal", &icons::FOLDER, "Show in folder", false, p).on_press(move |s: &mut App| s.reveal(id));
    let shuffle = (plays && item.item_type == ItemType::Album).then(|| {
        button("item-shuffle", &icons::SHUFFLE, "Shuffle", false, p).on_press(move |s: &mut App| s.play_shuffled(id))
    });
    let again = is_begun.then(|| {
        button("item-again", &icons::UNDO, "From the start", false, p)
            .on_press(move |s: &mut App| if reads { s.read_again(id) } else { s.play_again(id) })
    });
    let peri =
        s.peri.as_ref().filter(|_| item.item_type == ItemType::Album && s.library.is_available(item)).map(|_| {
            button("item-peri", &icons::OPEN, "Open in Peri", false, p).on_press(move |s: &mut App| s.open_in_peri(id))
        });
    // What was measured, just below, has a video's length.
    let by = people::byline(s, item, p);
    let under = match item.item_type {
        _ if by.is_some() => String::new(),
        ItemType::Person => {
            let roles = Some(item.value(id::ROLE).texts().join(", "));
            [roles, works_of(item)].into_iter().flatten().collect::<Vec<_>>().join("  ·  ")
        }
        // Its series is right above.
        ItemType::Video | ItemType::Episode | ItemType::Volume => String::new(),
        _ => byline(s, item),
    };
    let types: Vec<&str> = s.types_for(item).into_iter().map(ItemType::label).collect();
    let kind = match types.len() {
        // There's nothing else it could be.
        0 | 1 => text(item.item_type.label()).key("item-type").font(BODY).color(p.tx2),
        _ => select(s, kit, layer, "item-type".into(), &types, item.item_type.label(), 104.0, move |s, label| {
            if let Some(t) = ItemType::ALL.into_iter().find(|t| t.label() == label) {
                s.set_type(id, t);
            }
        }),
    };
    // An episode's way to its show.
    let series = item.parent.and_then(|parent| s.library.item(parent)).map(|series| {
        let id = series.id;
        let label = item.label().map(|l| format!("  ·  {l}")).unwrap_or_default();
        text(format!("{}{label}", series.title()))
            .key("item-series")
            .font(TITLE)
            .color(p.accent)
            .cursor(Cursor::Pointer)
            .role("link")
            .focusable(true)
            .on_press(move |s: &mut App| s.show_item(id))
            .self_start()
    });
    let introduction = item.value(id::DESCRIPTION).texts().first().cloned().filter(|_| item.is_series());
    let introduction = introduction
        .map(|t| text(t).key("item-introduction").font(BODY).color(p.tx2).wrap().max_lines(6).selectable(true));
    let about = col()
        .key("item-about")
        .grow(1.0)
        .shrink()
        .min_w(260.0)
        .gap(6.0)
        .children(series)
        .child(text(item.title().to_owned()).key("item-title").font(PAGE_TITLE).color(p.tx).wrap().selectable(true))
        .children(by)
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
            row()
                .pt(8.0)
                .pb(8.0)
                .gap(8.0)
                .flex_wrap()
                .children(item.person.is_none().then_some(open))
                .children(shuffle)
                .children(again)
                .children(peri)
                .children(item.person.is_none().then_some(folder))
                .children(person_page(item, p))
                .children(films::actions(s, item, p))
                .children(merging::action(s, item, p)),
        )
        .children(films::chooser(s, item, p, kit).map(|c| el().w_full().pb(8.0).child(c)))
        .children(merging::chooser(s, item, p, kit).map(|c| el().w_full().pb(8.0).child(c)))
        .children(introduction);
    // A series' details come after what's in it, which is what someone opens it for.
    let details = properties::properties(s, item, p, kit, layer);
    let (about, below) = match item.is_series() {
        false if item.person.is_some() => (about.child(divider(p)).child(details), people::works(s, item, p)),
        true => {
            let details = col()
                .key("item-details")
                .w_full()
                .max_w(780.0)
                .pt(8.0)
                .gap(8.0)
                .child(text("Details").font(HEADING).color(p.tx))
                .child(details);
            (about, vec![series::parts(s, item, p), details])
        }
        false => {
            let files = if item.item_type.has_tracks() { tracks::section(s, item, p) } else { files_section(item, p) };
            let marked = highlights::section(s, item, p);
            (about.child(divider(p)).child(details), marked.into_iter().chain([files]).collect())
        }
    };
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
        .children(below);
    col().key("item-page").w_full().h_full().scroll(ScrollSpec { stick_bottom: false }).child(body)
}

/// Where someone's page elsewhere is.
fn person_page(item: &Item, p: &Palette) -> Option<El> {
    let person = item.person.as_ref()?;
    let (url, site) = (person.page.clone()?, person.numbers.first()?.0.name());
    let page = button("person-page", &icons::LINK, site, false, p).help(format!("Their page on {site}"));
    Some(page.on_press(move |s: &mut App, tx: &mut Tx| {
        if let Err(e) = tx.open_url(&url) {
            s.say(format!("Couldn't open {site}: {e:?}"));
        }
    }))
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
    let pages = shown(Kind::Number, item.value(id::PAGES)).map(|n| format!("{n} pages"));
    let songs = item.item_type.has_tracks().then(|| tracks::count(item));
    let measured = parts.into_iter().filter_map(|(id, kind)| shown(kind, item.value(id)));
    songs.into_iter().chain(pages).chain(measured).collect::<Vec<_>>().join("  ·  ")
}

fn files_section(item: &Item, p: &Palette) -> El {
    let (item_id, several) = (item.id, item.files.len() > 1);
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
            .on_press(move |s: &mut App| s.open_file(item_id, &to_open));
        let show = icon_button(format!("file{n}-show"), &icons::FOLDER, "Show in folder", p)
            .on_press(move |s: &mut App| s.reveal_file(&to_show));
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
