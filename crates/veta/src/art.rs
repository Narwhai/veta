//! Covers and stills on screen: made or read on worker threads, and kept decoded by count, so a
//! library of thousands holds only the ones in view. Adapted from Peri's album covers.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use rune::{Image, ImageCache, ImageId, Waker};
use veta_core::item::File;
use veta_core::scan::Fingerprint;
use veta_core::{Artwork, Library};

/// Pictures kept decoded. The largest is 1.8 MB, so this caps them around 200 MB.
const CAPACITY: usize = 120;
const WORKERS: usize = 3;

#[derive(Clone)]
enum Slot {
    /// Being read or made.
    Pending,
    /// The file has none.
    Missing,
    Ready(Image),
}

/// The files whose pictures are wanted, in batches: what one screen asks for comes together.
/// Workers take the latest batch first, from its start. When someone scrolls past a hundred
/// videos, the ones they stop at matter most, and those fill in from the top.
#[derive(Default)]
struct Queue {
    wanted: Mutex<Wanted>,
    more: Condvar,
}

#[derive(Default)]
struct Wanted {
    files: Vec<(u64, File)>,
    batch: u64,
    last: Option<Instant>,
}

/// Requests closer together than this are one batch.
const BATCH: Duration = Duration::from_millis(80);

impl Wanted {
    fn add(&mut self, file: File, now: Instant) {
        if self.last.is_none_or(|last| now.duration_since(last) > BATCH) {
            self.batch += 1;
        }
        self.last = Some(now);
        self.files.push((self.batch, file));
    }

    fn next(&mut self) -> Option<File> {
        let latest = self.files.last()?.0;
        let first = self.files.iter().position(|(batch, _)| *batch == latest)?;
        Some(self.files.remove(first).1)
    }
}

/// Pictures by the content they're of. Views ask while they build, so it's behind a `RefCell`.
pub struct Art {
    slots: RefCell<Slots>,
    source: Source,
    /// Shared with the workers: it hashes every pixel it's given, which would drop frames here.
    images: Arc<ImageCache>,
}

enum Source {
    Workers {
        queue: Arc<Queue>,
        done: Receiver<(Fingerprint, Option<Image>)>,
    },
    /// On the calling thread, for headless runs, whose frames must show what a settled window
    /// shows.
    Here(Artwork),
}

struct Slots {
    /// Each with the generation it was last used in.
    by_content: HashMap<Fingerprint, (Slot, u64)>,
    /// Goes up when pictures arrive.
    generation: u64,
}

impl Art {
    pub fn new(library: &Library, waker: Waker) -> veta_core::Result<Art> {
        let images = Arc::new(ImageCache::new(waker.clone()));
        let queue = Arc::new(Queue::default());
        let (tx, done) = channel();
        for n in 0..WORKERS {
            let store = library.artwork()?;
            let (queue, tx, waker, images) = (queue.clone(), tx.clone(), waker.clone(), images.clone());
            std::thread::Builder::new().name(format!("artwork-{n}")).spawn(move || {
                loop {
                    let mut wanted = queue.wanted.lock().unwrap_or_else(|e| e.into_inner());
                    let file = loop {
                        match wanted.next() {
                            Some(file) => break file,
                            None => wanted = queue.more.wait(wanted).unwrap_or_else(|e| e.into_inner()),
                        }
                    };
                    drop(wanted);
                    if tx.send((file.content, picture(&store, &images, &file))).is_err() {
                        return;
                    }
                    waker();
                }
            })?;
        }
        Ok(Art { slots: RefCell::new(Slots::new()), source: Source::Workers { queue, done }, images })
    }

    pub fn synchronous(library: &Library, waker: Waker) -> veta_core::Result<Art> {
        let source = Source::Here(library.artwork()?);
        Ok(Art { slots: RefCell::new(Slots::new()), source, images: Arc::new(ImageCache::new(waker)) })
    }

