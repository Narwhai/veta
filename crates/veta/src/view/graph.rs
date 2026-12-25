//! The Graph tab: people as dots and things as squares, joined where someone had a part in
//! something. From Peri's artist graph.
//!
//! **Fast at any size:** the world (links and nodes) is a few canvases under a camera (`live_offset`
//! and `live_scale`), so panning and zooming draw without running the view. Names and pictures show
//! only for the nodes in view that are big enough at the zoom, from a coarse [`Region`] that changes
//! in steps as the camera moves: only then does the view run again.

use rune::{
    Drag, LineCap, MagnifyEvent, Phase, PointerButton, Shape as Drawing, SurfaceFit, Transition, WheelEvent, canvas,
    memo,
};
use rune_kit::{MenuItem, context_menu};
use veta_core::PARTS;

use super::*;
use crate::graph::Edge;
use crate::graph::state::{Camera, Graph, Hover, SAVE_AFTER, SIM_FRAME, drawn, radius};

/// Names show for at most this many at once.
const MAX_LABELS: usize = 200;
/// A name shows once its node is drawn this many points wide.
const LABEL_FROM: f32 = 13.0;
/// The most joined people in view are named however small they're drawn.
const ALWAYS_LABEL: usize = 24;
/// A picture shows once its node is drawn this many points wide; smaller, a dot does.
const PICTURE_FROM: f32 = 16.0;
/// Pictures show for at most this many at once, the most joined first: fewer than are kept decoded.
const MAX_PICTURES: usize = 110;
/// Wheel steps zoom by this per point: a mouse wheel's 40-point notch is about 10%.
const WHEEL_ZOOM: f32 = 0.0025;

pub fn page(s: &App, p: &Palette, kit: &Kit, layer: &mut Vec<El>) -> El {
    let body = if s.graph.model.types.is_empty() {
        empty("Nobody yet", "Once something in the library names who made it, they show up here.", p)
    } else if s.graph.model.nodes.is_empty() {
        empty("Nothing is joined", "Nobody has a part in two of the things shown. Show everyone, or more types.", p)
    } else {
        canvas_area(s, p, kit, layer)
    };
    col().key("graph-page").w_full().h_full().min_h(0.0).child(toolbar(s, p, kit)).child(body)
}

fn empty(title: &str, detail: &str, p: &Palette) -> El {
    col()
        .key("graph-empty")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .center()
        .gap(6.0)
        .child(text(title.to_owned()).font(HEADING).color(p.tx))
        .child(text(detail.to_owned()).font(BODY).color(p.tx3))
}

/// Finding someone, how much there is, and what's shown.
fn toolbar(s: &App, p: &Palette, kit: &Kit) -> El {
    let g = &s.graph;
    let find = TextInput::new(&g.find);
    let find = if g.find.text.is_empty() { find } else { find.clear_button() };
    let find = find
        .placeholder("Find someone or something")
        .label("Find someone or something")
        .leading_icon(&rune_kit::glyphs::SEARCH)
        .width(Some(230.0))
        .on_edit(|s: &mut App| &mut s.graph.find)
        .on_change(|s: &mut App, _tx| s.graph_found())
        .on_action(|s: &mut App, _tx| s.graph_unpick())
        .on_key(|s: &mut App, ev, tx| match ev.key {
            rune::Key::Enter => {
                if let Some(id) = s.graph.selected.and_then(|i| s.graph.model.nodes.get(i)).map(|n| n.id) {
                    s.show_item(id);
                }
                true
            }
            rune::Key::Escape => {
                s.graph_unpick();
                tx.blur();
                true
            }
            _ => false,
        })
        .build(kit)
        .key("graph-find");
    let people = g.model.nodes.iter().filter(|n| n.is_person()).count();
    let status = match g.progress {
        Some((step, steps)) => format!("Arranging… {}%", step * 100 / steps.max(1)),
        None if g.running() => "Arranging…".to_owned(),
        None => format!("{people} people  ·  {} things", g.model.nodes.len() - people),
    };
    let who = if g.scope.everyone { "everyone" } else { "shared" };
    let scope = segments(
        "graph-scope",
        &[("shared", "In two or more", None), ("everyone", "Everyone", None)],
        who,
        p,
        |s: &mut App, v| s.graph_scope(|scope| scope.everyone = v == "everyone"),
    );
    let types = g.model.types.iter().map(|&t| {
        let on = !g.scope.types.contains(&t);
        chip(format!("graph-type-{}", t.code()), t.plural(), p.of_type(t), on, p).on_press(move |s: &mut App| {
            s.graph_scope(|scope| {
                if !scope.types.remove(&t) {
                    scope.types.insert(t);
                }
            });
        })
    });
    let parts = g.model.parts.iter().map(|&at| {
        let (part, role, _) = PARTS[at];
        let on = !g.scope.parts.contains(part);
        chip(format!("graph-part-{part}"), role, p.tx2, on, p).on_press(move |s: &mut App| {
            s.graph_scope(|scope| {
                if !scope.parts.remove(part) {
                    scope.parts.insert(part);
                }
            });
        })
    });
    let legend = row()
        .key("graph-legend")
        .w_full()
        .gap(4.0)
        .flex_wrap()
        .center_y()
        .children(types)
        .child(el().w(1.0).h(16.0).fill(p.ui).mx(6.0))
        .children(parts);
    let reset = films::quiet("graph-reset", "Reset layout", p)
        .help("Unpin everything and arrange it from scratch")
        .on_press(|s: &mut App| s.reset_graph());
    let top = row()
        .w_full()
        .gap(12.0)
        .center_y()
        .child(find)
        .child(scope)
        .child(text(status).key("graph-status").font(NUM).color(p.tx3).grow(1.0).shrink().truncate())
        .child(
            films::quiet("graph-fit", "Fit", p).help("Show all of it").on_press(|s: &mut App| s.graph.reset_camera()),
        )
        .child(reset);
    let line = el().pin(Some(0.0), None, Some(0.0), Some(0.0)).h(1.0).fill(p.ui.alpha(0.6));
    col().key("graph-toolbar").w_full().px(20.0).py(10.0).gap(8.0).child(top).child(legend).child(line)
}

