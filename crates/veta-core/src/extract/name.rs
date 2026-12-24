//! What a file's name says. For films it usually says more than the file does: "Title (1971)",
//! "Title (Director, 1971)", "Title.1971.1080p.BluRay.x264-GROUP" or "Show.S01E02.Title".

use std::path::Path;

use super::{Format, push};
use crate::item::Metadata;
use crate::property::{ItemType, id};

/// What kind of item a file is and what its name says about it. `path` may be relative.
pub fn guess(path: &Path, format: Format) -> (ItemType, Metadata) {
    let mut out = Metadata::new();
    let stem = path.file_stem().map(|s| s.to_string_lossy()).unwrap_or_default();
    if format != Format::Video {
        push(&mut out, id::TITLE, stem.replace('_', " "));
        return (ItemType::Book, out);
    }
    let mut name = Name::read(&stem);
    // "Film (1985)/x-film-1080p-001.mkv" and "Film 1997/Part 4.mp4" are named by their folder. A
    // clip in "Holiday 2019" isn't, so the file has to look like a release or a part of one.
    if name.year.is_none() && name.episode.is_none() && (name.is_release || name.is_part) {
        let folder = path.parent().and_then(|p| p.file_name()).map(|f| Name::read(&f.to_string_lossy()));
        if let Some(folder) = folder.filter(|f| f.year.is_some() && f.episode.is_none()) {
            name = folder;
        }
    }
    let item_type = match (&name.episode, name.year) {
        (Some(_), _) => ItemType::Episode,
        (None, Some(_)) => ItemType::Movie,
        (None, None) if name.is_release || name.imdb.is_some() => ItemType::Movie,
        (None, None) => ItemType::Video,
    };
    if let Some((season, episode, title)) = name.episode {
        push(&mut out, id::SERIES, &name.title);
        push(&mut out, id::SEASON, season.map(|s| s.to_string()).unwrap_or_default());
        push(&mut out, id::EPISODE, episode.to_string());
        let place = season.map_or_else(|| format!("E{episode:02}"), |season| format!("S{season:02}E{episode:02}"));
        let title = if title.is_empty() { format!("{} {place}", name.title) } else { title };
        push(&mut out, id::TITLE, title.trim());
    } else {
        push(&mut out, id::TITLE, name.title);
    }
    push(&mut out, id::YEAR, name.year.map(|y| y.to_string()).unwrap_or_default());
    for director in name.directors {
        push(&mut out, id::DIRECTOR, director);
    }
    push(&mut out, id::IMDB, name.imdb.unwrap_or_default());
    (item_type, out)
}

/// The title and year in a video's title tag, or `None` when it's the name of the release it came
/// from or a web address.
pub fn from_title_tag(tag: &str) -> Option<(String, Option<u32>)> {
    let name = Name::read(tag);
    let lower = tag.to_lowercase();
    let is_address = ["www.", "http", ".com", ".org", ".net"].iter().any(|w| lower.contains(w));
    (!name.is_release && !name.title.is_empty() && !is_address).then_some((name.title, name.year))
}

/// Words that only release names use. The title ends before the first.
const RELEASE: [&str; 34] = [
    "4k", "uhd", "hdr", "hdr10", "bluray", "blu-ray", "bdrip", "brrip", "bdremux", "web-dl", "webdl", "webrip", "web",
    "hdtv", "dvdrip", "dvd", "dvd5", "dvd9", "vhsrip", "remux", "hevc", "avc", "xvid", "divx", "aac", "ac3", "dts",
    "flac", "10bit", "repack", "proper", "unrated", "multi", "hdrip",
];

fn is_release_word(word: &str) -> bool {
    let w = word.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
    let is_codec = ["x264", "x265", "h264", "h265", "h.264", "h.265"].iter().any(|c| w.starts_with(c));
    is_codec || RELEASE.contains(&w.as_str()) || has_lines(&w)
}

/// "1080p", or a word joined to it: "film-1080p-001".
fn has_lines(word: &str) -> bool {
    word.split('-').any(|w| {
        let lines = w.strip_suffix(['p', 'i']);
        lines.is_some_and(|n| ["480", "540", "576", "720", "1080", "1440", "2160"].contains(&n))
    })
}

#[derive(Debug, Default)]
struct Name {
    title: String,
    year: Option<u32>,
    directors: Vec<String>,
    /// Season, episode, and the episode's title. Anime often counts through all the seasons.
    episode: Option<(Option<u32>, u32, String)>,
    imdb: Option<String>,
    is_release: bool,
    /// "Part 4", "CD2": one piece of something.
    is_part: bool,
}

