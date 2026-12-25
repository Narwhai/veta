//! Covers, posters and stills on screen: made or read on worker threads, and kept decoded by count, so a
//! library of thousands holds only the ones in view. Adapted from Peri's album covers.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use rune::{Image, ImageCache, ImageId, Waker};
use veta_core::item::File;
use veta_core::online::{Online, Size};
use veta_core::scan::Fingerprint;
use veta_core::{Artwork, Library};

/// Pictures kept decoded. The largest is 1.8 MB, so this caps them around 200 MB.
const CAPACITY: usize = 120;
const WORKERS: usize = 3;

/// What a picture is of.
#[derive(Clone, Copy)]
pub enum Subject<'a> {
    /// A file: its cover, or a still from it.
    File(&'a File),
    /// A film's poster, by its path on TMDB, or a comic's cover by its address.
    Film(&'a str, Size),
}

/// Files with the same content share a picture.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Key {
    Content(Fingerprint),
    Film(String, Size),
}

impl Subject<'_> {
    fn key(&self) -> Key {
        match self {
            Subject::File(file) => Key::Content(file.content),
            Subject::Film(path, size) => Key::Film((*path).to_owned(), *size),
        }
    }

    fn job(&self) -> Job {
        match *self {
            Subject::File(file) => Job::File(file.clone()),
            Subject::Film(path, size) => Job::Film(path.to_owned(), size),
        }
    }
}

/// A picture for a worker to get.
enum Job {
    File(File),
    Film(String, Size),
}

impl Job {
    fn key(&self) -> Key {
        match self {
            Job::File(file) => Key::Content(file.content),
            Job::Film(path, size) => Key::Film(path.clone(), *size),
        }
    }
}

/// The sources posters are fetched from. Workers read it before each.
type Connection = Arc<Mutex<Option<Arc<Online>>>>;

#[derive(Clone)]
enum Slot {
    /// Being read or made.
    Pending,
    /// There is none, or it can't be had now.
    Missing,
    Ready(Image),
}

/// The pictures that are wanted, in batches: what one screen asks for comes together.
/// Workers take the latest batch first, from its start. When someone scrolls past a hundred
/// videos, the ones they stop at matter most, and those fill in from the top.
#[derive(Default)]
struct Queue {
    wanted: Mutex<Wanted>,
    more: Condvar,
}

#[derive(Default)]
struct Wanted {
    jobs: Vec<(u64, Job)>,
    batch: u64,
    last: Option<Instant>,
}

/// Requests closer together than this are one batch.
const BATCH: Duration = Duration::from_millis(80);

impl Wanted {
    fn add(&mut self, job: Job, now: Instant) {
        if self.last.is_none_or(|last| now.duration_since(last) > BATCH) {
            self.batch += 1;
        }
        self.last = Some(now);
        self.jobs.push((self.batch, job));
    }

    fn next(&mut self) -> Option<Job> {
        let latest = self.jobs.last()?.0;
        let first = self.jobs.iter().position(|(batch, _)| *batch == latest)?;
        Some(self.jobs.remove(first).1)
    }
}

/// Pictures by what they're of. Views ask while they build, so it's behind a `RefCell`.
pub struct Art {
    slots: RefCell<Slots>,
    source: Source,
    /// Shared with the workers: it hashes every pixel it's given, which would drop frames here.
    images: Arc<ImageCache>,
    online: Connection,
}

enum Source {
    Workers {
        queue: Arc<Queue>,
        done: Receiver<(Key, Option<Image>)>,
    },
    /// On the calling thread, for headless runs, whose frames must show what a settled window
    /// shows.
    Here(Artwork),
}

struct Slots {
    /// Each with the generation it was last used in.
    by_key: HashMap<Key, (Slot, u64)>,
    /// Goes up when pictures arrive.
    generation: u64,
}

impl Art {
    pub fn new(library: &Library, waker: Waker) -> veta_core::Result<Art> {
        let images = Arc::new(ImageCache::new(waker.clone()));
        let queue = Arc::new(Queue::default());
        let online = Connection::default();
        let (tx, done) = channel();
        for n in 0..WORKERS {
            let store = library.artwork()?;
            let (queue, tx, waker, images) = (queue.clone(), tx.clone(), waker.clone(), images.clone());
            let online = online.clone();
            std::thread::Builder::new().name(format!("artwork-{n}")).spawn(move || {
                loop {
                    let mut wanted = queue.wanted.lock().unwrap_or_else(|e| e.into_inner());
                    let job = loop {
                        match wanted.next() {
                            Some(job) => break job,
                            None => wanted = queue.more.wait(wanted).unwrap_or_else(|e| e.into_inner()),
                        }
                    };
                    drop(wanted);
                    let connection = online.lock().unwrap_or_else(|e| e.into_inner()).clone();
                    if tx.send((job.key(), picture(&store, &images, &job, connection.as_deref()))).is_err() {
                        return;
                    }
                    waker();
                }
            })?;
        }
        Ok(Art { slots: RefCell::new(Slots::new()), source: Source::Workers { queue, done }, images, online })
    }

    pub fn synchronous(library: &Library, waker: Waker) -> veta_core::Result<Art> {
        let source = Source::Here(library.artwork()?);
        let images = Arc::new(ImageCache::new(waker));
        Ok(Art { slots: RefCell::new(Slots::new()), source, images, online: Connection::default() })
    }

