//! The bar along the bottom while something plays or is paused, and the queue beside or over the
//! page. Both look as Peri's do.

use rune::{Align, Drag, GrowthSpec, Phase, ScrollPos, ScrollSpec, Shadow};

use super::toolbar::{GRIP_W, dragged, handle, shifted};
use super::*;
use crate::app::Reorderable;
use crate::app::playing::{BACK, ON, QUEUE_LIST, QUEUE_ROW, STEP};
use crate::player::queue::Repeat;

pub const BAR_H: f32 = 76.0;
const COVER: f32 = 50.0;
const PANEL_W: f32 = 350.0;

/// The bar, when there's something to show in it.
pub fn bar(s: &App, p: &Palette) -> Option<El> {
    let (item, file) = s.now_playing()?;
    let id = item.id;
    let to_page = move |s: &mut App| s.show_item(id);
    let cover = artwork(s, picture(s, item), item, 1.0, p)
        .key("player-cover")
        .w(COVER)
        .h(COVER)
        .cursor(Cursor::Pointer)
        .role("link")
        .label(format!("Show {}", item.title()))
        .help(item.title().to_owned())
        .on_press(to_page);
    let (title, under) = names(item, file);
    let words = col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(2.0)
        .child(
            text(title)
                .key("player-title")
                .font(TITLE)
                .color(p.tx)
                .truncate()
                .cursor(Cursor::Pointer)
                .role("link")
                .on_press(to_page),
        )
        .child(text(under).key("player-under").font(SMALL).color(p.tx2).truncate());
    let left = row().w(290.0).shrink().gap(12.0).center_y().child(cover).child(words);

    let player = &s.player;
    let play = el()
        .key("player-play")
        .size(38.0, 38.0)
        .radius(19.0)
        .fill(if player.playing { p.accent.mix(Color::BLACK, 0.35) } else { p.accent })
        .box_shadow(match player.playing {
            true => Shadow { y: 2.0, blur: 5.0, color: Color::BLACK.alpha(0.45), inset: true, ..Shadow::default() },
            false => Shadow { y: 1.0, blur: 2.0, color: Color::BLACK.alpha(0.25), ..Shadow::default() },
        })
        .center()
        .hover(Color::WHITE.alpha(0.12))
        .press_scale(0.94)
        .cursor(Cursor::Pointer)
        .role("button")
        .label(if player.playing { "Pause" } else { "Play" })
        .help("Play or pause (Space)")
        .on_press(|s: &mut App| s.toggle_playing())
        .child(icon(if player.playing { &icons::PAUSE } else { &icons::PLAY }, 18.0).color(p.on_accent));
    let previous = icon_button("player-previous", &icons::PREVIOUS, "Previous (Ctrl+←)", p)
        .on_press(|s: &mut App| s.play_previous());
    let next = icon_button("player-next", &icons::NEXT, "Next (Ctrl+→)", p).on_press(|s: &mut App| s.play_next());
    let controls = row().gap(12.0).center_y();
    let controls = match s.is_reading_aloud() {
        true => {
            let is_long = player.queue.as_ref().is_some_and(|q| q.entries().len() > 1);
            controls
                .children(is_long.then_some(previous))
                .child(skip("player-back", &icons::ROUND_BACK, -BACK, p))
                .child(play)
                .child(skip("player-on", &icons::ROUND_ON, ON, p))
                .children(is_long.then_some(next))
        }
        false => {
            let (glyph, word) = match player.repeat {
                Repeat::Off => (&icons::REPEAT, "Repeat: off (R)"),
                Repeat::All => (&icons::REPEAT, "Repeat: all (R)"),
                Repeat::One => (&icons::REPEAT_ONE, "Repeat: one (R)"),
            };
            let shuffle = toggle("player-shuffle", &icons::SHUFFLE, "Shuffle (S)", player.shuffle, p)
                .on_press(|s: &mut App| s.toggle_shuffle());
            let repeat = toggle("player-repeat", glyph, word, player.repeat != Repeat::Off, p)
                .on_press(|s: &mut App| s.cycle_repeat());
            controls.child(shuffle).child(previous).child(play).child(next).child(repeat)
        }
    };
    let middle = col()
        .grow(1.0)
        .shrink()
        .min_w(240.0)
        .max_w(560.0)
        .gap(5.0)
        .items_center()
        .child(controls)
        .child(seek_bar(s, p));

    let is_quiet = player.is_muted || player.volume == 0.0;
    let right = row()
        .w(290.0)
        .shrink()
        .gap(6.0)
        .center_y()
        .justify_end()
        .child(
            toggle("player-queue", &icons::QUEUE, "Queue (Q)", player.is_queue_shown, p)
                .on_press(|s: &mut App| s.toggle_queue()),
        )
        .child(
            icon_button("player-mute", if is_quiet { &icons::MUTED } else { &icons::VOLUME }, "Mute (M)", p)
                .on_press(|s: &mut App| s.toggle_mute()),
        )
        .child(volume(s, p))
        .child(
            icon_button("player-close", &rune_kit::glyphs::CLOSE, "Stop, and put the player away", p)
                .on_press(|s: &mut App| s.stop_playing()),
        );
    let line = el().pin(Some(0.0), Some(0.0), Some(0.0), None).h(1.0).fill(p.ui.alpha(0.7));
    Some(
        row()
            .key("player")
            .w_full()
            .h(BAR_H)
            .px(16.0)
            .gap(16.0)
            .center_y()
            .justify_between()
            .fill(p.bg2)
            .child(left)
            .child(middle)
            .child(right)
            .child(line),
    )
}