impl Name {
    fn read(raw: &str) -> Name {
        // Names without spaces use dots, underscores or pluses for them.
        let raw = without_video_id(raw);
        let spaces = raw.matches(' ').count();
        let mut text = raw.replace('_', " ");
        if raw.matches('.').count() > spaces {
            text = dots_to_spaces(&text);
        }
        if spaces == 0 {
            text = text.replace('+', " ");
        }
        // "[Group] Title", as anime is named.
        let group = text.trim_start().strip_prefix('[').and_then(|t| t.split_once(']')).map(|(_, rest)| rest.trim());
        let is_by_group = group.is_some_and(|rest| rest.starts_with(char::is_alphanumeric));
        if let Some(rest) = group.filter(|_| is_by_group) {
            text = rest.to_owned();
        }
        let words = words(&text);
        let release = words.iter().find(|(at, w)| *at > 0 && is_release_word(w)).map(|(at, _)| *at);
        let imdb = words.iter().find(|(_, w)| {
            w.strip_prefix("tt").is_some_and(|n| (7..=9).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit()))
        });
        let mut end = [release, imdb.map(|(at, _)| *at)].into_iter().flatten().min().unwrap_or(text.len());
        let mut name = Name {
            // Even when it's the first word, which leaves no title to cut.
            is_release: release.is_some() || words.iter().any(|(_, w)| has_lines(w)),
            imdb: imdb.map(|(_, w)| (*w).to_owned()),
            is_part: words.windows(2).any(|w| is_part(w[0].1, w[1].1)) || words.iter().any(|(_, w)| is_part_word(w)),
            ..Name::default()
        };
        let season_episode = words.iter().find_map(|(at, w)| {
            let (season, episode) = season_episode(w)?;
            Some((*at, w.len(), (Some(season), episode)))
        });
        // "Title - 05", or "05v2" when it was put right later. Only a group names films like that.
        let counted = words.windows(2).find_map(|w| {
            let number = w[1].1.split('v').next().unwrap_or_default();
            let is_number = (2..=4).contains(&number.len()) && number.bytes().all(|b| b.is_ascii_digit());
            let is_episode = is_by_group && w[0].1 == "-" && is_number;
            is_episode.then(|| Some((w[0].0, w[1].0 + w[1].1.len() - w[0].0, (None, number.parse().ok()?))))?
        });
        let episode = season_episode.or(counted);
        if let Some((at, len, (season, number))) = episode {
            let title = if at + len < end { tidy(before_open(&text[at + len..end])) } else { String::new() };
            name.episode = Some((season, number, title));
            end = end.min(at);
        }
        let mut start = 0;
        if let Some(year) = Year::find(&text, end) {
            name.year = Some(year.number);
            name.directors = year.director.into_iter().collect();
            if name.directors.is_empty() {
                name.directors = credited(&text[year.end..end.max(year.end)]);
            }
            match title_after(&text[..end], year.start) {
                // "Joseph Cornell - 1957 - Angel".
                Some(at) if name.directors.is_empty() => {
                    name.directors.push(tidy(&text[..year.start]));
                    start = at;
                }
                _ => end = end.min(year.start),
            }
        }
        // What's in square brackets after the title is about the copy.
        let title = if start > 0 { text[start..end].split('[').next().unwrap_or_default() } else { &text[..end] };
        name.title = tidy(before_open(title));
        if name.title.is_empty() {
            name.title = tidy(&text);
        }
        name
    }
}

/// What's before a bracket that's never closed, because what's in it was cut.
fn before_open(text: &str) -> &str {
    let open = text.rfind(['(', '[']).filter(|&at| at > 0 && !text[at..].contains([')', ']']));
    open.map_or(text, |at| &text[..at])
}

/// Dots for spaces, keeping the ones in "U.S.A.".
fn dots_to_spaces(name: &str) -> String {
    let parts: Vec<&str> = name.split('.').collect();
    let is_initial = |n: usize| parts.get(n).is_some_and(|p| p.len() == 1 && p.bytes().all(|b| b.is_ascii_uppercase()));
    let mut out = String::with_capacity(name.len());
    for (n, part) in parts.iter().enumerate() {
        out.push_str(part);
        let is_in = is_initial(n) && is_initial(n + 1);
        let is_last = is_initial(n) && n > 0 && is_initial(n - 1);
        if is_in || is_last {
            out.push('.');
        }
        if !is_in && n + 1 < parts.len() {
            out.push(' ');
        }
    }
    out
}

