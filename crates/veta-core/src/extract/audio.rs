//! Music and audiobooks. A file is one song of an album or one part of a book, and says what the
//! whole is called, so [`super::identity`] puts them together.

use std::borrow::Cow;
use std::path::Path;

use lofty::config::ParseOptions;
use lofty::file::{AudioFile, TaggedFile, TaggedFileExt};
use lofty::picture::PictureType;
use lofty::probe::Probe;
use lofty::tag::{Accessor, ItemKey, Tag};

use super::{Failure, language, push};
use crate::item::Metadata;
use crate::property::{ItemType, id};
use crate::value::{PartialDate, text_key};

/// The files lofty reads that hold sound alone.
pub const EXTENSIONS: [&str; 16] =
    ["mp3", "flac", "ogg", "oga", "opus", "m4a", "m4b", "aac", "wav", "aif", "aiff", "ape", "mpc", "wv", "spx", "mka"];

/// What a file says that's about it alone, and not about what it's part of. These aren't
/// properties: they're for telling the parts apart.
pub const TRACK_TITLE: &str = "track_title";
pub const TRACK: &str = "track";
pub const DISC: &str = "disc";
pub const TRACK_ARTIST: &str = "track_artist";
/// MusicBrainz' number for the release, the same in all of its songs.
pub const RELEASE: &str = "release";
/// Set when its tags say it's spoken.
const SPOKEN: &str = "spoken";

/// Pictures beside the songs, for those without one of their own.
const FOLDER_COVERS: [&str; 5] = ["cover", "folder", "front", "album", "albumart"];

pub fn read(path: &Path) -> Result<Metadata, Failure> {
    let file = open(path, false).map_err(Failure::File)?;
    let mut out = Metadata::new();
    let seconds = file.properties().duration().as_secs_f64();
    if seconds > 0.0 {
        push(&mut out, id::DURATION, seconds.to_string());
    }
    let Some(tag) = file.primary_tag().or_else(|| file.first_tag()) else { return Ok(out) };
    let one = |key: ItemKey| tag.get_string(key).map(str::trim).filter(|v| !v.is_empty());
    let title = tag.title().map(|t| t.trim().to_owned()).filter(|t| !t.is_empty());
    push(&mut out, TRACK_TITLE, title.unwrap_or_default());
    push(&mut out, TRACK, tag.track().map(|n| n.to_string()).unwrap_or_default());
    push(&mut out, DISC, tag.disk().map(|n| n.to_string()).unwrap_or_default());
    push(&mut out, RELEASE, one(ItemKey::MusicBrainzReleaseId).unwrap_or_default());
    push(&mut out, id::TITLE, tag.album().map(|t| t.trim().to_owned()).unwrap_or_default());

    let genres = many(tag, &[ItemKey::Genre], &[';', ',', '/', '\0']);
    let is_spoken = |g: &String| {
        let g = text_key(g).replace([' ', '-', '&'], "");
        ["audiobook", "audiobooks", "booksspoken", "spokenword", "booksandspoken"].contains(&g.as_str())
    };
    if genres.iter().any(is_spoken) {
        push(&mut out, SPOKEN, "yes");
    }
    genres.iter().filter(|g| !is_spoken(g)).for_each(|g| push(&mut out, id::GENRE, g.as_str()));

    // One line can name several ("A & B feat. C"), and only the lists tell where one ends.
    let song = listed(tag, ItemKey::TrackArtists, ItemKey::TrackArtist);
    let mut whole = listed(tag, ItemKey::AlbumArtists, ItemKey::AlbumArtist);
    if whole.is_empty() {
        whole = song.iter().map(|a| before_guests(a).to_owned()).collect();
    }
    for artist in &whole {
        push(&mut out, id::ARTIST, artist.as_str());
    }
    push(&mut out, TRACK_ARTIST, one(ItemKey::TrackArtist).unwrap_or_default());
    // "Various Artists" are nobody, and everyone on it is.
    let is_guest = |a: &&String| !whole.iter().any(|w| text_key(w) == text_key(a));
    if tag.get_string(ItemKey::TrackArtists).is_some() {
        song.iter().filter(is_guest).for_each(|a| push(&mut out, id::GUEST, a.as_str()));
    }
    let people = [
        (id::COMPOSER, &[ItemKey::Composer][..]),
        (id::WRITER, &[ItemKey::Lyricist, ItemKey::Writer]),
        (id::PRODUCER, &[ItemKey::Producer]),
        (id::LABEL, &[ItemKey::Label]),
    ];
    for (id, keys) in people {
        many(tag, keys, &[';', '\0']).into_iter().for_each(|name| push(&mut out, id, name));
    }
    if !out.contains_key(id::LABEL) {
        push(&mut out, id::LABEL, one(ItemKey::Publisher).unwrap_or_default());
    }
    for code in many(tag, &[ItemKey::Language], &[';', '/', ',', '\0']) {
        push(&mut out, id::LANGUAGE, language::name(&code).unwrap_or_default());
    }
    for kind in many(tag, &[ItemKey::MusicBrainzReleaseType], &[';', '/', ',', '\0']) {
        push(&mut out, id::RELEASE_TYPE, release_type(&kind));
    }
    if one(ItemKey::FlagCompilation).is_some_and(|c| ["1", "true", "yes"].contains(&c.to_lowercase().as_str())) {
        push(&mut out, id::RELEASE_TYPE, "Compilation");
    }
    // When it first came out is what people know it by, and not when this edition did.
    let dates = |keys: &[ItemKey]| {
        let read = keys.iter().flat_map(|k| tag.get_strings(*k)).filter_map(PartialDate::parse);
        // "2017" and "2017-09-15" can both be there: the longer says more.
        read.max_by_key(|d| d.to_string().len())
    };
    let first = dates(&[ItemKey::OriginalReleaseDate]);
    if let Some(date) = first.or_else(|| dates(&[ItemKey::RecordingDate, ItemKey::ReleaseDate, ItemKey::Year])) {
        push(&mut out, id::RELEASED, date.to_string());
        push(&mut out, id::YEAR, date.year().to_string());
    }
    Ok(out)
}