    /// Fetches posters from these from now on.
    pub fn set_online(&self, online: Arc<Online>) {
        *self.online.lock().unwrap_or_else(|e| e.into_inner()) = Some(online);
        // Ones that couldn't be had without it are worth asking for again.
        let is_missing_film = |key: &Key, slot: &Slot| matches!((key, slot), (Key::Film(..), Slot::Missing));
        self.slots.borrow_mut().by_key.retain(|key, (slot, _)| !is_missing_film(key, slot));
    }

    /// The picture of the first of `subjects` that has one. Later ones are only asked for once
    /// the ones before are known to have none.
    pub fn first(&self, subjects: &[Subject]) -> Option<Image> {
        for subject in subjects {
            let image = self.get(subject);
            if image.is_some() || !self.is_missing(subject) {
                return image;
            }
        }
        None
    }

    fn is_missing(&self, subject: &Subject) -> bool {
        matches!(self.slots.borrow_mut().used(&subject.key()), Some(Slot::Missing))
    }

    /// The picture of something, asking for it if it isn't known yet. `None` while it loads or
    /// when there is none; the view draws a placeholder either way.
    fn get(&self, subject: &Subject) -> Option<Image> {
        let mut slots = self.slots.borrow_mut();
        let key = subject.key();
        match slots.used(&key) {
            Some(Slot::Ready(image)) => return Some(image),
            Some(Slot::Pending | Slot::Missing) => return None,
            None => {}
        }
        match &self.source {
            Source::Workers { queue, .. } => {
                slots.by_key.insert(key, (Slot::Pending, 0));
                queue.wanted.lock().unwrap_or_else(|e| e.into_inner()).add(subject.job(), Instant::now());
                queue.more.notify_one();
                None
            }
            Source::Here(store) => {
                // Headless runs stay offline, showing what was fetched before.
                let image = picture(store, &self.images, &subject.job(), None);
                slots.arrive([(key, image.clone())]);
                image
            }
        }
    }

    /// The picture `first` gives, without asking for it. Cards that are kept while it stays the
    /// same check it whenever the view is built, which counts as a use.
    pub fn shown(&self, subjects: &[Subject]) -> Option<ImageId> {
        let mut slots = self.slots.borrow_mut();
        let known = subjects.iter().map(|s| slots.used(&s.key())).find(|slot| !matches!(slot, Some(Slot::Missing)));
        match known?? {
            Slot::Ready(image) => Some(image.id()),
            Slot::Pending | Slot::Missing => None,
        }
    }

    /// Whether a file's picture has been looked for, found or not.
    #[cfg(test)]
    pub fn is_known(&self, file: &File) -> bool {
        let key = Subject::File(file).key();
        matches!(self.slots.borrow_mut().used(&key), Some(Slot::Ready(_) | Slot::Missing))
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

/// Reads, makes or fetches a picture and decodes it.
fn picture(store: &Artwork, images: &ImageCache, job: &Job, online: Option<&Online>) -> Option<Image> {
    let jpeg = match job {
        Job::File(file) => store.get(file).ok()??,
        Job::Film(path, size) => match store.fetched(path, *size).ok()? {
            Some(known) => known?,
            None => store.fetch(online?, path, *size).ok()??,
        },
    };
    let rgba = image::load_from_memory(&jpeg).ok()?.into_rgba8();
    let image = images.rgba(rgba.width(), rgba.height(), rgba.into_raw());
    // Its size isn't known before, and the view takes its shape from that.
    let _ = image.wait();
    Some(image)
}

impl Slots {
    fn new() -> Slots {
        Slots { by_key: HashMap::new(), generation: 0 }
    }

    fn used(&mut self, key: &Key) -> Option<Slot> {
        let (slot, used) = self.by_key.get_mut(key)?;
        *used = self.generation;
        Some(slot.clone())
    }

    /// Stores pictures and drops the least recently used past the capacity, but none used since
    /// the last time (they're in view) and none still being made.
    fn arrive(&mut self, arrived: impl IntoIterator<Item = (Key, Option<Image>)>) {
        let now = self.generation;
        self.generation += 1;
        for (key, image) in arrived {
            self.by_key.insert(key, (image.map_or(Slot::Missing, Slot::Ready), now));
        }
        let spare = |(slot, used): &(Slot, u64)| *used < now && !matches!(slot, Slot::Pending);
        let excess = self.by_key.len().saturating_sub(CAPACITY);
        let mut old: Vec<(u64, Key)> =
            self.by_key.iter().filter(|(_, s)| spare(s)).map(|(k, (_, used))| (*used, k.clone())).collect();
        old.sort_unstable_by_key(|(used, _)| *used);
        for (_, key) in old.into_iter().take(excess) {
            self.by_key.remove(&key);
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
            wanted.add(Job::File(item.main_file().unwrap().clone()), start + Duration::from_millis(ms));
        }
        let name = |job: Job| match job {
            Job::File(file) => file.path.file_stem().unwrap().to_owned(),
            Job::Film(path, _) => path.into(),
        };
        let order: Vec<_> = std::iter::from_fn(|| wanted.next()).map(name).collect();
        assert_eq!(order, ["c", "d", "a", "b"]);
    }
}
