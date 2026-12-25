//! The keyboard: moving through the list, and shortcuts nothing focused has taken.

use rune::{Key, KeyEvent, Tx};
use veta_core::item::ItemId;

use super::playing::STEP;
use super::{App, Page, Row, Tab};

/// `AppSpec::on_key`: keys nothing focused took.
pub fn on_key(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let m = ev.mods;
    if s.panel.is_some() || s.menu.is_some() {
        // Escape closes an open popover; other keys stay with it.
        if ev.key == Key::Escape {
            s.close_panel();
            return true;
        }
        return false;
    }
    if matches!(s.page, Page::Reading(_)) && s.reader_key(ev, tx) {
        return true;
    }
    if ev.key == Key::Escape {
        match s.page {
            _ if s.shows_queue() && !s.prefs.is_queue_pinned => s.toggle_queue(),
            _ if s.editor.is_some() => s.editor = None,
            Page::Property(_) if s.manager.renaming.is_some() || s.manager.kind.is_some() => {
                (s.manager.renaming, s.manager.kind) = (None, None);
            }
            Page::View if s.is_picking() => s.stop_picking(),
            Page::View if !s.search.text.is_empty() => s.clear_search(),
            Page::Graph if s.graph.drag.is_some() => s.graph.cancel_drag(),
            Page::Graph if s.graph.selected.is_some() => s.graph_unpick(),
            _ if s.is_at_root() => return false,
            _ => s.go_back(tx),
        }
        return true;
    }
    if m.alt && ev.key == Key::Left && !s.is_at_root() {
        s.go_back(tx);
        return true;
    }
    if ev.is_command('f') || (ev.key == Key::Text("/".into()) && !m.cmd && !m.ctrl && !m.alt) {
        if s.page != Page::View {
            s.show_tab(Tab::Library, tx);
        }
        s.search.focused = true;
        return true;
    }
    for (key, tab) in ['1', '2', '3'].into_iter().zip(Tab::ALL) {
        if ev.is_command(key) {
            s.show_tab(tab, tx);
            return true;
        }
    }
    if ev.is_command('o') {
        if let Some(id) = s.open_item().map(|i| i.id).or(s.selected) {
            s.open(id);
        }
        return true;
    }
    if s.page == Page::View && ev.is_command('a') {
        s.pick_all();
        return true;
    }
    if s.page == Page::View && ev.is_command(' ') {
        s.selected.into_iter().for_each(|id| s.toggle_pick(id));
        return true;
    }
    if s.player.queue.is_some() && !m.alt && player_key(s, ev) {
        return true;
    }
    if s.page != Page::View || m.alt || m.cmd || m.ctrl {
        return false;
    }
    match ev.key {
        Key::Left => s.move_selection(-1, 0, tx),
        Key::Right => s.move_selection(1, 0, tx),
        Key::Up => s.move_selection(0, -1, tx),
        Key::Down => s.move_selection(0, 1, tx),
        Key::Enter => match s.selected {
            Some(id) => s.show_item(id),
            None => return false,
        },
        _ => return false,
    }
    true
}

/// The player's keys, while there's something in it.
fn player_key(s: &mut App, ev: &KeyEvent) -> bool {
    let is_command = ev.mods.cmd || ev.mods.ctrl;
    match &ev.key {
        Key::Right if is_command => s.play_next(),
        Key::Left if is_command => s.play_previous(),
        Key::Right if ev.mods.shift => s.seek_by(STEP),
        Key::Left if ev.mods.shift => s.seek_by(-STEP),
        Key::Text(key) if !is_command => match key.as_str() {
            " " => s.toggle_playing(),
            "m" => s.toggle_mute(),
            "q" => s.toggle_queue(),
            "s" if !s.is_reading_aloud() => s.toggle_shuffle(),
            "r" if !s.is_reading_aloud() => s.cycle_repeat(),
            _ => return false,
        },
        _ => return false,
    }
    true
}

impl App {
    pub fn clear_search(&mut self) {
        self.search = rune::TextEdit::new("");
        self.refresh();
    }

    /// The items of a row, empty for a group's header.
    pub(super) fn in_row(&self, row: Row) -> Vec<usize> {
        match row {
            Row::Header(_) => Vec::new(),
            Row::Grid { start, section } => self.cards(start, section).to_vec(),
            Row::Item { index, .. } => vec![index],
        }
    }

    /// Selects the item beside or above or below the selected one, and brings it into view.
    fn move_selection(&mut self, across: isize, down: isize, tx: &mut Tx) {
        let rows: Vec<(usize, Vec<usize>)> =
            self.rows.iter().enumerate().map(|(n, r)| (n, self.in_row(*r))).filter(|(_, r)| !r.is_empty()).collect();
        let id_of = |index: usize| -> ItemId { self.library.all()[index].id };
        let at = self.selected.and_then(|id| {
            rows.iter().enumerate().find_map(|(r, (_, items))| Some((r, items.iter().position(|&i| id_of(i) == id)?)))
        });
        let target = match at {
            None => rows.first().map(|(n, items)| (*n, items[0])),
            Some((r, c)) if across != 0 => {
                // Off one row's end is the next one's start.
                let next = c.checked_add_signed(across).and_then(|c| rows[r].1.get(c)).map(|&i| (rows[r].0, i));
                next.or_else(|| {
                    let (n, items) = rows.get(r.checked_add_signed(across)?)?;
                    Some((*n, if across > 0 { items[0] } else { *items.last()? }))
                })
            }
            Some((r, c)) => {
                r.checked_add_signed(down).and_then(|r| rows.get(r)).map(|(n, i)| (*n, i[c.min(i.len() - 1)]))
            }
        };
        if let Some((row, index)) = target {
            self.selected = Some(id_of(index));
            tx.scroll_into_view_in("items", crate::view::row_key(self, self.rows[row]));
        }
    }
}