/// Who it's by, when that's what follows the year: "(2024) by Diaa Lagan & Fuad Halwani",
/// "(1982) dir. Nathaniel Dorsky".
fn credited(after: &str) -> Vec<String> {
    let after = after.trim_start();
    let lower = after.to_lowercase();
    let said = ["directed by ", "dir. ", "dir ", "by "].iter().find(|w| lower.starts_with(**w));
    let Some(names) = said.and_then(|w| after.get(w.len()..)) else { return Vec::new() };
    let names = names.split(['[', '(']).next().unwrap_or_default();
    let is_name = |n: &String| {
        !n.is_empty() && n.chars().count() <= 40 && n.chars().all(|c| c.is_alphabetic() || " .'’-".contains(c))
    };
    let names: Vec<String> = names.split([',', '&']).flat_map(|n| n.split(" and ")).map(tidy).collect();
    if names.iter().all(is_name) { names } else { Vec::new() }
}

/// Where the title starts in "Director - 1957 - Title" and "Director - (2009) Title", given where
/// the year does.
fn title_after(text: &str, year: usize) -> Option<usize> {
    let before = text[..year].trim_end().strip_suffix(['-', '–'])?;
    let is_name = before.ends_with(' ') && before.split_whitespace().count() > 1 && !before.contains(['(', '[']);
    let digits = year + text[year..].find(|c: char| c.is_ascii_digit())?;
    let after = text.get(digits + 4..)?;
    let after = after.trim_start_matches(|c: char| c.is_whitespace() || ")]-–".contains(c));
    let is_title = after.chars().next().is_some_and(char::is_alphanumeric);
    (is_name && is_title).then(|| text.len() - after.len())
}

/// Downloaders end names with the video's id: "Title [mxrpZ2Jhduw]".
fn without_video_id(name: &str) -> &str {
    let Some((title, id)) = name.trim_end().strip_suffix(']').and_then(|n| n.rsplit_once('[')) else { return name };
    let is_id = id.len() >= 8
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        && (id.bytes().any(|b| b.is_ascii_digit()) || id.bytes().skip(1).any(|b| b.is_ascii_uppercase()));
    if is_id && !title.trim().is_empty() { title } else { name }
}

struct Year {
    number: u32,
    /// Where the title ends: at the year, or the bracket it's in.
    start: usize,
    /// Past its bracket.
    end: usize,
    director: Option<String>,
}

impl Year {
    /// The year a film came out: the last one before `end`, one in brackets first. A year that
    /// opens the name is its title ("2046", "1917 (2019)").
    fn find(text: &str, end: usize) -> Option<Year> {
        let years: Vec<Year> = text
            .match_indices(|c: char| c.is_ascii_digit())
            .filter(|(at, _)| (1..end).contains(at))
            .filter_map(|(at, _)| Year::at(text, at))
            .collect();
        let bracketed = years.iter().rposition(|y| matches!(text.as_bytes()[y.start], b'(' | b'['));
        let chosen = bracketed.or(years.len().checked_sub(1))?;
        years.into_iter().nth(chosen)
    }

    /// Reads the year at `at`, which is past the start.
    fn at(text: &str, at: usize) -> Option<Year> {
        let bytes = text.as_bytes();
        let number: u32 = text.get(at..at + 4)?.parse().ok().filter(|y| (1888..=2099).contains(y))?;
        // Not part of a longer number, a word or a date. "1983-108" is no date, and "(1961-64)" is
        // when it was made.
        let rest = text[at + 4..].strip_prefix(['-', '.']).unwrap_or_default();
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        let is_range = digits == 2 && rest[2..].starts_with([')', ']']) && matches!(bytes[at - 1], b'(' | b'[');
        let ends_in_date = matches!(digits, 1 | 2) && !is_range;
        let begins_in_date = matches!(bytes[at - 1], b'-' | b'.') && at > 1 && bytes[at - 2].is_ascii_digit();
        let is_joined = |b: Option<&u8>| b.is_some_and(u8::is_ascii_alphanumeric);
        if is_joined(bytes.get(at - 1)) || is_joined(bytes.get(at + 4)) || begins_in_date || ends_in_date {
            return None;
        }
        let bracket = text[..at].rfind(['(', '[']).filter(|&open| !text[open..at].contains([')', ']']));
        let Some(open) = bracket else {
            return Some(Year { number, start: at, end: at + 4, director: None });
        };
        // "(Director, 1971)", and only that: "(English subs, 1971)" has no way to be told apart.
        let closed = matches!(bytes.get(at + 4), Some(b')' | b']'));
        let director = text[open + 1..at].trim_end().strip_suffix(',').map(str::trim).filter(|d| {
            closed && !d.is_empty() && d.chars().all(|c| c.is_alphabetic() || " .'’-&".contains(c)) && d.len() <= 60
        });
        let end = at + 4 + usize::from(closed);
        Some(Year { number, start: open, end, director: director.map(str::to_owned) })
    }
}