/// A checkbox in the colour of what it shows.
fn chip(key: String, label: &str, color: Color, on: bool, p: &Palette) -> El {
    let mark = el().size(13.0, 13.0).radius(3.0).center();
    let mark = match on {
        true => mark.fill(color).child(icon(&rune_kit::glyphs::CHECK_SMALL, 11.0).color(p.bg)),
        false => mark.border(1.5, color.alpha(0.6)),
    };
    row()
        .key(key)
        .h(24.0)
        .px(7.0)
        .gap(6.0)
        .radius(4.0)
        .center_y()
        .hover(p.ui.alpha(0.45))
        .cursor(Cursor::Pointer)
        .role("checkbox")
        .checked(on)
        .focusable(true)
        .label(label.to_owned())
        .child(mark)
        .child(text(label.to_owned()).font(SMALL).color(if on { p.tx } else { p.tx3 }))
}

/// The canvas: the world under the camera, and what's hovered over it.
fn canvas_area(s: &App, p: &Palette, kit: &Kit, layer: &mut Vec<El>) -> El {
    let g = &s.graph;
    let (region, rect) = g.region();
    let p = *p;
    let look = (s.prefs.theme.id(), p.dark);
    // While a node is dragged, what moves draws on its own layer, every frame; the rest
    // draws once for the drag, without what moves.
    let drag = g.drag.as_ref().map(|d| d.id);
    let shapes =
        memo("graph-shapes", (g.version, g.selected, region.level, drag, look), || shapes(g, region.zoom(), &p));
    let moving = g
        .drag
        .as_ref()
        .map(|d| memo("graph-moving", (d.tick, g.selected, region.level, look), || moving(g, region.zoom(), &p)));
    let names = memo(
        "graph-names",
        (g.version, g.selected, region, drag.map(|_| g.drag.as_ref().map_or(0, |d| d.tick)), look),
        || names(g, region.zoom(), rect, &p),
    );
    let [w, h] = g.size;
    let lit = memo("graph-hover", (g.version, g.hover.clone(), region.level, look), || highlight(g, region.zoom(), &p));
    // Built again as pictures arrive, until all in view have.
    let shown = pictured(g, region.zoom(), rect);
    let arrived: Vec<_> = shown.iter().map(|&i| face(s, i).map(|image| image.id())).collect();
    let pictures = memo("graph-pictures", (g.version, g.selected, region, drag, arrived, look), || {
        pictures(s, &shown, region.zoom(), &p)
    });
    let world = el()
        .key("graph-world")
        .pin(Some(0.0), Some(0.0), None, None)
        .size(w.max(1.0), h.max(1.0))
        .live_offset(&g.live_pan)
        .live_scale(&g.live_zoom)
        .inert()
        .child(shapes)
        .children(moving)
        .children(pacer(g))
        .child(lit)
        // Over the lit link, whose rings show round them, and under the names.
        .child(pictures)
        .child(names);
    let tip = match &g.hover {
        Some(Hover::Node(i)) => hover_tip(s, *i, &p),
        Some(Hover::Link(e)) => link_tip(g, *e, &p),
        None => None,
    };
    let canvas = el()
        .key("graph-canvas")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .fill(p.bg)
        .clip_soft(0.0)
        .cursor(match (&g.drag, g.hovered_node()) {
            (Some(_), _) => Cursor::Grabbing,
            (None, Some(_)) => Cursor::Pointer,
            (None, None) => Cursor::Grab,
        })
        .role("application")
        .label("Graph")
        .on_layout(|s: &mut App, r| s.graph.set_viewport([r[2], r[3]]))
        .child(world)
        .children(tip)
        .on_wheel(|s: &mut App, e: WheelEvent, tx| {
            let cam = s.graph.cam();
            if e.mods.cmd || e.mods.ctrl || !e.precise {
                // A notched mouse wheel zooms, as on maps; a trackpad pans.
                s.graph.zoom_about([e.x, e.y], (e.dy * WHEEL_ZOOM).exp());
            } else {
                s.graph.set_camera(Camera { pan: [cam.pan[0] + e.dx, cam.pan[1] + e.dy], zoom: cam.zoom });
            }
            moved(s, tx);
            true
        })
        .on_magnify(|s: &mut App, e: MagnifyEvent, tx| {
            s.graph.zoom_about([e.x, e.y], 1.0 + e.delta);
            moved(s, tx);
            true
        })
        .on_pointer_move_local(|s: &mut App, e, tx| {
            if s.graph.holding() {
                tx.live_only();
                return;
            }
            let hit = s.graph.hit([e.x, e.y]);
            if hit == s.graph.hover {
                tx.live_only();
                return;
            }
            s.graph.hover = hit;
            s.graph.hover_at = [e.x, e.y];
        })
        .on_hover_change(|s: &mut App, over, _tx| {
            if !over {
                s.graph.hover = None;
            }
        })
        .pointer_buttons([PointerButton::Middle])
        .on_secondary_press_local(|s: &mut App, e, _tx| {
            s.graph.hover = None;
            s.graph.menu = s.graph.node_at([e.x, e.y]).map(|i| (i, e.window()));
        })
        .on_drag(|s: &mut App, d: &mut Drag, tx: &mut Tx| {
            // The primary button on a node moves it; on empty space, or with the middle button, it
            // pans.
            let is_primary = tx.button() == PointerButton::Primary;
            match d.phase {
                Phase::Down => {
                    if let Err(e) = s.graph.finish_drag() {
                        s.say(e);
                    }
                    s.graph.drag_from = s.graph.cam();
                    s.graph.press = if is_primary { s.graph.node_at([d.start_x, d.start_y]) } else { None };
                    return;
                }
                Phase::Move => {
                    let far = d.dx.abs() >= 4.0 || d.dy.abs() >= 4.0;
                    if let Some(i) = s.graph.press.filter(|_| far && !s.graph.holding()) {
                        let at = s.graph.world_at(s.graph.drag_from, [d.start_x, d.start_y]);
                        s.graph.start_drag(i, at);
                        tx.wake_after(SIM_FRAME);
                        return;
                    }
                    if s.graph.holding() {
                        let at = s.graph.world_at(s.graph.cam(), [d.x, d.y]);
                        s.graph.drag_to(at);
                        tx.wake_after(SIM_FRAME);
                        tx.live_only();
                        return;
                    }
                    if s.graph.press.is_some() {
                        return;
                    }
                    let from = s.graph.drag_from;
                    s.graph.set_camera(Camera { pan: [from.pan[0] + d.dx, from.pan[1] + d.dy], zoom: from.zoom });
                }
                Phase::Up => {
                    let press = s.graph.press.take();
                    if s.graph.holding() {
                        if d.cancelled() {
                            s.graph.cancel_drag();
                        } else {
                            let at = s.graph.world_at(s.graph.cam(), [d.x, d.y]);
                            s.graph.drop_drag(at);
                            tx.wake_after(SIM_FRAME);
                        }
                        return;
                    }
                    if d.cancelled() {
                        s.graph.set_camera(s.graph.drag_from);
                    } else if let Some(id) = press
                        .filter(|_| d.dx.abs() < 4.0 && d.dy.abs() < 4.0)
                        .and_then(|i| s.graph.model.nodes.get(i))
                        .map(|n| n.id)
                    {
                        // A click, not a drag: open its page.
                        s.show_item(id);
                        return;
                    }
                }
            }
            moved(s, tx);
        });
    let Some((i, at)) = g.menu else { return canvas };
    let Some(node) = g.model.nodes.get(i) else { return canvas };
    let id = node.id;
    let is_pinned = g.pinned.get(i).copied().unwrap_or(false);
    // The menu's trigger is an empty point: wrapping the canvas in it would take the canvas out of
    // the column's layout.
    let menu = context_menu("graph-menu", el().size(0.0, 0.0), Some(at))
        .group_label(node.name.clone())
        .item(MenuItem::new("Open").on_select(move |s: &mut App| {
            s.graph.menu = None;
            s.show_item(id);
        }))
        .item(
            MenuItem::new("Unpin")
                .description(if is_pinned { "Layouts may move it" } else { "Drag to pin" })
                .disabled(!is_pinned)
                .on_select(move |s: &mut App| s.unpin_graph(i)),
        )
        .on_close(|s: &mut App| s.graph.menu = None)
        .build(kit, layer);
    canvas.child(menu.pin(Some(0.0), Some(0.0), None, None))
}