    /// The picture of a file, asking for it if it isn't known yet. `None` while it loads or when
    /// there is none; the view draws a placeholder either way.
    pub fn get(&self, file: &File) -> Option<Image> {
        let mut slots = self.slots.borrow_mut();
        match slots.used(file.content) {
            Some(Slot::Ready(image)) => return Some(image),
            Some(Slot::Pending | Slot::Missing) => return None,
            None => {}
        }
        match &self.source {
            Source::Workers { queue, .. } => {
                slots.by_content.insert(file.content, (Slot::Pending, 0));
                queue.wanted.lock().unwrap_or_else(|e| e.into_inner()).add(file.clone(), Instant::now());
                queue.more.notify_one();
                None
            }
            Source::Here(store) => {
                let image = picture(store, &self.images, file);
                if let Some(image) = &image {
                    let _ = image.wait();
                }
                slots.arrive([(file.content, image.clone())]);
                image
            }
        }
    }

    /// The picture `get` gives, without asking for it. Cards that are kept while it stays the same
    /// check it whenever the view is built, which counts as a use.
    pub fn shown(&self, file: &File) -> Option<ImageId> {
        match self.slots.borrow_mut().used(file.content)? {
            Slot::Ready(image) => Some(image.id()),
            Slot::Pending | Slot::Missing => None,
        }
    }

    /// Whether a file's picture has been looked for, found or not.
    #[cfg(test)]
    pub fn is_known(&self, file: &File) -> bool {
        matches!(self.slots.borrow_mut().used(file.content), Some(Slot::Ready(_) | Slot::Missing))
    }

    /// Takes the pictures that are done. Says whether any were.
    pub fn drain(&self) -> bool {
        let Source::Workers { done, .. } = &self.source else { return false };
        let arrived: Vec<_> = done.try_iter().collect();
        let any = !arrived.is_empty();
        if any {
            self.slots.borrow_mut().arrive(arrived);
        }
        any
    }
}

/// Reads or makes a file's picture and decodes it.
fn picture(store: &Artwork, images: &ImageCache, file: &File) -> Option<Image> {
    let jpeg = store.get(file).ok()??;
    let rgba = image::load_from_memory(&jpeg).ok()?.into_rgba8();
    Some(images.rgba(rgba.width(), rgba.height(), rgba.into_raw()))
}

impl Slots {
    fn new() -> Slots {
        Slots { by_content: HashMap::new(), generation: 0 }
    }

    fn used(&mut self, content: Fingerprint) -> Option<Slot> {
        let (slot, used) = self.by_content.get_mut(&content)?;
        *used = self.generation;
        Some(slot.clone())
    }

    /// Stores pictures and drops the least recently used past the capacity, but none used since
    /// the last time (they're in view) and none still being made.
    fn arrive(&mut self, arrived: impl IntoIterator<Item = (Fingerprint, Option<Image>)>) {
        let now = self.generation;
        self.generation += 1;
        for (content, image) in arrived {
            self.by_content.insert(content, (image.map_or(Slot::Missing, Slot::Ready), now));
        }
        let spare = |(slot, used): &(Slot, u64)| *used < now && !matches!(slot, Slot::Pending);
        let excess = self.by_content.len().saturating_sub(CAPACITY);
        let mut old: Vec<(u64, Fingerprint)> =
            self.by_content.iter().filter(|(_, s)| spare(s)).map(|(c, (_, used))| (*used, *c)).collect();
        old.sort_unstable_by_key(|(used, _)| *used);
        for (_, content) in old.into_iter().take(excess) {
            self.by_content.remove(&content);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_latest_screen_fills_in_first_and_from_its_top() {
        let dir = std::env::temp_dir().join(format!("veta-queue-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["a", "b", "c", "d"] {
            std::fs::write(dir.join(format!("{name}.epub")), name).unwrap();
        }
        let mut library = Library::in_memory().unwrap();
        library.add_root(&dir).unwrap();
        let found = veta_core::scan::scan(&library.known().unwrap(), |_, _, _| true).unwrap();
        library.apply(found).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();

        let start = Instant::now();
        let mut wanted = Wanted::default();
        for (item, ms) in library.items().iter().zip([0, 10, 500, 505]) {
            wanted.add(item.main_file().unwrap().clone(), start + Duration::from_millis(ms));
        }
        let order: Vec<_> =
            std::iter::from_fn(|| wanted.next()).map(|f| f.path.file_stem().unwrap().to_owned()).collect();
        assert_eq!(order, ["c", "d", "a", "b"]);
    }
}