/// Words with where each starts, split at spaces and brackets.
fn words(text: &str) -> Vec<(usize, &str)> {
    let splits = |c: char| c.is_whitespace() || "()[]{},".contains(c);
    text.split(splits).filter(|w| !w.is_empty()).map(|w| (w.as_ptr() as usize - text.as_ptr() as usize, w)).collect()
}

/// "S01E02", "s1e2" and what follows it ("S01E02-E03").
fn season_episode(word: &str) -> Option<(u32, u32)> {
    let lower = word.to_ascii_lowercase();
    let (season, rest) = lower.strip_prefix('s')?.split_once('e')?;
    let episode: String = rest.chars().take_while(char::is_ascii_digit).collect();
    ((1..=2).contains(&season.len()) && (1..=4).contains(&episode.len())).then_some(())?;
    Some((season.parse().ok()?, episode.parse().ok()?))
}

fn is_part(word: &str, next: &str) -> bool {
    ["part", "cd", "disc", "disk"].iter().any(|p| word.eq_ignore_ascii_case(p)) && next.parse::<u32>().is_ok()
}

fn is_part_word(word: &str) -> bool {
    let lower = word.to_ascii_lowercase();
    ["part", "cd", "disc", "disk"].iter().any(|p| lower.strip_prefix(p).is_some_and(|n| n.parse::<u32>().is_ok()))
}