/// The camera moved: the view only needs to run when the drawn region changes, or to drop a
/// tooltip the move left behind.
fn moved(s: &mut App, tx: &mut Tx) {
    let region = s.graph.region().0;
    let hovering = s.graph.hover.take().is_some();
    if region == s.graph.drawn_region && !hovering {
        tx.live_only();
    } else {
        s.graph.drawn_region = region;
    }
    tx.wake_after(SAVE_AFTER);
}

/// Who or what is hovered, beside it.
fn hover_tip(s: &App, i: usize, p: &Palette) -> Option<El> {
    let g = &s.graph;
    let node = g.model.nodes.get(i)?;
    let item = s.library.item(node.id)?;
    let cam = g.cam();
    let [x, y] = g.screen(cam, *g.world.get(i)?);
    let r = radius(node.degree) * cam.zoom;
    let under = byline(s, item);
    let tip = tip("graph-tip", x + r + 6.0, y - 12.0, p).child(text(node.name.clone()).font(TITLE).color(p.tx));
    Some(tip.children((!under.is_empty()).then(|| text(under).font(SMALL).color(p.tx3))))
}

fn tip(key: &'static str, x: f32, y: f32, p: &Palette) -> El {
    col()
        .key(key)
        .pin(Some(x), Some(y), None, None)
        .px(9.0)
        .py(5.0)
        .gap(1.0)
        .radius(5.0)
        .fill(p.bg2)
        .border(1.0, p.ui)
        .shadow(4.0, 12.0, Color::BLACK.alpha(0.2))
        .inert()
}

