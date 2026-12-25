//! Choosing the other copy of something the library has twice.

use super::*;

/// Beside the other things an item's page can do. It says so when there seem to be two.
pub fn action(s: &App, item: &Item, p: &Palette) -> Option<El> {
    let id = item.id;
    if s.merger.as_ref().is_some_and(|m| m.item == id)
        || !s.library.all().iter().any(|i| s.library.could_merge(item, i))
    {
        return None;
    }
    let label = match (s.has_copies, item.person.is_some()) {
        (true, true) => "Same person as…",
        (false, true) => "Merge…",
        (true, false) => "Merge copies…",
        (false, false) => "Merge…",
    };
    Some(
        button("item-merge", &icons::MERGE, label, false, p)
            .help(if item.person.is_some() {
                "Make this and another name for them one person"
            } else {
                "Make this and another copy of it one"
            })
            .on_press(move |s: &mut App, tx: &mut Tx| s.start_merging(id, tx)),
    )
}

pub fn chooser(s: &App, item: &Item, p: &Palette, kit: &Kit) -> Option<El> {
    let merger = s.merger.as_ref().filter(|m| m.item == item.id)?;
    let into = item.id;
    let field = TextInput::new(&merger.input)
        .label("The other copy")
        .placeholder(if item.person.is_some() {
            "Find their other name"
        } else {
            "Find the other copy by title, author or file name"
        })
        .leading_icon(&rune_kit::glyphs::SEARCH)
        .width(None)
        .on_edit(|s: &mut App| s.merger_input())
        .on_key(|s: &mut App, ev, _| {
            let is_escape = ev.key == rune::Key::Escape;
            if is_escape {
                s.merger = None;
            }
            is_escape
        })
        .build(kit)
        .key("merge-search")
        .grow(1.0)
        .shrink()
        .min_w(0.0);
    let others = s.mergeable(item);
    let has_typed = !merger.input.text.trim().is_empty();
    let said = match (others.is_empty(), has_typed) {
        (true, false) if item.person.is_some() => "Nobody here has the same name. Type to find who they also are.",
        (false, _) if item.person.is_some() => "Press the name that's also theirs:",
        (true, true) if item.person.is_some() => "Nobody by that name.",
        (true, false) => "Nothing else here looks like another copy. Type to find it yourself.",
        (true, true) => "Nothing by that name.",
        (false, false) => "These look like the same thing. Press one to put its files here:",
        (false, true) => "Press one to put its files here:",
    };
    let rows = others.into_iter().map(|other| {
        let from = other.id;
        let files = other.files.iter().filter_map(|f| f.path.file_name()).map(|n| n.to_string_lossy().into_owned());
        let files = files.collect::<Vec<_>>().join(", ");
        let picture = el().size(28.0, 40.0).child(artwork(s, picture(s, other), other, 0.7, p).w_full());
        let words = col()
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .gap(1.0)
            .child(text(other.title().to_owned()).font(TITLE).color(p.tx).truncate())
            .child(text(files).font(SMALL).color(p.tx3).truncate());
        row()
            .key(format!("merge-{from}"))
            .w_full()
            .px(8.0)
            .py(6.0)
            .gap(12.0)
            .center_y()
            .radius(5.0)
            .hover(p.ui.alpha(0.5))
            .cursor(Cursor::Pointer)
            .role("button")
            .focusable(true)
            .label(format!("Merge {}", other.title()))
            .on_press(move |s: &mut App| s.merge(into, from))
            .child(picture)
            .child(words)
            .child(text(byline(s, other)).font(SMALL).color(p.tx3).truncate().shrink())
    });
    let cancel = films::quiet("merge-close", "Cancel", p).on_press(|s: &mut App| s.merger = None);
    Some(
        col()
            .key("merger")
            .w_full()
            .padding(12.0)
            .gap(8.0)
            .radius(6.0)
            .fill(p.ui.alpha(0.2))
            .child(row().w_full().gap(6.0).center_y().child(field).child(cancel))
            .child(text(said).key("merge-said").font(BODY).color(p.tx2).wrap())
            .child(col().w_full().children(rows)),
    )
}
