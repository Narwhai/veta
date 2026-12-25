//! Looking through folders. A scan takes a snapshot of what the library knows, reads the disk
//! without touching the database, and gives back what it found for [`crate::Library::apply`]. So
//! it can run on any thread, for as long as it needs.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::extract::{self, Failure, Format, game};
use crate::item::Metadata;
use crate::library::RootId;

/// Tells one file's content from another's, wherever the file is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Fingerprint(pub(crate) [u8; 32]);

const SAMPLE: u64 = 64 * 1024;

impl Fingerprint {
    /// Hashes the size with the start, middle and end, so a film takes no longer than a book.
    /// Files up to three samples long are hashed whole.
    pub fn of(path: &Path) -> io::Result<Fingerprint> {
        let mut file = fs::File::open(path)?;
        let size = file.metadata()?.len();
        let mut hash = blake3::Hasher::new();
        hash.update(&size.to_le_bytes());
        if size <= SAMPLE * 3 {
            io::copy(&mut file, &mut hash)?;
        } else {
            for start in [0, (size - SAMPLE) / 2, size - SAMPLE] {
                file.seek(SeekFrom::Start(start))?;
                io::copy(&mut (&mut file).take(SAMPLE), &mut hash)?;
            }
        }
        Ok(Fingerprint(*hash.finalize().as_bytes()))
    }
}

impl std::fmt::Display for Fingerprint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

/// How a file looked: its size, when it last changed (nanoseconds since the Unix epoch) and its
/// fingerprint.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Stamp {
    pub size: u64,
    pub modified: i64,
    pub fingerprint: Fingerprint,
}

/// What the library already knows, so a scan only reads what's new.
#[derive(Clone, Debug, Default)]
pub struct Known {
    pub(crate) roots: Vec<(RootId, PathBuf)>,
    pub(crate) files: HashMap<(RootId, String), Stamp>,
    /// Contents whose metadata is in the cache.
    pub(crate) read: HashSet<Fingerprint>,
}

#[derive(Debug)]
pub(crate) struct FoundFile {
    /// Relative to its folder, with `/` between the parts.
    pub path: String,
    pub stamp: Stamp,
    /// When it was put there, in seconds since the Unix epoch.
    pub created: i64,
}

#[derive(Debug)]
pub(crate) struct FoundRoot {
    pub id: RootId,
    pub files: Vec<FoundFile>,
    /// Folders and files that couldn't be read, relative to it. What the library has there isn't
    /// missing. An unreachable root is one of them, as "".
    pub unread: Vec<String>,
}

/// What a scan found.
#[derive(Debug, Default)]
pub struct Found {
    pub(crate) roots: Vec<FoundRoot>,
    /// What each new content says, or why it can't be read.
    pub(crate) readings: HashMap<Fingerprint, Result<Metadata, String>>,
    pub(crate) problems: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Telling new and changed files apart from moved ones.
    Comparing,
    /// Reading the metadata of the new ones.
    Reading,
}

/// Looks through the folders in `known`. `progress` hears how many files of how many each stage
/// has done, and stops the scan by returning false, which gives `None`.
pub fn scan(known: &Known, mut progress: impl FnMut(Stage, usize, usize) -> bool) -> Option<Found> {
    let mut found = Found::default();
    // Where to find each file, and the stamp of the ones that haven't changed.
    let mut listed: Vec<Listed> = Vec::new();
    for (at, (id, path)) in known.roots.iter().enumerate() {
        let mut root = FoundRoot { id: *id, files: Vec::new(), unread: Vec::new() };
        let mut walk =
            Walk { base: path, root: at, listed: &mut listed, unread: &mut root.unread, problems: &mut found.problems };
        walk.folder(path, "");
        found.roots.push(root);
    }
    let stamps = parallel(
        &listed,
        |f| {
            let old = known.files.get(&(known.roots[f.root].0, f.path.clone()));
            match old.filter(|s| s.size == f.size && s.modified == f.modified) {
                Some(stamp) => Ok(*stamp),
                None => Fingerprint::of(&f.full)
                    .map(|fingerprint| Stamp { size: f.size, modified: f.modified, fingerprint })
                    .map_err(|e| format!("{}: {e}", f.full.display())),
            }
        },
        |done, total| progress(Stage::Comparing, done, total),
    )?;
    let mut unread: HashMap<Fingerprint, (&Path, Format)> = HashMap::new();
    for (file, stamp) in listed.iter().zip(stamps) {
        let root = &mut found.roots[file.root];
        match stamp {
            Ok(stamp) => {
                if !known.read.contains(&stamp.fingerprint) {
                    unread.entry(stamp.fingerprint).or_insert((&file.full, file.format));
                }
                root.files.push(FoundFile { path: file.path.clone(), stamp, created: file.created });
            }
            Err(problem) => {
                root.unread.push(file.path.clone());
                found.problems.push(problem);
            }
        }
    }
    let unread: Vec<(Fingerprint, (&Path, Format))> = unread.into_iter().collect();
    let read = parallel(
        &unread,
        |(_, (path, format))| extract::read(path, *format),
        |done, total| progress(Stage::Reading, done, total),
    )?;
    let mut tools: HashSet<String> = HashSet::new();
    for ((fingerprint, (path, _)), result) in unread.into_iter().zip(read) {
        match result {
            Ok(meta) => {
                found.readings.insert(fingerprint, Ok(meta));
            }
            Err(Failure::File(why)) => {
                found.problems.push(format!("{}: {why}", path.display()));
                found.readings.insert(fingerprint, Err(why));
            }
            // Said once, and not remembered: the next scan tries again.
            Err(Failure::Tool(why)) => {
                tools.insert(why);
            }
        }
    }
    found.problems.extend(tools);
    found.problems.sort();
    Some(found)
}