/// What a hovered link says, by the pointer.
fn link_tip(g: &Graph, e: usize, p: &Palette) -> Option<El> {
    let said = g.model.sentence(g.model.edges.get(e)?);
    let [x, y] = g.hover_at;
    // Below and right of the pointer, else left of it, else against the canvas's right edge.
    let width = said.chars().count() as f32 * 7.0 + 18.0;
    let room = g.viewport.map_or(f32::MAX, |[w, _]| w);
    let left = match () {
        _ if x + 14.0 + width <= room - 8.0 => x + 14.0,
        _ if x - 14.0 - width >= 8.0 => x - 14.0 - width,
        _ => (room - 8.0 - width).max(8.0),
    };
    Some(tip("graph-link-tip", left, y + 14.0, p).child(text(said).font(BODY).color(p.tx)))
}

/// The hovered link over the rest, wider and in full colour, with both its ends ringed.
fn highlight(g: &Graph, zoom: f32, p: &Palette) -> El {
    let world = layer_of(g, "graph-hover");
    let Some(edge) = g.hover.as_ref().and_then(|h| match h {
        Hover::Link(e) => g.model.edges.get(*e),
        Hover::Node(_) => None,
    }) else {
        return world;
    };
    if g.world.len() != g.model.nodes.len() {
        return world;
    }
    let mut tiles = Tiles::new(g.size[0], g.size[1]);
    let (from, to) = (edge.from as usize, edge.to as usize);
    tiles.line(g.world[from], g.world[to], 3.0 / zoom, p.of_type(g.model.nodes[to].item_type));
    for i in [from, to] {
        let r = drawn(g.model.nodes[i].degree, zoom);
        tiles.dot(g.world[i], r, p.tx);
        tiles.ring(g.world[i], r + 4.0 / zoom, 2.0 / zoom, p.tx);
    }
    tiles.flush(world, "lit")
}