/// Without the separators and open brackets a cut leaves at its ends.
fn tidy(s: &str) -> String {
    let s = s.trim_matches(|c: char| c.is_whitespace() || "-–_,.+".contains(c));
    let s = s.trim_end_matches(|c: char| c.is_whitespace() || "([{-–".contains(c));
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn video(path: &str) -> (ItemType, String) {
        let (item_type, meta) = guess(Path::new(path), Format::Video);
        let shown = ["title", "year", "director", "series", "season", "episode", "imdb"]
            .iter()
            .filter_map(|id| Some(meta.get(*id)?.join("+")))
            .collect::<Vec<_>>()
            .join(" | ");
        (item_type, shown)
    }

    #[test]
    fn films() {
        for (path, want) in [
            ("Call Girl [1982].mkv", "Call Girl | 1982"),
            ("Permette Rocco Papoleo (Ettore Scola, 1971).mkv", "Permette Rocco Papoleo | 1971 | Ettore Scola"),
            ("Une nouvelle vie (A New Life)(1993).avi", "Une nouvelle vie (A New Life) | 1993"),
            ("Still.Life.2006.1080p.BluRay.x264.DD.5.1-ADE.mkv", "Still Life | 2006"),
            ("Saudade.2012.Jean-Claude.Rousseau.DVDRip.DD2.0.x264.mkv", "Saudade | 2012"),
            ("Red.2020.1080p.NF.WEB-DL.DDP5.1.x264-PLB.tt11772516.mkv", "Red | 2020 | tt11772516"),
            ("My Morning with Magic Mike (2024) 480p.mkv", "My Morning with Magic Mike | 2024"),
            ("Mr. Nobody (2009).mkv", "Mr. Nobody | 2009"),
            ("2001 A Space Odyssey 1968 2160p.mkv", "2001 A Space Odyssey | 1968"),
            ("Blade Runner 2049 (2017).mkv", "Blade Runner 2049 | 2017"),
            ("1917.2019.1080p.mkv", "1917 | 2019"),
            ("Paris 1919 [1080p].mkv", "Paris | 1919"),
            (
                "Joy ＂Whirlpool＂ (aka Yorokobi) (1992) [English subs] [FzmVpfu7CBY].webm",
                "Joy ＂Whirlpool＂ (aka Yorokobi) | 1992",
            ),
            ("Taipei Story (1985)/x-taipeis-1080p-001.mkv", "Taipei Story | 1985"),
            (
                "Edward Yang/Floating Weeds (Duckweed) 1981/十一個女人_【浮萍】(1080p)-002.mp4",
                "Floating Weeds (Duckweed) | 1981",
            ),
            ("BLUE MOON 1997/Part+4.mp4", "BLUE MOON | 1997"),
            ("That.Day.On.the.Beach.1983-108-worldmkv.mkv", "That Day On the Beach | 1983"),
            ("Stan Brakhage - Dog Star Man (1961-64) [lb5Ko_sTwlc].mkv", "Stan Brakhage - Dog Star Man | 1961"),
            ("Joseph Cornell - 1957 - Angel.mkv", "Angel | 1957 | Joseph Cornell"),
            ("John Smith - 1999 - Regression [DVD-PAL].mkv", "Regression | 1999 | John Smith"),
            ("Kurt KREN - 1964 - 9-64 O tannenbaum.avi", "9-64 O tannenbaum | 1964 | Kurt KREN"),
            ("Jiayin Liu - (2009) Oxhide II.mkv", "Oxhide II | 2009 | Jiayin Liu"),
            ("Lights - Marie Menken - 1966.mkv", "Lights - Marie Menken | 1966"),
            ("untitled (2023) by Park Kyujae [KWMG-FxkKH4].mkv", "untitled | 2023 | Park Kyujae"),
            ("Swain 1950 dir Gregory Markopoulos.mkv", "Swain | 1950 | Gregory Markopoulos"),
            (
                "Gaza.MP4 (2024) by Diaa Lagan, Mohannad El-Masria & Fuad Halwani [6xpAd6dPUS4].mp4",
                "Gaza.MP4 | 2024 | Diaa Lagan+Mohannad El-Masria+Fuad Halwani",
            ),
            ("Holiday (2019) by the sea at 5.mkv", "Holiday | 2019"),
            ("[Group] Hinata no Aoshigure (BD 1080p) [E339C4B8].mkv", "Hinata no Aoshigure"),
            ("Christmas.U.S.A.1949.DVDRip.x264-HANDJOB.mkv", "Christmas U.S.A | 1949"),
            ("As.I.Was.Moving.2000.1080p.mkv", "As I Was Moving | 2000"),
            (
                "The Great Art of Knowing (2004) - David Gatten [384390463_456239586].mp4",
                "The Great Art of Knowing | 2004",
            ),
        ] {
            assert_eq!(video(path), (ItemType::Movie, want.to_owned()), "{path}");
        }
    }

    #[test]
    fn episodes() {
        for (path, want) in [
            (
                "Blossoms.Shanghai.S01E03.WEB-DL.1080p.mkv [1FeL_WGR].mp4",
                "Blossoms Shanghai S01E03 | Blossoms Shanghai | 1 | 3",
            ),
            ("The Show (2010) - s02e10 - The One.mkv", "The One | 2010 | The Show | 2 | 10"),
            ("[Group] Planetes - 05 [BD 1080p][A1B2C3D4].mkv", "Planetes E05 | Planetes | 5"),
            ("[Group] One Piece - 1071v2 (1080p) [ABCD1234].mkv", "One Piece E1071 | One Piece | 1071"),
            ("[Group] Monster - S01E02 - Downfall [1080p].mkv", "Downfall | Monster | 1 | 2"),
        ] {
            assert_eq!(video(path), (ItemType::Episode, want.to_owned()), "{path}");
        }
    }

    #[test]
    fn other_videos_keep_their_name() {
        for (path, want) in [
            ("Concert Vids/2024-11-14_Sampha/IMG_1527.MOV", "IMG 1527"),
            ("Holiday 2019/beach.mp4", "beach"),
            ("Recording 2024-05-01 10.32.15.mp4", "Recording 2024-05-01 10.32.15"),
            ("2046.mkv", "2046"),
            ("Nikes (21-07-2015).mp4", "Nikes (21-07-2015)"),
            ("Will You Look At Me [1006042481].mp4", "Will You Look At Me"),
            ("Trailer [criterion].mp4", "Trailer [criterion]"),
            ("YEEZY SEASON APPROACHING.mp4", "YEEZY SEASON APPROACHING"),
        ] {
            assert_eq!(video(path), (ItemType::Video, want.to_owned()), "{path}");
        }
    }

    #[test]
    fn title_tags_are_cleaned_and_releases_and_sites_left_out() {
        let read = |tag| from_title_tag(tag).map(|(title, year)| (title, year.unwrap_or(0)));
        assert_eq!(read("Le Pont du Nord"), Some(("Le Pont du Nord".into(), 0)));
        assert_eq!(read("Melancholia (2008) @ SaL"), Some(("Melancholia".into(), 2008)));
        for bad in ["Film.1971.1080p.x264", "www.example.com", "", "Ripped by http://x.y"] {
            assert_eq!(read(bad), None, "{bad}");
        }
    }
}
