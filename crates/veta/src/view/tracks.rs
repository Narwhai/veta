//! What's on an album, or the parts of an audiobook. They're its files, so they have no pages of
//! their own.

use veta_core::item::File;
use veta_core::value::text_key;

use super::*;
use crate::app::Menu;
use crate::player::audio::can_play;

/// How many things are on it, as people would say it: "12 songs".
pub fn count(item: &Item) -> String {
    let n = item.tracks().len();
    let word = if item.item_type == ItemType::Audiobook { "part" } else { "song" };
    format!("{n} {word}{}", if n == 1 { "" } else { "s" })
}

pub fn section(s: &App, item: &Item, p: &Palette) -> El {
    let tracks = item.tracks();
    let disc = |f: &File| f.track.as_ref().and_then(|t| t.disc).unwrap_or(1);
    let mut discs: Vec<u32> = tracks.iter().map(|f| disc(f)).collect();
    discs.dedup();
    // Whose album it is goes without saying.
    let whole = [id::ARTIST, id::AUTHOR].iter().flat_map(|p| item.value(p).texts()).cloned().collect::<Vec<_>>();
    let mut rows: Vec<El> = Vec::new();
    for (n, file) in tracks.iter().enumerate() {
        let is_first = n == 0 || disc(tracks[n - 1]) != disc(file);
        if discs.len() > 1 && is_first {
            rows.push(text(format!("Disc {}", disc(file))).font(GROUP).color(p.tx3).pt(10.0).pb(4.0).px(10.0));
        }
        rows.push(line(s, item, n, file, &whole, p));
    }
    let folder = tracks.first().and_then(|f| f.path.parent()).map(|f| f.display().to_string()).unwrap_or_default();
    // Copies that aren't listed twice.
    let extra = item.files.len() - tracks.len();
    let extra = (extra > 0).then(|| format!("{extra} more files are second copies of these."));
    col()
        .key("item-tracks")
        .w_full()
        .pt(8.0)
        .gap(6.0)
        .child(text(count(item)).font(GROUP).color(p.tx))
        .child(col().w_full().children(rows))
        .child(text(folder).key("tracks-folder").font(SMALL).color(p.tx3).pt(4.0).wrap().selectable(true))
        .children(extra.map(|e| hint(&e, p).px(0.0)))
}

fn line(s: &App, item: &Item, n: usize, file: &File, whole: &[String], p: &Palette) -> El {
    let (item_id, file_id, path) = (item.id, file.id, file.path.clone());
    let is_current = s.player.current() == Some(file_id);
    let plays = can_play(&file.path);
    let track = file.track.clone().unwrap_or_default();
    let gone = file.missing_since.is_some();
    let number = track.number.map(|n| n.to_string()).unwrap_or_default();
    let by = track.artist.filter(|a| {
        let is_same = whole.iter().any(|w| text_key(w) == text_key(a));
        !is_same && text_key(a) != text_key(&whole.join(" & ")) && text_key(a) != text_key(&whole.join(", "))
    });
    let length = file.seconds.map(|s| Kind::Duration.display(&Value::Number(s))).unwrap_or_default();
    let open = s.library.is_available(item) && !gone;
    let ink = match () {
        _ if gone => p.tx3,
        _ if is_current => p.accent,
        _ => p.tx,
    };
    let row = row()
        .key(format!("track{n}"))
        .w_full()
        .h(34.0)
        .px(10.0)
        .gap(12.0)
        .center_y()
        .radius(4.0)
        .fill(p.ui.alpha(if n.is_multiple_of(2) { 0.14 } else { 0.0 }))
        .child(el().w(24.0).child(match is_current {
            true => icon(if s.player.playing { &icons::BARS } else { &icons::PAUSE }, 13.0).color(p.accent),
            false => text(number).font(NUM).color(p.tx3),
        }))
        .child(text(track.title.clone()).font(BODY).color(ink).truncate().shrink())
        .children(by.map(|by| text(by).font(SMALL).color(p.tx3).truncate().shrink()))
        .child(el().grow(1.0))
        .children(gone.then(|| text("Not found").font(SMALL).color(p.red)))
        .child(text(length).font(NUM).color(p.tx3));
    match open {
        true => row
            .hover(p.ui.alpha(0.3))
            .cursor(Cursor::Pointer)
            .role("button")
            .focusable(true)
            .label(format!("{} {}", if plays { "Play" } else { "Open" }, track.title))
            .on_press(move |s: &mut App| match () {
                _ if is_current => s.toggle_playing(),
                _ if plays => s.play(item_id, Some(file_id)),
                _ => s.open_file(item_id, &path),
            })
            .on_secondary_press(move |s: &mut App, at, _| s.menu = Some((Menu::Song(item_id, file_id), at))),
        false => row,
    }
}