/// A layer of the world. What's in one lands where it is at once, not animated there.
fn layer_of(g: &Graph, key: &'static str) -> El {
    let [w, h] = g.size;
    el().key(key).pin(Some(0.0), Some(0.0), None, None).size(w.max(1.0), h.max(1.0)).instant_changes()
}

/// The picked node and those joined to it; empty with nothing picked.
fn near(g: &Graph) -> Vec<bool> {
    let Some(picked) = g.selected else { return Vec::new() };
    let mut near = vec![false; g.model.nodes.len()];
    near[picked] = true;
    for e in &g.model.edges {
        let (from, to) = (e.from as usize, e.to as usize);
        near[from] |= to == picked;
        near[to] |= from == picked;
    }
    near
}

/// The links and nodes, in world points, drawn at `zoom`: nothing gets thinner than a hairline.
fn shapes(g: &Graph, zoom: f32, p: &Palette) -> El {
    let world = layer_of(g, "graph-shapes");
    if g.world.len() != g.model.nodes.len() {
        return world;
    }
    let near = near(g);
    // What a drag moves draws on its own layer.
    let mut moves = vec![false; g.model.nodes.len()];
    g.drag.iter().flat_map(|d| &d.moving).for_each(|&i| moves[i as usize] = true);
    let mut tiles = Tiles::new(g.size[0], g.size[1]);
    for e in g.model.edges.iter().filter(|e| !moves[e.from as usize] && !moves[e.to as usize]) {
        link(&mut tiles, g, e, zoom, p);
    }
    let world = tiles.flush(world, "links");
    for i in (0..g.model.nodes.len()).filter(|&i| !moves[i]) {
        dot(&mut tiles, g, i, zoom, !near.is_empty() && !near[i], p);
    }
    tiles.flush(world, "dots")
}

fn link(tiles: &mut Tiles, g: &Graph, e: &Edge, zoom: f32, p: &Palette) {
    let touches = g.selected.is_none_or(|f| e.from as usize == f || e.to as usize == f);
    let alpha = match (g.selected.is_some(), touches) {
        (true, true) => 0.9,
        (true, false) => 0.06,
        // Many lines fade so they don't swamp.
        (false, _) if g.model.edges.len() > 3000 => 0.3,
        (false, _) => 0.45,
    };
    let color = p.of_type(g.model.nodes[e.to as usize].item_type).alpha(alpha);
    tiles.line(g.world[e.from as usize], g.world[e.to as usize], 1.0_f32.max(0.9 / zoom), color);
}

/// Node `i`: round for a person and square for a thing, ringed when picked, with a pin when pinned.
fn dot(tiles: &mut Tiles, g: &Graph, i: usize, zoom: f32, dim: bool, p: &Palette) {
    let node = &g.model.nodes[i];
    let r = drawn(node.degree, zoom);
    let c = g.world[i];
    let is_picked = g.selected == Some(i);
    let color = match () {
        _ if dim => p.ui2.alpha(0.25),
        _ if is_picked => p.accent,
        _ if node.is_person() => p.tx2,
        _ => p.of_type(node.item_type),
    };
    // A square is small enough for any cover to hide it.
    if node.is_person() {
        tiles.dot(c, r, color)
    } else {
        tiles.square(c, r * 0.76, color)
    }
    if is_picked {
        // A 2-point ring 3 points clear of it, on screen at any zoom.
        tiles.ring(c, r + 4.0 / zoom, 2.0 / zoom, p.accent);
    }
    if g.pinned.get(i).copied().unwrap_or(false) {
        // A pin's head just off its top right, 2 points across on screen, outlined in the background
        // so it reads over lines and dots.
        let head = 2.0 / zoom;
        let k = std::f32::consts::FRAC_1_SQRT_2 * (r + head);
        let at = [c[0] + k, c[1] - k];
        tiles.dot(at, head + 1.0 / zoom, if dim { p.bg.alpha(0.4) } else { p.bg });
        tiles.dot(at, head, if dim { p.accent.alpha(0.3) } else { p.accent });
    }
}

/// While the drag simulation moves, an invisible element bound to its running pacer track, which
/// keeps the window drawing (and the simulation stepping) at the display's rate.
fn pacer(g: &Graph) -> Option<El> {
    let d = g.drag.as_ref().filter(|_| g.animating())?;
    let pacer = el().key("graph-pacer").pin(Some(0.0), Some(0.0), None, None).size(1.0, 1.0);
    Some(pacer.live_opacity(&d.pacer).transition(Transition::none()))
}

