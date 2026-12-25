//! The Graph tab: building the graph when the library changed, and what its toolbar does.

use veta_core::PARTS;
use veta_core::property::ItemType;

use super::{App, Page};
use crate::graph::state::{Camera, SAVE_AFTER, SIM_FRAME};
use crate::graph::{Model, Scope};

/// The layout's cache, beside the library.
const CACHE: &str = "graph-layout.json";

impl App {
    /// Builds the graph again if what it shows has changed since. Only its page needs it.
    pub(super) fn refresh_graph(&mut self) {
        if self.page != Page::Graph || !self.graph.is_stale() {
            return;
        }
        let model = Model::build(&self.library, &self.graph.scope);
        let cache = self.library.dir().map(|d| d.join(CACHE));
        // Headless runs lay it out on this thread, so a snapshot shows it settled.
        let waker = self.waker.clone().filter(|_| !self.headless);
        if let Err(e) = self.graph.refresh(model, cache, waker) {
            self.say(e);
        }
    }

    /// Changes what the graph shows.
    pub fn graph_scope(&mut self, change: impl FnOnce(&mut Scope)) {
        change(&mut self.graph.scope);
        self.graph.invalidate();
        self.refresh_graph();
        self.graph_found();
        self.save_graph();
    }

    pub fn reset_graph(&mut self) {
        let cache = self.library.dir().map(|d| d.join(CACHE));
        let waker = self.waker.clone().filter(|_| !self.headless);
        if let Err(e) = self.graph.reset_layout(cache, waker) {
            self.say(e);
        }
        self.save_graph();
    }

    pub fn unpin_graph(&mut self, node: usize) {
        if let Err(e) = self.graph.unpin(node) {
            self.say(e);
        }
    }

    /// Picks the best match for what's typed, and brings it to the middle.
    pub fn graph_found(&mut self) {
        self.graph.selected = self.graph.model.search(&self.graph.find.text);
        if let Some(i) = self.graph.selected {
            self.graph.centre_on(i, 0.8);
        }
    }

    pub fn graph_unpick(&mut self) {
        self.graph.find.clear();
        self.graph.selected = None;
    }

    fn save_graph(&mut self) {
        self.graph.moved_at = None;
        self.prefs.graph = Saved { camera: self.graph.camera, scope: self.graph.scope.clone() };
        self.prefs.save();
    }

    /// Steps what's moving, takes what the layout's thread has done, and saves the camera once it's
    /// been still for a while.
    pub(super) fn poll_graph(&mut self, now: f64, tx: &mut rune::Tx) -> bool {
        let mut changed = match self.graph.tick(now) {
            Ok(moved) => moved,
            Err(e) => {
                self.say(e);
                true
            }
        };
        if self.graph.animating() {
            tx.wake_after(SIM_FRAME);
        }
        let (arrived, error) = self.graph.drain();
        changed |= arrived;
        if let Some(e) = error {
            self.say(e);
            changed = true;
        }
        match self.graph.moved_at {
            Some(at) if at.elapsed() >= SAVE_AFTER => self.save_graph(),
            Some(at) => tx.wake_after(SAVE_AFTER.saturating_sub(at.elapsed())),
            None => {}
        }
        changed
    }
}

/// What the preferences keep of the graph, as one line: where it looks, then what's left out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Saved {
    /// `None` until it's panned or zoomed: it fits the window.
    pub camera: Option<Camera>,
    pub scope: Scope,
}

impl Saved {
    pub fn line(&self) -> String {
        let camera = self.camera.map(|c| format!("at={},{},{}", c.pan[0], c.pan[1], c.zoom));
        let types = self.scope.types.iter().map(|t| format!("no={}", t.code()));
        let parts = self.scope.parts.iter().map(|part| format!("no={part}"));
        let everyone = self.scope.everyone.then(|| "everyone".to_owned());
        camera.into_iter().chain(everyone).chain(types).chain(parts).collect::<Vec<_>>().join(" ")
    }

    /// Reads it, leaving out what isn't understood.
    pub fn read(line: &str) -> Saved {
        let mut saved = Saved::default();
        for word in line.split_whitespace() {
            if let Some(numbers) = word.strip_prefix("at=") {
                let numbers: Vec<f32> = numbers.split(',').filter_map(|n| n.parse().ok()).collect();
                if let [x, y, zoom] = numbers[..]
                    && [x, y, zoom].iter().all(|n| n.is_finite())
                    && zoom > 0.0
                {
                    saved.camera = Some(Camera { pan: [x, y], zoom });
                }
            } else if let Some(what) = word.strip_prefix("no=") {
                saved.scope.types.extend(ItemType::from_code(what));
                saved.scope.parts.extend(PARTS.iter().map(|(part, _, _)| *part).filter(|part| *part == what));
            }
            saved.scope.everyone |= word == "everyone";
        }
        saved
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn what_the_graph_shows_is_kept() {
        let scope = Scope { types: BTreeSet::from([ItemType::Album]), parts: ["cast"].into(), everyone: true };
        let saved = Saved { camera: Some(Camera { pan: [1.5, -20.0], zoom: 0.5 }), scope };
        assert_eq!(Saved::read(&saved.line()), saved);
        assert_eq!(Saved::read("at=1,NaN,2 no=nonsense what"), Saved::default());
    }
}