struct Listed {
    /// Which of the roots it's in, by position.
    root: usize,
    path: String,
    full: PathBuf,
    format: Format,
    size: u64,
    modified: i64,
    created: i64,
}

struct Walk<'a> {
    base: &'a Path,
    root: usize,
    listed: &'a mut Vec<Listed>,
    unread: &'a mut Vec<String>,
    problems: &'a mut Vec<String>,
}

impl Walk<'_> {
    /// `path` is `folder` relative to the root.
    fn folder(&mut self, folder: &Path, path: &str) {
        let entries = fs::read_dir(folder).and_then(|entries| entries.collect::<io::Result<Vec<_>>>());
        let mut entries = match entries {
            Ok(entries) => entries,
            Err(e) => {
                self.unread.push(path.to_owned());
                return self.problems.push(format!("{}: {e}", folder.display()));
            }
        };
        entries.sort_by_key(fs::DirEntry::file_name);
        if entries.iter().any(|e| e.file_name().to_str().is_some_and(game::is_named_in)) {
            entries.retain(|e| e.file_name().to_str().is_some_and(game::is_named_in));
        }
        let format = |e: &fs::DirEntry| Format::of(&e.path());
        let has_songs = entries.iter().any(|e| format(e) == Some(Format::Audio));
        for entry in entries {
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                if Format::of(&entry.path()).is_some() {
                    self.problems.push(format!("{}: its name isn't valid text", entry.path().display()));
                }
                continue;
            };
            if name.starts_with('.') {
                continue;
            }
            let path = if path.is_empty() { name.to_owned() } else { format!("{path}/{name}") };
            // This doesn't follow symlinks, so a link back up the tree can't loop the scan.
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() {
                self.folder(&entry.path(), &path);
            } else if kind.is_file()
                && let Some(format) = Format::of(&entry.path())
                && !(has_songs && is_of_album(name))
            {
                match entry.metadata() {
                    Ok(meta) => self.listed.push(Listed {
                        root: self.root,
                        full: self.base.join(&path),
                        path,
                        format,
                        size: meta.len(),
                        modified: nanos(meta.modified()),
                        // Some file systems don't say when.
                        created: nanos(meta.created().or_else(|_| meta.modified())) / 1_000_000_000,
                    }),
                    Err(e) => {
                        self.problems.push(format!("{}: {e}", entry.path().display()));
                        self.unread.push(path);
                    }
                }
            }
        }
    }
}

/// Whether a file beside songs is what came in the album's box, and nothing by itself.
fn is_of_album(name: &str) -> bool {
    let name = name.to_lowercase();
    let said = ["booklet", "lyric", "liner", "artwork", "inlay"];
    name.ends_with(".pdf") && said.iter().any(|w| name.contains(w))
}

/// Nanoseconds since the Unix epoch, or 0 for a time before it or none.
fn nanos(time: io::Result<SystemTime>) -> i64 {
    let since = time.ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok());
    since.and_then(|d| i64::try_from(d.as_nanos()).ok()).unwrap_or(0)
}

/// Most threads working at once. They mostly wait for the disk, which serves several reads at a
/// time.
const MAX_WORKERS: usize = 16;

/// Runs `work` on every one of `jobs` over several threads and keeps their order. `progress`
/// hears how many are done; once it returns false the work stops and there's no result.
fn parallel<T: Sync, R: Send>(
    jobs: &[T],
    work: impl Fn(&T) -> R + Sync,
    mut progress: impl FnMut(usize, usize) -> bool,
) -> Option<Vec<R>> {
    if !progress(0, jobs.len()) {
        return None;
    }
    let workers = std::thread::available_parallelism().map_or(1, |n| n.get()).min(MAX_WORKERS).min(jobs.len());
    let (next, stop) = (AtomicUsize::new(0), AtomicBool::new(false));
    let mut results: Vec<Option<R>> = Vec::new();
    results.resize_with(jobs.len(), || None);
    let (tx, rx) = mpsc::channel();
    std::thread::scope(|scope| {
        for _ in 0..workers {
            let (tx, next, stop, work) = (tx.clone(), &next, &stop, &work);
            scope.spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    let at = next.fetch_add(1, Ordering::Relaxed);
                    let Some(job) = jobs.get(at) else { return };
                    if tx.send((at, work(job))).is_err() {
                        return;
                    }
                }
            });
        }
        drop(tx);
        for (done, (at, result)) in rx.iter().enumerate() {
            results[at] = Some(result);
            if !progress(done + 1, jobs.len()) {
                stop.store(true, Ordering::Relaxed);
                return;
            }
        }
    });
    results.into_iter().collect()
}