/// What a drag moves: the moving nodes and their links, as they are now.
fn moving(g: &Graph, zoom: f32, p: &Palette) -> El {
    // The layer goes the frame the drag ends, as the still one takes what it held.
    let world = layer_of(g, "graph-moving").transition(Transition::none());
    let Some(d) = &g.drag else { return world };
    let near = near(g);
    let mut tiles = Tiles::new(g.size[0], g.size[1]);
    d.edges.iter().filter_map(|&e| g.model.edges.get(e as usize)).for_each(|e| link(&mut tiles, g, e, zoom, p));
    let world = tiles.flush(world, "moving-links");
    for &i in &d.moving {
        dot(&mut tiles, g, i as usize, zoom, !near.is_empty() && !near[i as usize], p);
    }
    tiles.flush(world, "moving-dots")
}

/// The nodes in `rect` that show a picture at `zoom`: drawn big enough, not faded by a pick or moved
/// by a drag, the most joined first, at most [`MAX_PICTURES`].
fn pictured(g: &Graph, zoom: f32, rect: [f32; 4]) -> Vec<usize> {
    if g.world.len() != g.model.nodes.len() {
        return Vec::new();
    }
    let near = near(g);
    let mut moves = vec![false; g.model.nodes.len()];
    g.drag.iter().flat_map(|d| &d.moving).for_each(|&i| moves[i as usize] = true);
    let is_shown = |&i: &usize| {
        let is_big = radius(g.model.nodes[i].degree) * 2.0 * zoom >= PICTURE_FROM;
        is_big && is_in(rect, g.world[i]) && (near.is_empty() || near[i]) && !moves[i]
    };
    let mut shown: Vec<usize> = (0..g.model.nodes.len()).filter(is_shown).collect();
    let middle = middle(rect);
    shown.sort_by_key(|&i| (!is_in(middle, g.world[i]), std::cmp::Reverse(g.model.nodes[i].degree), i));
    shown.truncate(MAX_PICTURES);
    shown
}

/// The part of a region that's on screen, or nearly: it reaches about a window further each way, and
/// what's out there mustn't take the place of what's looked at.
fn middle([x0, y0, x1, y1]: [f32; 4]) -> [f32; 4] {
    let (w, h) = ((x1 - x0) * 0.27, (y1 - y0) * 0.27);
    [x0 + w, y0 + h, x1 - w, y1 - h]
}

fn is_in(rect: [f32; 4], [x, y]: [f32; 2]) -> bool {
    x >= rect[0] && x <= rect[2] && y >= rect[1] && y <= rect[3]
}

/// Someone's face, or something's cover.
fn face(s: &App, i: usize) -> Option<Image> {
    let item = s.library.item(s.graph.model.nodes.get(i)?.id)?;
    match &item.person {
        // A cover would make them look like the thing they're joined to.
        Some(person) => {
            let face = Subject::Film(person.portrait.as_deref()?, Size::Poster);
            s.art.as_ref()?.first(&[face]).filter(|i| i.error().is_none())
        }
        None => picture(s, item),
    }
}

/// Their pictures over their dots, with a hairline rim so one reads as a node over the lines.
fn pictures(s: &App, shown: &[usize], zoom: f32, p: &Palette) -> El {
    let g = &s.graph;
    let mut world = layer_of(g, "graph-pictures");
    for &i in shown {
        let Some(image) = face(s, i) else { continue };
        let node = &g.model.nodes[i];
        let r = radius(node.degree);
        let [x, y] = g.world[i];
        // A thing's keeps its shape, as tall as a dot would be.
        let (w, h) = image.pixels().size();
        let ratio = if node.is_person() || h == 0 { 1.0 } else { (w as f32 / h as f32).clamp(0.6, 1.7) };
        let half = [r * ratio.sqrt(), r / ratio.sqrt()];
        let is_picked = g.selected == Some(i);
        let rim = match () {
            _ if is_picked => p.accent,
            _ if node.is_person() => p.bg.alpha(0.8),
            _ => p.of_type(node.item_type),
        };
        world = world.child(
            el().key(format!("pic-{i}"))
                .pin(Some(x - half[0]), Some(y - half[1]), None, None)
                .size(2.0 * half[0], 2.0 * half[1])
                .radius(if node.is_person() { r } else { r * 0.16 })
                .fill(p.ui)
                .pixels_fit(image.pixels(), SurfaceFit::Fill)
                .border(if is_picked { 2.0 } else { 1.0 } / zoom, rim)
                // They come and go with the region at once, never fading.
                .transition(Transition::none()),
        );
        if g.pinned.get(i).copied().unwrap_or(false) {
            // The pin's head, as `dot` draws it, again over the picture.
            let head = 2.0 / zoom;
            let k = std::f32::consts::FRAC_1_SQRT_2 * (r + head);
            let d = head + 1.0 / zoom;
            world = world.child(
                el().key(format!("pin-{i}"))
                    .pin(Some(x + k - d), Some(y - k - d), None, None)
                    .size(2.0 * d, 2.0 * d)
                    .radius(d)
                    .fill(p.accent)
                    .border(1.0 / zoom, p.bg)
                    .transition(Transition::none()),
            );
        }
    }
    world
}