/// What plays and whose it is: a song and its artist, or a book and the part of it.
fn names(item: &Item, file: &File) -> (String, String) {
    let by = [id::ARTIST, id::AUTHOR].iter().map(|part| item.value(part).texts().join(", ")).find(|n| !n.is_empty());
    let track = file.track.as_ref();
    let title = track.map_or(item.title(), |t| &t.title).to_owned();
    if !item.keeps_place() {
        let by = track.and_then(|t| t.artist.clone()).or(by).unwrap_or_default();
        return (title, by);
    }
    let part = Some(title).filter(|t| item.played().len() > 1 && t != item.title());
    (item.title().to_owned(), part.into_iter().chain(by).collect::<Vec<_>>().join("  ·  "))
}

fn clock(seconds: f64) -> String {
    Kind::Duration.display(&Value::Number(seconds.max(0.0).floor()))
}

fn toggle(key: &'static str, glyph: &'static Icon, help: &str, on: bool, p: &Palette) -> El {
    icon_button(key, glyph, help, p)
        .role("switch")
        .checked(on)
        .children(on.then(|| el().pin(None, None, None, Some(0.0)).size(4.0, 4.0).radius(2.0).fill(p.accent)))
        .children(on.then(|| icon(glyph, 14.0).color(p.accent).pin(Some(5.0), Some(5.0), None, None)))
}

/// Goes so many seconds back or on.
fn skip(key: &'static str, glyph: &'static Icon, seconds: f64, p: &Palette) -> El {
    let word = if seconds < 0.0 { "Back" } else { "On" };
    let label = format!("{word} {} seconds", seconds.abs());
    el().key(key)
        .size(32.0, 32.0)
        .radius(16.0)
        .center()
        .hover(p.ui.alpha(0.6))
        .press(p.ui)
        .cursor(Cursor::Pointer)
        .role("button")
        .label(label.clone())
        .help(label)
        .on_press(move |s: &mut App| s.seek_by(seconds))
        .child(icon(glyph, 26.0).color(p.tx2))
        .child(
            row()
                .pin(Some(0.0), Some(11.5), Some(0.0), None)
                .justify_center()
                .child(text(seconds.abs().to_string()).font(TextStyle::new(8.0, 650.0)).color(p.tx2)),
        )
}

fn seek_bar(s: &App, p: &Palette) -> El {
    let (position, length) = s.reach();
    let position = match (s.player.seeking, length) {
        (Some(at), Some(length)) => f64::from(at) * length,
        _ => position,
    };
    let part = length.map_or(0.0, |length| (position / length).clamp(0.0, 1.0) as f32);
    let slider = fader("player-seek", "Position", part, length.is_some(), s.player.seeking.is_some(), p)
        .a11y_value(clock(position))
        .on_step(|s: &mut App, steps, _| s.seek_by(steps as f64 * STEP))
        .on_drag(|s: &mut App, d: &mut Drag, _: &mut Tx| {
            let Some(length) = s.reach().1 else { return };
            match d.phase {
                Phase::Down | Phase::Move => s.player.seeking = Some((d.x / d.w).clamp(0.0, 1.0)),
                Phase::Up => {
                    let to = s.player.seeking.take().filter(|_| !d.cancelled());
                    to.into_iter().for_each(|to| s.seek(f64::from(to) * length));
                }
            }
        });
    let time = |key: &'static str, shown: String| text(shown).key(key).font(NUM).color(p.tx3).w(48.0);
    row()
        .w_full()
        .gap(10.0)
        .center_y()
        .child(time("player-elapsed", clock(position)).align(Align::End))
        .child(slider.grow(1.0))
        .child(time("player-length", length.map_or("–:––".into(), clock)))
}