fn open(path: &Path, pictures: bool) -> Result<TaggedFile, String> {
    let options = ParseOptions::new().read_cover_art(pictures);
    let probe = Probe::open(path).map_err(|e| e.to_string())?.options(options);
    probe.guess_file_type().map_err(|e| e.to_string())?.read().map_err(|e| e.to_string())
}

/// The values of some tags, split where several are in one, and once each.
fn many(tag: &Tag, keys: &[ItemKey], separators: &[char]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for value in keys.iter().flat_map(|k| tag.get_strings(*k)).flat_map(|v| v.split(separators)).map(str::trim) {
        if !value.is_empty() && !out.iter().any(|o| text_key(o) == text_key(value)) {
            out.push(value.to_owned());
        }
    }
    out
}

/// Names from the tag that lists them one by one, else from the one that's a line.
fn listed(tag: &Tag, list: ItemKey, line: ItemKey) -> Vec<String> {
    let names = many(tag, &[list], &[';', '\0']);
    if names.is_empty() { many(tag, &[line], &[';', '\0']) } else { names }
}

/// "A feat. B" is by A.
fn before_guests(artist: &str) -> &str {
    let lower = artist.to_ascii_lowercase();
    let at = [" feat. ", " feat ", " ft. ", " ft ", " featuring ", " (feat"].iter().filter_map(|f| lower.find(f)).min();
    at.map_or(artist, |at| &artist[..at])
}

/// "album" is "Album" and "ep" is "EP".
fn release_type(kind: &str) -> String {
    match kind.to_lowercase().as_str() {
        "ep" => "EP".into(),
        "dj-mix" => "DJ-mix".into(),
        lower => {
            let mut chars = lower.chars();
            chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
        }
    }
}

/// What a file is, by what it says and where it is.
pub fn item_type(path: &Path, said: &Metadata) -> ItemType {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
    let folders = path.parent().map(|f| f.to_string_lossy().to_lowercase()).unwrap_or_default();
    if said.contains_key(SPOKEN) || ext == "m4b" || folders.contains("audiobook") {
        ItemType::Audiobook
    } else if said.contains_key(id::TITLE) || guess(path).contains_key(id::TITLE) {
        ItemType::Album
    } else {
        ItemType::Audio
    }
}

