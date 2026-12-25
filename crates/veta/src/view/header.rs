//! The bar along the top: the tabs, what's going on, and settings. The tabs are Peri's.

use rune::{LineCap, Path, Shape};
use veta_core::scan::Stage;

use super::*;
use crate::app::Tab;

const HEIGHT: f32 = 48.0;
const TAB_H: f32 = 37.0;
/// Between tabs, bridged by the active one's flares.
const TAB_GAP: f32 = 2.0;
const TAB_RADIUS: f32 = 6.0;
/// How far the active tab's foot curves out on each side.
const TAB_FLARE: f32 = 10.0;

pub fn header(s: &App, p: &Palette) -> El {
    let on_settings = s.page == Page::Settings;
    let settings = el()
        .key("settings")
        .size(32.0, 32.0)
        .radius(16.0)
        .center()
        .fill(p.ui.alpha(if on_settings { 0.6 } else { 0.0 }))
        .hover(p.ui.alpha(0.6))
        .cursor(Cursor::Pointer)
        .role("button")
        .label("Settings")
        .help("Settings")
        .on_press(|s: &mut App| s.show_settings())
        .child(icon(&icons::SETTINGS, 18.0).color(if on_settings { p.tx } else { p.tx2 }));
    let right = row()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(6.0)
        .center_y()
        .justify_end()
        .children(scan_status(s, p))
        .children(films::status(s, p))
        .child(settings);
    row()
        .key("header")
        .w_full()
        .h(HEIGHT)
        .px(14.0)
        .gap(12.0)
        .center_y()
        .fill(p.bg2)
        .child(el().pin(Some(0.0), None, Some(0.0), Some(0.0)).h(1.0).fill(p.ui.alpha(0.7)))
        .child(tabs(s, p))
        .child(right)
}

/// The active tab is a folder joined to the page, the others bare labels.
fn tabs(s: &App, p: &Palette) -> El {
    let active = s.tab();
    let mut bar = row().key("tabs").gap(TAB_GAP).self_end().role("tablist").label("Sections");
    for tab in Tab::ALL {
        let (key, glyph, label, help) = match tab {
            Tab::Home => ("home-tab", &icons::HOUSE, "Home", "What's new, and what to pick (Ctrl+1)"),
            Tab::Library => ("library-tab", &icons::LIBRARY, "Library", "Your views (Ctrl+2)"),
            Tab::Graph => ("graph-tab", &icons::GRAPH, "Graph", "Who had a part in what (Ctrl+3)"),
        };
        let (on, hue) = (active == Some(tab), p.tabs[tab as usize]);
        let mut folder = row()
            .key(key)
            .h(TAB_H)
            .px(12.0)
            .gap(8.0)
            .center_y()
            .cursor(Cursor::Pointer)
            .role("tab")
            .checked(on)
            .label(label)
            .help(help)
            .on_press(move |s: &mut App, tx: &mut Tx| s.show_tab(tab, tx));
        if on {
            let edge = p.ui.alpha(0.7);
            folder = folder
                .corners([TAB_RADIUS, TAB_RADIUS, 0.0, 0.0])
                // No bottom side, so its fill runs down over the header's line.
                .border_sides([1.0, 1.0, 0.0, 1.0], edge)
                .fill(p.bg)
                .child(flare(format!("{key}-flare-left"), true, edge, p.bg))
                .child(flare(format!("{key}-flare-right"), false, edge, p.bg));
        } else {
            // Inside as far as a neighbour's flare reaches, so it never covers one.
            let (side, ends) = (Some(TAB_FLARE - TAB_GAP), Some(5.0));
            let hover = el().key(format!("{key}-hover")).pin(side, ends, side, ends).radius(TAB_RADIUS);
            folder = folder.hover_group().child(hover.fill(p.ui.alpha(0.3)).group_opacity(0.0, 1.0));
        }
        // Keyed, so they stay put when what's before them comes and goes.
        bar = bar.child(
            folder
                .child(icon(glyph, 17.0).key(format!("{key}-icon")).color(if on { hue } else { hue.alpha(0.7) }))
                .child(text(label).key(format!("{key}-label")).font(HEADING).color(if on { p.tx } else { p.tx2 })),
        );
    }
    bar
}

/// The active tab's foot: a concave quarter circle from its side border out onto the header's
/// line, with the tab's colour in the corner above it.
fn flare(key: String, left: bool, edge: Color, fill: Color) -> El {
    const KAPPA: f32 = 0.552_284_8;
    let r = TAB_FLARE;
    let x = |v: f32| if left { v } else { r + 1.0 - v };
    let (start, end) = ([x(r + 0.5), 0.5], [x(0.5), r + 0.5]);
    let (c1, c2) = ([x(r + 0.5), 0.5 + KAPPA * r], [x(0.5 + KAPPA * r), r + 0.5]);
    let corner = Path::new()
        .move_to(start)
        .cubic_to(c1, c2, end)
        .line_to([x(0.5), r + 1.0])
        .line_to([x(r + 1.0), r + 1.0])
        .line_to([x(r + 1.0), 0.5])
        .close();
    let curve = Path::new().move_to(start).cubic_to(c1, c2, end);
    let shape = Shape::new().fill_path(&corner, fill).stroke_path(&curve, 1.0, LineCap::Butt, edge);
    // Over the tab's side border, so the curve starts on its centre.
    let (at_left, at_right) = if left { (Some(-r), None) } else { (None, Some(-r)) };
    el().key(key).size(r + 1.0, r + 1.0).pin(at_left, None, at_right, Some(0.0)).shape(shape)
}

/// How far something has come: what it is, a bar, and the count.
pub fn progress(key: &'static str, doing: &'static str, done: usize, total: usize, p: &Palette) -> El {
    let part = if total == 0 { 0.0 } else { done as f32 / total as f32 };
    let bar = el()
        .w(90.0)
        .h(3.0)
        .radius(1.5)
        .fill(p.ui.alpha(0.7))
        .child(el().h_full().w_frac(part).radius(1.5).fill(p.accent));
    let count = (total > 0).then(|| text(format!("{done} of {total}")).font(NUM).color(p.tx3));
    row()
        .key(key)
        .shrink()
        .min_w(0.0)
        .px(8.0)
        .gap(8.0)
        .center_y()
        .child(text(doing).font(SMALL).color(p.tx2).shrink().truncate())
        .child(bar)
        .children(count)
}

/// What the scan is doing, or that the last one couldn't read something.
fn scan_status(s: &App, p: &Palette) -> Option<El> {
    if let Some(scan) = &s.scan {
        let (stage, done, total) = scan.progress;
        let doing = match stage {
            Stage::Comparing => "Looking through folders",
            Stage::Reading => "Reading new files",
        };
        return Some(progress("scan-status", doing, done, total, p));
    }
    let count = s.problems.len();
    (count > 0).then(|| {
        let said =
            if count == 1 { "1 file couldn't be read".to_owned() } else { format!("{count} files couldn't be read") };
        menu_row("problems", &icons::ALERT, &said, p).on_press(|s: &mut App| s.show_settings())
    })
}