/// A press or drag sets it, and Escape during a drag puts it back.
fn volume(s: &App, p: &Palette) -> El {
    let shown = if s.player.is_muted { 0.0 } else { s.player.volume };
    fader("player-volume", "Volume", shown, true, s.player.volume_before.is_some(), p)
        .w(92.0)
        .a11y_value(format!("{}%", (shown * 100.0).round()))
        .on_step(|s: &mut App, steps, _| {
            s.set_volume(s.player.volume + steps as f32 * 0.05, false);
            s.keep_volume();
        })
        .on_drag(|s: &mut App, d: &mut Drag, _: &mut Tx| {
            if d.phase == Phase::Down {
                s.player.volume_before = Some((s.player.volume, s.player.is_muted));
            }
            if d.phase != Phase::Up {
                return s.set_volume((d.x / d.w).clamp(0.0, 1.0), false);
            }
            let before = s.player.volume_before.take();
            if let Some((volume, is_muted)) = before.filter(|_| d.cancelled()) {
                s.set_volume(volume, is_muted);
            }
            s.keep_volume();
        })
}

const HANDLE: f32 = 16.0;
const DOT: f32 = 6.0;
const SLOT: f32 = 8.0;

/// A slider like a mixing desk's: a sunken slot, and a round handle where it's set. The whole
/// height takes a press.
fn fader(key: &'static str, label: &'static str, part: f32, enabled: bool, is_held: bool, p: &Palette) -> El {
    let inset = Some((HANDLE - DOT) / 2.0);
    let dot = |ink: Color| el().size(DOT, DOT).radius(DOT / 2.0).fill(ink).pin(inset, inset, None, None);
    let knob = el()
        .key("knob")
        .size(HANDLE, HANDLE)
        .radius(HANDLE / 2.0)
        // The lightest shade there is in either mode.
        .fill(if p.dark { p.tx } else { p.bg })
        .border(1.0, p.ui)
        .shadow(1.0, 3.0, Color::BLACK.alpha(0.45))
        .opacity(if enabled { 1.0 } else { 0.0 })
        .pin(None, Some((SLOT - HANDLE) / 2.0), Some(-HANDLE / 2.0), None)
        .motion(SNAPPY)
        // It glides between pixels as a song plays; rounding each circle by itself would make the
        // dot wobble inside it.
        .pixel_snap(false)
        .child(dot(p.ui2))
        .child(dot(p.accent).group_opacity(if is_held { 1.0 } else { 0.0 }, 1.0).motion(SNAPPY));
    let fill = el().key("fill").w_frac(part).h_full().radius(4.0).fill(if enabled { p.accent } else { p.ui });
    let slot = el()
        .key("slot")
        .pin(Some(0.0), Some((HANDLE - SLOT) / 2.0), Some(0.0), Some((HANDLE - SLOT) / 2.0))
        .radius(4.0)
        .fill(p.bg)
        .border(1.0, p.ui.alpha(0.5))
        .box_shadow(Shadow { y: 1.0, blur: 3.0, color: Color::BLACK.alpha(0.5), inset: true, ..Shadow::default() })
        .child(fill.motion(SNAPPY).child(knob));
    el().key(key)
        .role("slider")
        .label(label)
        .focusable(true)
        .hover_group()
        .h(HANDLE)
        .min_w(40.0)
        .cursor(if enabled { Cursor::Pointer } else { Cursor::Default })
        .child(slot)
}