/// What a file and its place say, as the type of thing it's part of has it.
pub fn describe(path: &Path, mut said: Metadata, item_type: ItemType) -> (Metadata, Metadata) {
    let mut name = guess(path);
    said.remove(SPOKEN);
    let is_whole = said.contains_key(id::TITLE) || name.contains_key(id::TITLE);
    if item_type == ItemType::Audio || !is_whole {
        // It's by itself, so it goes by its own title.
        for meta in [&mut said, &mut name] {
            meta.remove(id::TITLE);
            meta.get(TRACK_TITLE).cloned().into_iter().for_each(|title| drop(meta.insert(id::TITLE.into(), title)));
        }
    }
    if item_type != ItemType::Audiobook {
        return (said, name);
    }
    for meta in [&mut said, &mut name] {
        if let Some(authors) = meta.remove(id::ARTIST) {
            meta.insert(id::AUTHOR.into(), authors);
        }
    }
    // Whoever reads it is where a song's composer goes.
    if let Some(readers) = said.remove(id::COMPOSER) {
        let is_author = |r: &String| said.get(id::AUTHOR).is_some_and(|a| a.iter().any(|a| text_key(a) == text_key(r)));
        let readers: Vec<String> = readers.into_iter().filter(|r| !is_author(r)).collect();
        if !readers.is_empty() {
            said.insert(id::NARRATOR.into(), readers);
        }
    }
    for (song, book) in [(id::LABEL, id::PUBLISHER), (id::RELEASED, id::PUBLISHED)] {
        said.remove(song).into_iter().for_each(|v| drop(said.insert(book.into(), v)));
    }
    [id::GUEST, id::RELEASE_TYPE].iter().for_each(|id| drop(said.remove(*id)));
    (said, name)
}

/// What a file's place says: "Artist - Album (1999)/03 - Song.flac".
fn guess(path: &Path) -> Metadata {
    let mut out = Metadata::new();
    let stem = path.file_stem().map(|s| s.to_string_lossy().replace('_', " ")).unwrap_or_default();
    let digits = stem.chars().take_while(char::is_ascii_digit).count();
    let rest = stem[digits..].trim_start_matches([' ', '.', '-', ')']);
    let is_numbered = (1..=3).contains(&digits) && !rest.is_empty() && rest.len() < stem.len() - digits;
    push(&mut out, TRACK_TITLE, if is_numbered { rest.trim() } else { stem.trim() });
    if !is_numbered {
        return out;
    }
    push(&mut out, TRACK, stem[..digits].trim_start_matches('0'));
    let folder = path.parent().and_then(|f| f.file_name()).map(|f| f.to_string_lossy().replace('_', " "));
    let Some(mut folder) = folder.filter(|f| !f.trim().is_empty()) else { return out };
    // "[FLAC]", "{CD}", and the year wherever it is.
    while let Some((from, to)) =
        folder.find(['[', '{', '(']).and_then(|f| Some((f, f + folder[f..].find([']', '}', ')'])?)))
    {
        let aside = folder[from + 1..to].trim().to_owned();
        if aside.len() == 4 && PartialDate::parse(&aside).is_some() {
            push(&mut out, id::YEAR, aside);
        }
        folder.replace_range(from..=to, "");
    }
    let folder = folder.split_whitespace().collect::<Vec<_>>().join(" ");
    let (artist, title) = folder.split_once(" - ").map_or((None, folder.as_str()), |(a, t)| (Some(a), t));
    push(&mut out, id::ARTIST, artist.unwrap_or_default());
    push(&mut out, id::TITLE, title.trim_matches([' ', '-']));
    out
}