/// The names worth showing in `rect` at `zoom`: the most joined, the big enough, and those joined to
/// the picked one.
///
/// Rune rasterizes text only at scales from 1/16 to 4, and stretches it beyond, so names drawn small
/// in world points and scaled up by the camera would blur. Instead they're laid out at `zoom` in a
/// layer scaled by `1 / zoom`: `zoom` is the camera's rounded to a half power of two, so they draw at
/// between 0.84 and 1.19 times their size, and crisp.
fn names(g: &Graph, zoom: f32, rect: [f32; 4], p: &Palette) -> El {
    let [w, h] = g.size;
    let mut world = el()
        .key("graph-names")
        .pin(Some(0.0), Some(0.0), None, None)
        .size((w * zoom).max(1.0), (h * zoom).max(1.0))
        .scale(1.0 / zoom)
        .origin(0.0, 0.0)
        // A new zoom level lands at once: springing the scale would stretch the names.
        .instant_changes();
    if g.world.len() != g.model.nodes.len() {
        return world;
    }
    let near = near(g);
    let mut labelled: Vec<usize> =
        (0..g.model.nodes.len()).filter(|&i| is_in(rect, g.world[i]) && (near.is_empty() || near[i])).collect();
    // People before things: they're what joins them. Those with one thing say the least.
    let middle = middle(rect);
    labelled.sort_by_key(|&i| {
        let node = &g.model.nodes[i];
        let is_minor = !node.is_person() || node.degree < 2;
        (!is_in(middle, g.world[i]), is_minor, std::cmp::Reverse(node.degree))
    });
    let is_big = |i: usize| radius(g.model.nodes[i].degree) * 2.0 * zoom >= LABEL_FROM;
    let font = TextStyle::new(11.5, 500.0);
    // The most joined claim their room first; a name that would overlap one already placed waits for
    // a closer zoom. The picked one's always shows.
    let mut taken: Vec<[f32; 4]> = Vec::new();
    for (rank, &i) in labelled.iter().enumerate() {
        if taken.len() >= MAX_LABELS {
            break;
        }
        let is_named = rank < ALWAYS_LABEL && g.model.nodes[i].is_person();
        if near.is_empty() && !is_named && !is_big(i) {
            continue;
        }
        let node = &g.model.nodes[i];
        let [x, y] = g.world[i];
        // In the layer's points: world points times `zoom`.
        let r = drawn(node.degree, zoom) * zoom;
        let name =
            node.name.char_indices().nth(38).map_or(node.name.clone(), |(at, _)| format!("{}…", &node.name[..at]));
        // A name's box, estimated from its length (measuring every name costs more).
        let beside = if node.is_person() { r } else { r * 1.12 };
        let (left, top) = (x * zoom + beside + 3.0, y * zoom - 7.0);
        let b = [left, top, left + name.chars().count() as f32 * 6.6, top + 15.0];
        let is_picked = g.selected == Some(i);
        if !is_picked && taken.iter().any(|t| b[0] < t[2] && t[0] < b[2] && b[1] < t[3] && t[1] < b[3]) {
            continue;
        }
        taken.push(b);
        world = world.child(
            text(name)
                .key(format!("n{i}"))
                .font(font)
                .color(if is_picked || node.is_person() { p.tx } else { p.tx2 })
                .pin(Some(left), Some(top), None, None)
                // A backdrop keeps the name readable over the lines it sits on.
                .px(2.0)
                .radius(2.0)
                .fill(p.bg.alpha(0.7)),
        );
    }
    world
}

/// Tiles per side of the world.
const TILES: usize = 8;