/// The queue: over the page, or beside it once it's pinned.
pub fn queue(s: &App, p: &Palette) -> Option<El> {
    let queue = s.player.queue.as_ref().filter(|_| s.shows_queue())?;
    let is_pinned = s.prefs.is_queue_pinned;
    let count = match queue.upcoming().len() {
        0 => "Nothing up next".to_owned(),
        n => format!("{n} up next"),
    };
    let clear = (queue.entries().len() > 1).then(|| {
        icon_button("queue-clear", &icons::TRASH, "Clear the queue", p).on_press(|s: &mut App| s.clear_queue())
    });
    let help = if is_pinned { "Let it float over the page" } else { "Pin it beside the page" };
    let pin = toggle("queue-pin", &icons::PIN, help, is_pinned, p).on_press(move |s: &mut App| s.pin_queue(!is_pinned));
    let close = icon_button("queue-close", &rune_kit::glyphs::CLOSE, "Close the queue (Q)", p)
        .on_press(|s: &mut App| s.toggle_queue());
    let head = row()
        .key("queue-head")
        .w_full()
        .h(46.0)
        .px(14.0)
        .gap(8.0)
        .center_y()
        .child(text("Queue").font(HEADING).color(p.tx))
        .child(text(count).key("queue-count").font(SMALL).color(p.tx3).grow(1.0).truncate())
        .children(clear)
        .child(pin)
        .child(close)
        .child(el().pin(Some(0.0), None, Some(0.0), Some(0.0)).h(1.0).fill(p.ui.alpha(0.6)));
    // Repeating, one more row says that it starts over.
    let repeats = s.player.repeat == Repeat::All && !s.is_reading_aloud();
    let count = queue.entries().len();
    let own = *p;
    let rows = col()
        .key("queue-rows")
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows(
            count + usize::from(repeats),
            QUEUE_ROW,
            |_: &App, n| format!("queue{n}").into(),
            move |s: &App, n| entry(s, n, &own),
        )
        .virtual_rows_version(s.version);
    let at = s.player.queue_scroll.clone();
    let list = col()
        .key(QUEUE_LIST)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .on_scroll_offset(move |pos: ScrollPos| {
            at.set([pos.offset[1], pos.viewport[1]]);
        })
        .child(rows);
    let panel = col().key("queue").w(PANEL_W).fill(p.bg2).child(head).child(list);
    Some(match is_pinned {
        true => panel.h_full().child(el().pin(Some(0.0), Some(0.0), None, Some(0.0)).w(1.0).fill(p.ui.alpha(0.7))),
        false => panel.pin(None, Some(12.0), Some(12.0), Some(12.0)).radius(6.0).border(1.0, p.ui.alpha(0.7)).shadow(
            0.0,
            10.0,
            Color::BLACK.alpha(0.28),
        ),
    })
}

/// A song of the queue. What has played is faint, and what's to come can be dragged.
fn entry(s: &App, n: usize, p: &Palette) -> El {
    let key = format!("queue{n}");
    let blank = |said: &'static str| {
        row().key(key.clone()).w_full().h(QUEUE_ROW).center().child(text(said).font(SMALL).color(p.tx3))
    };
    let Some(queue) = &s.player.queue else { return blank("") };
    let Some(entry) = queue.entries().get(n) else { return blank("Then again from the start") };
    let Some((item, file)) = s.library.file(entry.track) else { return blank("Not in the library any more") };
    let (is_current, has_played, comes) = (n == queue.pos(), n < queue.pos(), n > queue.pos());
    let (title, under) = names(item, file);
    let ink = match () {
        _ if is_current => p.accent,
        _ if has_played => p.tx3,
        _ => p.tx,
    };
    let art = artwork(s, picture(s, item), item, 1.0, p).w(36.0).h(36.0);
    let art = art.children(is_current.then(|| {
        let glyph = if s.player.playing { &icons::BARS } else { &icons::PAUSE };
        el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .radius(4.0)
            .fill(Color::BLACK.alpha(0.55))
            .center()
            .child(icon(glyph, 14.0).color(Color::WHITE))
    }));
    let grip = match comes {
        true => handle(format!("queue{n}-grip"), Reorderable::Queue, n, p),
        false => el().w(GRIP_W),
    };
    let words = col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(2.0)
        .child(text(title.clone()).font(BODY).color(ink).truncate())
        .child(text(under).font(SMALL).color(if has_played { p.tx3 } else { p.tx2 }).truncate());
    let remove = (!is_current).then(|| {
        icon_button(format!("queue{n}-remove"), &rune_kit::glyphs::CLOSE, "Take it off the queue", p)
            .on_press(move |s: &mut App| s.unqueue(n))
    });
    let added = entry.added.then(|| text("Added").font(SMALL).color(p.accent));
    let line = row()
        .key(key)
        .w_full()
        .h(QUEUE_ROW)
        .pl(4.0)
        .pr(8.0)
        .gap(8.0)
        .center_y()
        .offset(0.0, shifted(s, Reorderable::Queue, n))
        .fill(if is_current { p.ui.alpha(0.35) } else { p.bg2.alpha(0.0) })
        .hover(p.ui.alpha(0.3))
        .cursor(Cursor::Pointer)
        .role("button")
        .label(format!("Play {title}"))
        .on_double_press(move |s: &mut App, _: &mut Tx| s.play_entry(n))
        .child(grip)
        .child(art)
        .child(words)
        .children(added)
        .child(text(file.seconds.map(clock).unwrap_or_default()).font(NUM).color(p.tx3))
        .child(el().w(24.0).children(remove));
    if dragged(s, Reorderable::Queue, n) { line.fill(p.ui).raise() } else { line }
}