/// The picture in a song, else the one beside it.
pub fn cover(path: &Path) -> Result<Option<Vec<u8>>, Failure> {
    let read = open(path, true);
    if let Ok(file) = &read {
        let pictures = || file.tags().iter().flat_map(|t| t.pictures());
        let front = pictures().find(|p| p.pic_type() == PictureType::CoverFront).or_else(|| pictures().next());
        if let Some(picture) = front {
            return Ok(Some(picture.data().to_vec()));
        }
    }
    let beside = path.parent().and_then(|folder| std::fs::read_dir(folder).ok()).into_iter().flatten().flatten();
    let mut found: Vec<(usize, std::path::PathBuf)> = beside
        .filter_map(|entry| {
            let path = entry.path();
            let name: Cow<str> = path.file_stem()?.to_string_lossy();
            let ext = path.extension()?.to_str()?.to_ascii_lowercase();
            let place = FOLDER_COVERS.iter().position(|c| name.eq_ignore_ascii_case(c))?;
            ["jpg", "jpeg", "png", "webp"].contains(&ext.as_str()).then_some((place, path))
        })
        .collect();
    found.sort();
    if let Some((_, path)) = found.first() {
        return std::fs::read(path).map(Some).map_err(|e| Failure::File(e.to_string()));
    }
    read.map(|_| None).map_err(Failure::File)
}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::PathBuf;

    use lofty::config::WriteOptions;
    use lofty::tag::{ItemValue, TagExt, TagItem, TagType};

    use super::*;

    /// A silent WAV with these tags.
    pub(crate) fn song(path: &Path, tags: &[(ItemKey, &str)]) {
        let samples = vec![0u8; 8000];
        let mut wav = Vec::new();
        wav.extend(b"RIFF");
        wav.extend((36 + samples.len() as u32).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        for n in [1u16, 1] {
            wav.extend(n.to_le_bytes());
        }
        for n in [8000u32, 8000] {
            wav.extend(n.to_le_bytes());
        }
        for n in [1u16, 8] {
            wav.extend(n.to_le_bytes());
        }
        wav.extend(b"data");
        wav.extend((samples.len() as u32).to_le_bytes());
        wav.extend(samples);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, wav).unwrap();
        let mut tag = Tag::new(TagType::Id3v2);
        for (key, value) in tags {
            tag.push(TagItem::new(*key, ItemValue::Text((*value).to_owned())));
        }
        tag.save_to_path(path, WriteOptions::default()).unwrap();
    }

    fn at(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("veta-audio-{}-{name}", std::process::id()))
    }

    #[test]
    fn a_songs_tags_say_what_album_it_is_on() {
        let path = at("a.wav");
        song(
            &path,
            &[
                (ItemKey::TrackTitle, "Wayfaring Stranger"),
                (ItemKey::TrackArtist, "Burial feat. Someone"),
                (ItemKey::AlbumArtist, "Burial"),
                (ItemKey::AlbumTitle, "Rival Dealer"),
                (ItemKey::TrackNumber, "2"),
                (ItemKey::Genre, "Electronic, UK Garage"),
                (ItemKey::RecordingDate, "2013-12-11"),
                (ItemKey::Producer, "Burial; Another"),
            ],
        );
        let said = read(&path).unwrap();
        let get = |id: &str| said.get(id).map(|v| v.join("+")).unwrap_or_default();
        assert_eq!((get(id::TITLE), get(id::ARTIST), get(TRACK)), ("Rival Dealer".into(), "Burial".into(), "2".into()));
        assert_eq!((get(id::GENRE), get(id::YEAR)), ("Electronic+UK Garage".into(), "2013".into()));
        assert_eq!((get(id::PRODUCER), get(id::DURATION)), ("Burial+Another".into(), "1".into()));
        assert_eq!(item_type(&path, &said), ItemType::Album);
        std::fs::remove_file(path).unwrap();
        assert_eq!(before_guests("Burial feat. Someone"), "Burial");
    }

    #[test]
    fn a_book_is_told_from_an_album() {
        let meta = |pairs: &[(&str, &str)]| -> Metadata {
            pairs.iter().map(|(id, v)| ((*id).into(), vec![v.to_string()])).collect()
        };
        let said =
            meta(&[(id::TITLE, "Dune"), (id::ARTIST, "Frank Herbert"), (id::COMPOSER, "Simon Vance"), (SPOKEN, "yes")]);
        let path = Path::new("a/01.mp3");
        assert_eq!(item_type(path, &said), ItemType::Audiobook);
        let (as_book, _) = describe(path, said.clone(), ItemType::Audiobook);
        assert_eq!((&as_book[id::AUTHOR][0][..], &as_book[id::NARRATOR][0][..]), ("Frank Herbert", "Simon Vance"));
        // Someone can say it's an album after all.
        assert_eq!(describe(path, said, ItemType::Album).0[id::ARTIST], ["Frank Herbert"]);
        assert_eq!(item_type(Path::new("Audiobooks/Dune/01.mp3"), &Metadata::new()), ItemType::Audiobook);
        assert_eq!(item_type(Path::new("a/dune.m4b"), &Metadata::new()), ItemType::Audiobook);
    }

    #[test]
    fn folders_name_what_the_tags_leave_out() {
        let get = |path: &str, id: &str| guess(Path::new(path)).get(id).map(|v| v.join("+")).unwrap_or_default();
        let path = "Mark Fell - Multistability (2010) [FLAC]/03 - Multistability 3.flac";
        assert_eq!((get(path, id::ARTIST), get(path, id::TITLE)), ("Mark Fell".into(), "Multistability".into()));
        assert_eq!((get(path, id::YEAR), get(path, TRACK)), ("2010".into(), "3".into()));
        assert_eq!(get(path, TRACK_TITLE), "Multistability 3");
        // Nothing says a loose file is part of anything.
        let loose = Path::new("Music/ily travis part 2.mp3");
        assert_eq!(item_type(loose, &Metadata::new()), ItemType::Audio);
        assert_eq!(describe(loose, Metadata::new(), ItemType::Audio).1[id::TITLE], ["ily travis part 2"]);
        assert_eq!(item_type(Path::new("Music/2046.mp3"), &Metadata::new()), ItemType::Audio);
    }
}