/// Lines and dots gathered by the tile their first point falls in, drawn as one canvas per tile
/// sized to what it holds, so the renderer skips the tiles out of view.
struct Tiles {
    cell: [f32; 2],
    tiles: Vec<(Vec<Mark>, [f32; 4])>,
}

enum Mark {
    Line([f32; 2], [f32; 2], f32, Color),
    Dot([f32; 2], f32, Color),
    /// Centre, half its side.
    Square([f32; 2], f32, Color),
    /// Centre, radius, stroke width.
    Ring([f32; 2], f32, f32, Color),
}

impl Tiles {
    fn new(w: f32, h: f32) -> Tiles {
        Tiles {
            cell: [(w / TILES as f32).max(1.0), (h / TILES as f32).max(1.0)],
            tiles: (0..TILES * TILES).map(|_| (Vec::new(), EMPTY)).collect(),
        }
    }

    fn add(&mut self, [x, y]: [f32; 2], mark: Mark) {
        let tx = ((x / self.cell[0]).max(0.0) as usize).min(TILES - 1);
        let ty = ((y / self.cell[1]).max(0.0) as usize).min(TILES - 1);
        let (marks, bounds) = &mut self.tiles[ty * TILES + tx];
        match mark {
            Mark::Line(a, b, w, _) => {
                grow(bounds, a, w);
                grow(bounds, b, w);
            }
            Mark::Dot(c, r, _) | Mark::Square(c, r, _) => grow(bounds, c, r + 1.0),
            Mark::Ring(c, r, w, _) => grow(bounds, c, r + w),
        }
        marks.push(mark);
    }

    fn line(&mut self, a: [f32; 2], b: [f32; 2], width: f32, color: Color) {
        self.add(a, Mark::Line(a, b, width, color));
    }

    fn dot(&mut self, c: [f32; 2], r: f32, color: Color) {
        self.add(c, Mark::Dot(c, r, color));
    }

    fn square(&mut self, c: [f32; 2], r: f32, color: Color) {
        self.add(c, Mark::Square(c, r, color));
    }

    fn ring(&mut self, c: [f32; 2], r: f32, width: f32, color: Color) {
        self.add(c, Mark::Ring(c, r, width, color));
    }

    /// Adds the tiles holding anything to `world` as canvases, and empties them.
    fn flush(&mut self, mut world: El, id: &str) -> El {
        for (t, (marks, b)) in self.tiles.iter_mut().enumerate() {
            if marks.is_empty() {
                continue;
            }
            let [x0, y0, x1, y1] = std::mem::replace(b, EMPTY);
            let at = |[x, y]: [f32; 2]| [x - x0, y - y0];
            let shape = marks.drain(..).fold(Drawing::new(), |shape, mark| match mark {
                Mark::Line(a, b, w, color) => shape.line(at(a), at(b), w, LineCap::Butt, color),
                // A round-capped line of no length is a disc the shader draws exactly, round at
                // any zoom, as one instance where a polygon takes a triangle per side.
                Mark::Dot(c, r, color) => shape.line(at(c), at(c), 2.0 * r, LineCap::Round, color),
                Mark::Square([x, y], r, color) => {
                    shape.line(at([x - r, y]), at([x + r, y]), 2.0 * r, LineCap::Butt, color)
                }
                Mark::Ring(c, r, w, color) => shape.stroke_with(circle(at(c), r), true, w, LineCap::Round, color),
            });
            // A tile comes and goes as what it holds moves across tiles: it shows and leaves at
            // once, never fading.
            world = world.child(
                canvas(shape)
                    .key(format!("{id}-{t}"))
                    .pin(Some(x0), Some(y0), None, None)
                    .size((x1 - x0).max(1.0), (y1 - y0).max(1.0))
                    .transition(Transition::none()),
            );
        }
        world
    }
}

const EMPTY: [f32; 4] = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];

fn grow(b: &mut [f32; 4], [x, y]: [f32; 2], pad: f32) {
    b[0] = b[0].min(x - pad);
    b[1] = b[1].min(y - pad);
    b[2] = b[2].max(x + pad);
    b[3] = b[3].max(y + pad);
}

fn circle([cx, cy]: [f32; 2], r: f32) -> Vec<[f32; 2]> {
    // Only the picked node's ring is a polygon: enough sides that it reads as round up close.
    (0..64)
        .map(|k| {
            let a = k as f32 * std::f32::consts::TAU / 64.0;
            [cx + r * a.cos(), cy + r * a.sin()]
        })
        .collect()
}
