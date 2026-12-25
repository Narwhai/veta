//! Console games, as people keep them for emulators. What a file is for comes from its ending or,
//! for discs, from the folder it's in, which emulators and their front ends all name alike. Most
//! say more inside: a code, a title, a publisher, an icon.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use image::{DynamicImage, Rgba, RgbaImage, imageops::FilterType};

use super::{Failure, language, letters, push};
use crate::item::Metadata;
use crate::property::id;

/// What a file calls itself, which isn't always how it's written.
const OWN_TITLE: &str = "own_title";
/// How much a game in a folder takes, when its file is only the one that names it.
pub const WHOLE_SIZE: &str = "whole_size";

struct Platform {
    name: &'static str,
    /// Folders that hold its games.
    folders: &'static [&'static str],
    /// Endings nothing else has.
    own: &'static [&'static str],
    /// Endings that are its games' only in its folders.
    inside: &'static [&'static str],
}

const fn platform(
    name: &'static str,
    folders: &'static [&'static str],
    own: &'static [&'static str],
    inside: &'static [&'static str],
) -> Platform {
    Platform { name, folders, own, inside }
}

const DISCS: &[&str] = &["iso", "chd", "cue"];
const PLATFORMS: [Platform; 33] = [
    platform("Game Boy Advance", &["gba"], &["gba"], &[]),
    platform("Game Boy Color", &["gbc"], &["gbc"], &[]),
    platform("Game Boy", &["gb"], &["gb"], &[]),
    platform("Nintendo DS", &["nds", "ds"], &["nds", "dsi"], &[]),
    platform("Nintendo 3DS", &["n3ds", "3ds"], &["3ds", "cci", "cia", "cxi"], &[]),
    platform("Nintendo Switch", &["switch"], &["nsp", "xci", "nsz", "xcz"], &[]),
    platform("NES", &["nes", "famicom"], &["nes", "fds"], &["unf"]),
    platform("Super Nintendo", &["snes", "snesna", "sfc"], &["sfc", "smc"], &[]),
    platform("Nintendo 64", &["n64"], &["n64", "z64", "v64"], &[]),
    platform("Wii U", &["wiiu"], &["wua", "wud", "wux"], &[]),
    platform("Wii", &["wii"], &["wbfs"], &["iso", "wad"]),
    platform("GameCube", &["gc", "gamecube", "ngc"], &["rvz", "gcz", "wia", "gcm"], &["iso", "ciso"]),
    platform("Virtual Boy", &["virtualboy"], &[], &["vb"]),
    platform("PlayStation Vita", &["psvita", "vita"], &["vpk"], &[]),
    platform("PlayStation Portable", &["psp"], &["cso"], &["iso", "chd", "pbp"]),
    platform("PlayStation", &["psx", "ps1", "playstation"], &[], &["cue", "chd", "pbp", "iso"]),
    platform("PlayStation 2", &["ps2", "playstation2"], &[], DISCS),
    platform("PlayStation 3", &["ps3", "playstation3"], &[], &["iso"]),
    platform("Xbox", &["xbox"], &[], &["iso", "xiso"]),
    platform("Xbox 360", &["xbox360"], &[], &["iso"]),
    platform("Mega Drive", &["megadrive", "megadrivejp", "genesis"], &["smd"], &["md", "gen", "bin"]),
    platform("Sega CD", &["segacd", "megacd", "megacdjp"], &[], DISCS),
    platform("Sega 32X", &["sega32x", "sega32xjp", "sega32xna"], &["32x"], &[]),
    platform("Saturn", &["saturn", "saturnjp"], &[], DISCS),
    platform("Dreamcast", &["dreamcast", "dc"], &["gdi", "cdi"], &["chd", "cue"]),
    platform("Master System", &["mastersystem", "mark3"], &[], &["sms"]),
    platform("Game Gear", &["gamegear"], &[], &["gg"]),
    platform("PC Engine", &["pcengine", "pcenginecd", "tg16", "tg-cd"], &["pce"], &["cue", "chd"]),
    platform("Neo Geo Pocket", &["ngp", "ngpc"], &["ngp"], &["ngc"]),
    platform("WonderSwan", &["wonderswan", "wonderswancolor"], &["wsc"], &["ws"]),
    platform("Atari 2600", &["atari2600"], &["a26"], &["bin"]),
    platform("Atari Lynx", &["atarilynx"], &["lnx"], &[]),
    platform("Arcade", &["arcade", "mame", "fbneo", "neogeo", "cps1", "cps2", "cps3"], &[], &["zip", "7z"]),
];

/// Folders of what comes with games and emulators, and isn't one.
const EXTRAS: [&str; 22] = [
    "patches",
    "patch",
    "updates",
    "update",
    "dlc",
    "addcont",
    "bios",
    "firmware",
    "emulators",
    "nand",
    "sdmc",
    "load",
    "saves",
    "states",
    "cheats",
    "shaders",
    "textures",
    "0-texture-packs",
    "screenshots",
    "sysdata",
    "config",
    "mods",
];

/// Whether a file is a game, or the one that names a game kept as a folder.
pub fn is_game(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else { return false };
    if folders(path).any(|f| EXTRAS.contains(&f.as_str())) || is_extra(name) {
        return false;
    }
    // A Vita or PS3 game is hundreds of files, with this in one place.
    let is_folder = name.eq_ignore_ascii_case("param.sfo");
    if is_folder {
        return folders(path).next().is_some_and(|f| f == "sce_sys" || f == "ps3_game");
    }
    by_place(path).is_some()
}

/// The only folder to look in, when a folder is a game itself. The rest of it is hundreds of
/// pictures, films and sounds that aren't anything apart from it.
pub fn is_named_in(folder: &str) -> bool {
    ["sce_sys", "ps3_game"].contains(&folder.to_lowercase().as_str())
}

/// The folders a file is in, the nearest first.
fn folders(path: &Path) -> impl Iterator<Item = String> {
    path.ancestors().skip(1).filter_map(|f| Some(f.file_name()?.to_str()?.to_lowercase()))
}

/// Which platform a file is for, by its ending and its folders.
fn by_place(path: &Path) -> Option<&'static Platform> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    let ext = ext.as_str();
    let nearest = || folders(path).find_map(|f| PLATFORMS.iter().find(|p| p.folders.contains(&f.as_str())));
    let own = PLATFORMS.iter().find(|p| p.own.contains(&ext));
    own.or_else(|| nearest().filter(|p| p.inside.contains(&ext)))
}

/// Whether a file's name says it's an update or something to buy for a game.
fn is_extra(name: &str) -> bool {
    let lower = name.to_lowercase();
    let said = ["(update)", "[update", "(dlc", "[dlc", "[bios]", "(patch)", "texture pack"];
    // Nintendo numbers a game so that it ends in 000 on Switch, and updates and add-ons otherwise.
    let number = brackets(name).into_iter().find(|b| b.len() == 16 && b.chars().all(|c| c.is_ascii_hexdigit()));
    let is_other = number.is_some_and(|n| match n.to_uppercase() {
        n if n.starts_with("01") => !n.ends_with("000"),
        n => n.starts_with("0004000E") || n.starts_with("0004008C"),
    });
    is_other || said.iter().any(|s| lower.contains(s))
}

/// What's between brackets in a name, of either kind.
fn brackets(name: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = name;
    while let Some(from) = rest.find(['(', '[']) {
        let Some(to) = rest[from..].find([')', ']']) else { break };
        out.push(rest[from + 1..from + to].trim().to_owned());
        rest = &rest[from + to + 1..];
    }
    out
}

pub fn read(path: &Path) -> Result<Metadata, Failure> {
    let mut out = Metadata::new();
    let place = by_place(path).map_or("", |p| p.name);
    if path.file_name().is_some_and(|n| n.eq_ignore_ascii_case("param.sfo")) {
        let bytes = std::fs::read(path).map_err(unreadable)?;
        let is_vita = folders(path).next().is_some_and(|f| f == "sce_sys");
        push(&mut out, id::PLATFORM, if is_vita { "PlayStation Vita" } else { "PlayStation 3" });
        sfo(&bytes, &mut out);
        let whole = path.parent().and_then(Path::parent).map_or(0, size_of);
        push(&mut out, WHOLE_SIZE, whole.to_string());
        return Ok(out);
    }
    let mut file = File::open(path).map_err(unreadable)?;
    let mut platform = place;
    match place {
        "Game Boy Advance" => {
            let code = text(&at(&mut file, 0xAC, 4));
            push(&mut out, id::REGION, code.chars().last().and_then(nintendo_region).unwrap_or_default());
            push(&mut out, id::SERIAL, code);
        }
        "Nintendo DS" => {
            let code = text(&at(&mut file, 0x0C, 4));
            push(&mut out, id::REGION, code.chars().last().and_then(nintendo_region).unwrap_or_default());
            push(&mut out, id::SERIAL, code);
            if let Some(banner) = banner(&mut file) {
                // Its last line is who published it.
                let said = utf16(&banner[0x340..0x440]);
                let lines: Vec<&str> = said.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
                if let [title @ .., publisher] = &lines[..]
                    && !title.is_empty()
                {
                    push(&mut out, OWN_TITLE, title.join("\n"));
                    push(&mut out, id::PUBLISHER, company(publisher));
                }
            }
        }
        "Nintendo 3DS" => {
            if let Some((code, icon)) = smdh(&mut file) {
                push(&mut out, id::REGION, code.chars().last().and_then(nintendo_region).unwrap_or_default());
                push(&mut out, id::SERIAL, code);
                // Japanese is first, and English after it.
                push(&mut out, OWN_TITLE, utf16(&icon[0x288..0x388]));
                push(&mut out, id::PUBLISHER, company(&utf16(&icon[0x388..0x408])));
            }
        }
        "GameCube" | "Wii" => {
            let start = at(&mut file, 0, 4);
            // Dolphin's own format keeps the disc's start in its header.
            let header =
                at(&mut file, if start.starts_with(b"RVZ") || start.starts_with(b"WIA") { 0x58 } else { 0 }, 0x60);
            let is = |at: usize, magic: [u8; 4]| header.get(at..at + 4) == Some(&magic[..]);
            // Whatever folder it's in.
            platform = match (is(0x18, [0x5D, 0x1C, 0x9E, 0xA3]), is(0x1C, [0xC2, 0x33, 0x9F, 0x3D])) {
                (true, _) => "Wii",
                (_, true) => "GameCube",
                _ => place,
            };
            if header.len() == 0x60 && platform != place || is(0x1C, [0xC2, 0x33, 0x9F, 0x3D]) || platform == "Wii" {
                let code = text(&header[..6]);
                push(&mut out, id::REGION, code.chars().nth(3).and_then(nintendo_region).unwrap_or_default());
                push(&mut out, id::SERIAL, code);
                push(&mut out, OWN_TITLE, text(&header[0x20..0x60]));
            }
        }
        "PlayStation Portable" => {
            if let Some(bytes) = on_disc(&mut file, &["PSP_GAME", "PARAM.SFO"]) {
                sfo(&bytes, &mut out);
            }
        }
        "PlayStation" | "PlayStation 2" => {
            // "BOOT2 = cdrom0:\SLUS_214.34;1"
            if let Some(boot) = on_disc(&mut file, &["SYSTEM.CNF"]).map(|b| String::from_utf8_lossy(&b).into_owned())
                && let Some(name) =
                    boot.split(['\\', '/', ':']).find(|p| p.len() > 10 && p[..4].is_ascii() && &p[4..5] == "_")
            {
                let code: String = name.chars().take(11).filter(char::is_ascii_alphanumeric).collect();
                push(&mut out, id::REGION, sony_region(&code).unwrap_or_default());
                push(&mut out, id::SERIAL, code);
            }
        }
        _ => {}
    }
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("cue")) {
        // It only names the files the disc is in: FILE "Vagrant Story.bin" BINARY
        let sheet = String::from_utf8_lossy(&at(&mut file, 0, 64 * 1024)).into_owned();
        let named = sheet.lines().filter_map(|l| l.trim().strip_prefix("FILE ")?.split('"').nth(1).map(str::to_owned));
        let sizes = named.filter_map(|name| std::fs::metadata(path.with_file_name(name)).ok()).map(|m| m.len());
        push(&mut out, WHOLE_SIZE, sizes.sum::<u64>().to_string());
    }
    push(&mut out, id::PLATFORM, platform);
    Ok(out)
}

fn unreadable(e: std::io::Error) -> Failure {
    Failure::File(e.to_string())
}

/// Some bytes of a file, fewer at its end.
fn at(file: &mut File, from: u64, count: usize) -> Vec<u8> {
    let mut out = Vec::new();
    if file.seek(SeekFrom::Start(from)).is_ok() {
        let _ = file.by_ref().take(count as u64).read_to_end(&mut out);
    }
    out
}

fn number(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?).into())
}

/// ASCII or UTF-8 that ends at a zero.
fn text(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    let text = String::from_utf8_lossy(&bytes[..end]);
    text.chars().filter(|c| !c.is_control() && *c != '\u{fffd}').collect::<String>().trim().to_owned()
}

fn utf16(bytes: &[u8]) -> String {
    let units = bytes.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).take_while(|u| *u != 0);
    char::decode_utf16(units).filter_map(Result::ok).collect::<String>().trim().to_owned()
}

fn spaced(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// "SQUARE  ENIX" is Square Enix, and "Atlus USA, Inc." Atlus USA.
fn company(name: &str) -> String {
    let name = spaced(name);
    let name = [", Inc.", " Inc.", ", Ltd.", " Co."].iter().find_map(|end| name.strip_suffix(end)).unwrap_or(&name);
    let is_loud = !name.chars().any(char::is_lowercase);
    // Short ones are written that way: SEGA, SNK.
    if is_loud && name.chars().count() > 4 { quiet(name) } else { name.to_owned() }
}

/// A DS game's icon and titles.
fn banner(file: &mut File) -> Option<Vec<u8>> {
    let from = number(&at(file, 0x68, 4), 0).filter(|n| *n > 0)?;
    Some(at(file, from, 0x440)).filter(|b| b.len() == 0x440)
}

/// A 3DS game's code, and its icon with its titles. Only a decrypted one has any to read.
fn smdh(file: &mut File) -> Option<(String, Vec<u8>)> {
    let head = at(file, 0x100, 0x30);
    let from = match head.get(..4)? {
        b"NCSD" => number(&head, 0x20)? * 0x200,
        b"NCCH" => 0,
        _ => return None,
    };
    let ncch = at(file, from + 0x100, 0x100);
    if ncch.get(..4)? != b"NCCH" || ncch.get(0x8F)? & 4 == 0 {
        return None;
    }
    let code = text(&ncch[0x50..0x60]).rsplit('-').next()?.to_owned();
    let files = from + number(&ncch, 0xA0)? * 0x200;
    let list = at(file, files, 0xA0);
    let entry = list.as_chunks::<16>().0.iter().find(|e| e.starts_with(b"icon"))?;
    let icon = at(file, files + 0x200 + number(entry, 8)?, 0x36C0);
    (icon.len() == 0x36C0 && icon.starts_with(b"SMDH")).then_some((code, icon))
}

/// What Sony's games say of themselves.
fn sfo(bytes: &[u8], out: &mut Metadata) {
    let get = |want: &str| -> Option<String> {
        let (keys, values, count) = (number(bytes, 8)?, number(bytes, 12)?, number(bytes, 16)?);
        for n in 0..count.min(200) as usize {
            let entry = bytes.get(20 + n * 16..36 + n * 16)?;
            let key = keys as usize + usize::from(u16::from_le_bytes([entry[0], entry[1]]));
            if text(bytes.get(key..)?) == want {
                let (length, from) = (number(entry, 4)? as usize, (values + number(entry, 12)?) as usize);
                let value = String::from_utf8_lossy(bytes.get(from..from + length)?).into_owned();
                return Some(value.trim_end_matches('\0').trim().to_owned());
            }
        }
        None
    };
    push(out, OWN_TITLE, get("TITLE").unwrap_or_default());
    let code = get("TITLE_ID").or_else(|| get("DISC_ID")).unwrap_or_default();
    push(out, id::REGION, sony_region(&code).unwrap_or_default());
    push(out, id::SERIAL, code);
}

/// A file on a disc, by the folders it's in (ISO 9660).
fn on_disc(file: &mut File, path: &[&str]) -> Option<Vec<u8>> {
    const SECTOR: u64 = 2048;
    let volume = at(file, 16 * SECTOR, 256);
    if volume.get(1..6)? != b"CD001" {
        return None;
    }
    let (mut from, mut size) = (number(&volume, 158)?, number(&volume, 166)?);
    for name in path {
        // A folder is a list of what's in it.
        let list = at(file, from * SECTOR, size.min(256 * 1024) as usize);
        let mut place = 0;
        let found = loop {
            let length = usize::from(*list.get(place)?);
            if length == 0 {
                // None goes over a sector's end.
                place = (place / SECTOR as usize + 1) * SECTOR as usize;
                continue;
            }
            let entry = list.get(place..place + length)?;
            let named = entry.get(33..33 + usize::from(*entry.get(32)?))?;
            if String::from_utf8_lossy(named).split(';').next()?.eq_ignore_ascii_case(name) {
                break entry;
            }
            place += length;
        };
        (from, size) = (number(found, 2)?, number(found, 10)?);
    }
    Some(at(file, from * SECTOR, size.min(4 * 1024 * 1024) as usize))
}

fn size_of(folder: &Path) -> u64 {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let sizes = entries.map(|e| match e.file_type() {
        Ok(kind) if kind.is_dir() => size_of(&e.path()),
        Ok(kind) if kind.is_file() => e.metadata().map_or(0, |m| m.len()),
        _ => 0,
    });
    sizes.sum()
}

/// A Nintendo code's letter for where it was sold.
fn nintendo_region(letter: char) -> Option<&'static str> {
    Some(match letter {
        'E' => "USA",
        'P' | 'X' | 'Y' | 'Z' => "Europe",
        'J' => "Japan",
        'D' => "Germany",
        'F' => "France",
        'S' => "Spain",
        'I' => "Italy",
        'K' => "Korea",
        'U' => "Australia",
        'A' | 'O' | 'W' => "World",
        _ => return None,
    })
}

/// The same for Sony's: SLUS, SCES, ULJM, PCSB.
fn sony_region(code: &str) -> Option<&'static str> {
    let letter = |n: usize| code.chars().nth(n);
    Some(match (code.starts_with("PCS"), letter(2)?, letter(3)?) {
        (true, _, 'A' | 'E') => "USA",
        (true, _, 'B' | 'F') => "Europe",
        (true, _, 'C' | 'G') => "Japan",
        (true, _, 'D' | 'H') => "Asia",
        (false, 'U', _) => "USA",
        (false, 'E', _) => "Europe",
        (false, 'P' | 'J', _) => "Japan",
        (false, 'K', _) => "Korea",
        (false, 'A', _) => "Asia",
        _ => return None,
    })
}

/// What a game's file and its name say together.
pub fn describe(path: &Path, mut said: Metadata) -> (Metadata, Metadata) {
    let own = said.remove(OWN_TITLE).and_then(|mut t| t.pop()).unwrap_or_default();
    let is_folder = path.file_name().is_some_and(|n| n.eq_ignore_ascii_case("param.sfo"));
    let named: PathBuf = match is_folder {
        // "Disgaea 4 [PCSB00455] [EUR]/app/PCSB00455/sce_sys/param.sfo"
        true => {
            let is_place = |f: &&Path| {
                let name = f.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
                let is_code = name.len() == 9 && name[4..].chars().all(|c| c.is_ascii_digit());
                !is_code && !["sce_sys", "ps3_game", "app", "game", ""].contains(&name.as_str())
            };
            path.ancestors().skip(1).find(is_place).map(Path::to_path_buf).unwrap_or_default()
        }
        false => path.with_extension(""),
    };
    let mut name = guess(&named.file_name().unwrap_or_default().to_string_lossy());
    let titled = name.get(id::TITLE).and_then(|t| t.first()).cloned().unwrap_or_default();
    // Its lines are parts of the title, with a colon where the name has one.
    let joint = if titled.contains(": ") { ": " } else { " " };
    let own =
        own.lines().map(str::trim).filter(|l| !l.is_empty()).fold(String::new(), |title, line| match title.as_str() {
            "" => line.to_owned(),
            before if before.ends_with(':') => format!("{title} {line}"),
            _ => format!("{title}{joint}{line}"),
        });
    let own = spaced(&own.replace(['™', '®'], ""));
    let is_loud = |t: &str| !t.chars().any(char::is_lowercase);
    // Of two that say the same, the one that shouts less.
    let capitals = |t: &str| t.chars().filter(|c| c.is_uppercase()).count();
    let words = |t: &str| t.split_whitespace().count();
    let is_same = letters(&own) == letters(&titled) && words(&own) == words(&titled);
    let is_same = is_same && capitals(&own) <= capitals(&titled);
    let title = if titled.is_empty() || is_same || (is_folder && !is_loud(&own)) {
        own.clone()
    } else {
        accented(&titled, &own)
    };
    let title = if is_loud(&title) && title.contains(' ') { quiet(&title) } else { title };
    if title == titled {
        said.remove(id::TITLE);
    } else {
        said.insert(id::TITLE.into(), vec![title]);
    }
    if !said.contains_key(id::PLATFORM)
        && let Some(platform) = by_place(path)
    {
        push(&mut name, id::PLATFORM, platform.name);
    }
    (said, name)
}

/// "Pokemon" is "Pokémon" if that's how the game has it.
fn accented(title: &str, own: &str) -> String {
    let plain =
        |w: &str| w.chars().map(|c| if "éèêë".contains(c) { 'e' } else { c }).collect::<String>().to_lowercase();
    let known: Vec<&str> = own.split_whitespace().filter(|w| !w.is_ascii()).chain(["Pokémon"]).collect();
    let word = |w: &str| {
        let bare = w.trim_end_matches(':');
        known.iter().find(|k| plain(k) == plain(bare)).map_or(w.to_owned(), |k| w.replace(bare, k))
    };
    let title = title.split(' ').map(word).collect::<Vec<_>>().join(" ");
    // Dumps are named "Pokemon - Emerald Version", which it isn't called.
    title.replacen("Pokémon: ", "Pokémon ", 1)
}

/// A title in capitals as it'd be written.
fn quiet(title: &str) -> String {
    let small = ["of", "the", "a", "an", "and", "in", "on", "to", "for", "at", "by"];
    let mut after_colon = true;
    let words = title.split(' ').map(|word| {
        let lower = word.to_lowercase();
        let is_numeral = !word.is_empty() && word.chars().all(|c| "IVX".contains(c));
        let starts = std::mem::replace(&mut after_colon, word.ends_with(':'));
        if is_numeral || word.chars().any(|c| c.is_ascii_digit()) {
            return word.to_owned();
        }
        if small.contains(&lower.as_str()) && !starts {
            return lower;
        }
        let mut chars = lower.chars();
        chars.next().map(|c| c.to_uppercase().chain(chars).collect::<String>()).unwrap_or_default()
    });
    words.collect::<Vec<_>>().join(" ")
}

/// What a game's file is called: "Last Story, The (Europe) (En,Fr,De) (Rev 1) [SLSP01]".
fn guess(stem: &str) -> Metadata {
    let mut out = Metadata::new();
    // Some have dashes or underscores for spaces.
    let stem = if stem.trim().contains(' ') { stem.replace('_', " ") } else { stem.replace(['_', '-'], " ") };
    for aside in brackets(&stem) {
        let regions = aside.split([',', '/']).map(str::trim).filter_map(|r| {
            Some(match r.to_lowercase().as_str() {
                "usa" | "us" | "u" => "USA",
                "europe" | "eur" | "e" => "Europe",
                "japan" | "jpn" | "jp" | "j" => "Japan",
                "world" | "w" => "World",
                "asia" | "asa" => "Asia",
                "korea" | "kor" => "Korea",
                "australia" | "aus" => "Australia",
                "france" => "France",
                "germany" => "Germany",
                "spain" => "Spain",
                "italy" => "Italy",
                _ => return None,
            })
        });
        regions.for_each(|r| push(&mut out, id::REGION, r));
        // "En,Fr,De". One alone could be anything.
        let codes: Vec<&str> = aside.split(',').map(str::trim).collect();
        if codes.len() > 1 && codes.iter().all(|c| c.len() == 2 && c.is_ascii()) {
            codes
                .into_iter()
                .for_each(|c| push(&mut out, id::LANGUAGE, language::name(&c.to_lowercase()).unwrap_or_default()));
        } else if is_version(&aside) {
            push(&mut out, id::VERSION, aside.trim_start_matches(['v', 'V']));
        }
    }
    let title = stem.split(['(', '[']).next().unwrap_or_default();
    // "1636 - Pokemon Fire Red": releases used to be numbered.
    let title = title
        .split_once(" - ")
        .filter(|(n, _)| n.len() == 4 && n.chars().all(|c| c.is_ascii_digit()))
        .map_or(title, |(_, t)| t);
    let mut words: Vec<&str> = title.split_whitespace().collect();
    if words.len() > 1 && words.last().is_some_and(|w| w.starts_with(['v', 'V']) && is_version(w)) {
        push(&mut out, id::VERSION, words.pop().unwrap_or_default().trim_start_matches(['v', 'V']));
    }
    let title = words.join(" ");
    let mut parts: Vec<String> = title
        .splitn(2, " - ")
        .map(|part| {
            // "Last Story, The"
            let article = ["The", "A", "An"].iter().find_map(|a| Some((part.strip_suffix(a)?.strip_suffix(", ")?, *a)));
            article.map_or(part.to_owned(), |(rest, article)| format!("{article} {rest}"))
        })
        .collect();
    let is_typed = title.chars().any(char::is_uppercase);
    if !is_typed {
        parts = parts.iter().map(|p| quiet(&p.to_uppercase())).collect();
    }
    push(&mut out, id::TITLE, parts.join(": "));
    out
}

/// "Rev 1", "v1.22". The numbers stores give, v0 and v65536, say nothing.
fn is_version(aside: &str) -> bool {
    let lower = aside.to_lowercase();
    let is_number =
        |n: &str| n.contains('.') && n.split('.').all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()));
    lower.strip_prefix("rev ").is_some_and(|n| !n.is_empty()) || lower.strip_prefix('v').is_some_and(is_number)
}

/// The names of one game in all its copies. Fan-made changes to a cartridge keep its code, so there
/// only the title tells them apart.
pub fn identity(said: &Metadata, name: &Metadata) -> Vec<String> {
    let first = |id: &str| said.get(id).or_else(|| name.get(id)).and_then(|v| v.first()).map(|v| letters(v));
    let (Some(platform), Some(title)) = (first(id::PLATFORM), first(id::TITLE).filter(|t| !t.is_empty())) else {
        return Vec::new();
    };
    let is_cartridge = platform.starts_with("gameboy") || platform == "nintendods";
    let code = first(id::SERIAL).filter(|_| !is_cartridge).map(|code| format!("game-id:{platform}|{code}"));
    code.into_iter().chain([format!("game:{platform}|{title}")]).collect()
}

/// Its icon. A DS game's is 32 pixels wide, so they're made larger here, where the pixels can be
/// kept square.
pub fn icon(path: &Path) -> Option<DynamicImage> {
    let larger = |icon: RgbaImage, by: u32| {
        let (w, h) = icon.dimensions();
        DynamicImage::ImageRgba8(icon).resize_exact(w * by, h * by, FilterType::Nearest)
    };
    if path.file_name()?.eq_ignore_ascii_case("param.sfo") {
        return image::load_from_memory(&std::fs::read(path.with_file_name("icon0.png")).ok()?).ok();
    }
    let mut file = File::open(path).ok()?;
    match by_place(path)?.name {
        "Nintendo DS" => Some(larger(ds_icon(&banner(&mut file)?), 12)),
        "Nintendo 3DS" => Some(larger(threeds_icon(&smdh(&mut file)?.1[0x24C0..]), 8)),
        "PlayStation Portable" => {
            let icon = image::load_from_memory(&on_disc(&mut file, &["PSP_GAME", "ICON0.PNG"])?).ok()?;
            Some(icon.resize_exact(icon.width() * 3, icon.height() * 3, FilterType::CatmullRom))
        }
        _ => None,
    }
}

/// 32 by 32 pixels of 16 colours, in tiles of 8 by 8.
fn ds_icon(banner: &[u8]) -> RgbaImage {
    let (pixels, colours) = (&banner[0x20..0x220], &banner[0x220..0x240]);
    RgbaImage::from_fn(32, 32, |x, y| {
        let tile = y / 8 * 4 + x / 8;
        let at = (tile * 64 + y % 8 * 8 + x % 8) as usize;
        let colour = usize::from(pixels[at / 2] >> (at % 2 * 4) & 0xF);
        let packed = u16::from_le_bytes([colours[colour * 2], colours[colour * 2 + 1]]);
        let part = |n: u16| ((packed >> (n * 5) & 0x1F) as u8) << 3 | (packed >> (n * 5 + 2) & 7) as u8;
        // The first colour is see-through.
        Rgba([part(0), part(1), part(2), if colour == 0 { 0 } else { 255 }])
    })
}

/// 48 by 48 pixels, in tiles of 8 by 8 whose pixels zigzag.
fn threeds_icon(pixels: &[u8]) -> RgbaImage {
    RgbaImage::from_fn(48, 48, |x, y| {
        let spread = |n: u32| (n & 1) | (n & 2) << 1 | (n & 4) << 2;
        let at = ((y / 8 * 6 + x / 8) * 64 + (spread(x % 8) | spread(y % 8) << 1)) as usize * 2;
        let packed = u16::from_le_bytes([pixels[at], pixels[at + 1]]);
        let (r, g, b) = (packed >> 11, packed >> 5 & 0x3F, packed & 0x1F);
        Rgba([(r << 3 | r >> 2) as u8, (g << 2 | g >> 4) as u8, (b << 3 | b >> 2) as u8, 255])
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn games_are_told_from_what_comes_with_them() {
        for (path, is) in [
            ("ROMs/gba/Drill Dozer.gba", true),
            ("anywhere/Drill Dozer.gba", true),
            ("ROMs/gc/Animal Crossing (USA).iso", true),
            ("Downloads/archlinux.iso", false),
            ("ROMs/psx/Final Fantasy VII (Disc 1).cue", true),
            ("ROMs/psx/Final Fantasy VII (Disc 1).bin", false),
            ("ROMs/genesis/Sonic.md", true),
            ("notes/README.md", false),
            ("ROMs/bios/gba_bios.gba", false),
            ("ROMs/n3ds/patches/Pokemon X (Update).cia", false),
            ("ROMs/switch/Mario Kart 8 Deluxe [0100152000022000][USA][v0].xci", true),
            ("ROMs/switch/Mario Kart 8 Deluxe [0100152000022800][v1376256][US].nsp", false),
            ("ROMs/nds/Pokemon - Platinum Version (USA).zip", false),
            ("ROMs/mame/pacman.zip", true),
            ("ROMs/psvita/Demon Gaze/app/PCSB00460/sce_sys/param.sfo", true),
            ("ROMs/psvita/Demon Gaze/patch/PCSB00460/sce_sys/param.sfo", false),
        ] {
            assert_eq!(is_game(Path::new(path)), is, "{path}");
        }
    }

    #[test]
    fn names_are_read_as_dumps_are_named() {
        for (name, title, region, version) in [
            ("Last Story, The (axekin.com)", "The Last Story", "", ""),
            (
                "Wizard of Oz, The - Beyond the Yellow Brick Road (USA)",
                "The Wizard of Oz: Beyond the Yellow Brick Road",
                "USA",
                "",
            ),
            ("1636 - Pokemon Fire Red (U)(Squirrels)", "Pokemon Fire Red", "USA", ""),
            ("Pokemon - Emerald Version (USA, Europe)", "Pokemon: Emerald Version", "USA+Europe", ""),
            ("Pokemon Omega Ruby   (Rev 2) (axekin.com)", "Pokemon Omega Ruby", "", "Rev 2"),
            ("Pokemon Lazarus v2.0", "Pokemon Lazarus", "", "2.0"),
            ("ultra-violet-v1.22", "Ultra Violet", "", "1.22"),
            ("The_World_Ends_With_You_(U)_(UNDUB)", "The World Ends With You", "USA", ""),
            (
                "Shaman King - Legacy of the Spirits - Soaring Hawk",
                "Shaman King: Legacy of the Spirits - Soaring Hawk",
                "",
                "",
            ),
            ("Super Mario Odyssey[0100000000010000][V0](axekin.fr)", "Super Mario Odyssey", "", ""),
        ] {
            let said = guess(name);
            let get = |id: &str| said.get(id).map(|v| v.join("+")).unwrap_or_default();
            assert_eq!(
                (get(id::TITLE).as_str(), get(id::REGION).as_str(), get(id::VERSION).as_str()),
                (title, region, version),
                "{name}"
            );
        }
        assert_eq!(guess("A (En,Fr,De)")[id::LANGUAGE], ["English", "French", "German"]);
    }

    #[test]
    fn a_title_takes_its_spelling_from_the_game() {
        let title = |path: &str, own: &str| {
            let said = Metadata::from([(OWN_TITLE.into(), vec![own.to_owned()])]);
            let (said, name) = describe(Path::new(path), said);
            said.get(id::TITLE).or(name.get(id::TITLE)).unwrap()[0].clone()
        };
        assert_eq!(title("nds/Pokemon - HeartGold Version.nds", "Pokémon HeartGold"), "Pokémon HeartGold Version");
        assert_eq!(
            title("nds/Dragon Quest V - Hand of the Heavenly Bride.nds", "DRAGON QUEST V\nHand"),
            "Dragon Quest V: Hand of the Heavenly Bride"
        );
        let vita = "psvita/Disgaea 4 [PCSB00455] [EUR]/app/PCSB00455/sce_sys/param.sfo";
        assert_eq!(title(vita, "Disgaea 4: A Promise Revisited"), "Disgaea 4: A Promise Revisited");
        let loud = "psvita/THE LEGEND OF HEROES - TRAILS OF COLD STEEL [X]/app/PCSE00786/sce_sys/param.sfo";
        assert_eq!(
            title(loud, "THE LEGEND OF HEROES: TRAILS OF COLD STEEL"),
            "The Legend of Heroes: Trails of Cold Steel"
        );
        let long = "psvita/Dungeon Travelers 2 [EUR]/app/PCSB00813/sce_sys/param.sfo";
        assert_eq!(title(long, "Dungeon Travelers 2:\nThe Royal Library"), "Dungeon Travelers 2: The Royal Library");
        assert_eq!(
            title("psp/DISGAEA Afternoon of Darkness.iso", "Disgaea™: Afternoon of Darkness"),
            "Disgaea: Afternoon of Darkness"
        );
        assert_eq!(title("gc/Animal Crossing (USA).iso", "AnimalCrossing"), "Animal Crossing");
        assert_eq!(["SQUARE  ENIX", "Atlus USA, Inc.", "SEGA"].map(company), ["Square Enix", "Atlus USA", "SEGA"]);
        assert_eq!(title("psvita/PCSB00460/app/PCSB00460/sce_sys/param.sfo", "Demon Gaze"), "Demon Gaze");
    }

    #[test]
    fn a_cartridge_is_read() {
        let folder = std::env::temp_dir().join(format!("veta-game-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("Nostalgia (USA).nds");
        let mut rom = vec![0u8; 0x1000];
        rom[0x0C..0x10].copy_from_slice(b"CJKE");
        rom[0x68..0x6C].copy_from_slice(&0x200u32.to_le_bytes());
        // One red pixel at the top left.
        rom[0x220] = 1;
        rom[0x200 + 0x222..0x200 + 0x224].copy_from_slice(&0x001Fu16.to_le_bytes());
        let words: Vec<u8> = "Nostalgia\nIgnition  Entertainment".encode_utf16().flat_map(u16::to_le_bytes).collect();
        rom[0x540..0x540 + words.len()].copy_from_slice(&words);
        std::fs::write(&path, rom).unwrap();
        let said = read(&path).unwrap();
        let get = |id: &str| said.get(id).map(|v| v.join("+")).unwrap_or_default();
        assert_eq!(
            (get(id::PLATFORM), get(id::SERIAL), get(id::REGION)),
            ("Nintendo DS".into(), "CJKE".into(), "USA".into())
        );
        assert_eq!(get(id::PUBLISHER), "Ignition Entertainment");
        let icon = icon(&path).unwrap().into_rgba8();
        assert_eq!(
            (icon.dimensions(), icon.get_pixel(0, 0).0, icon.get_pixel(12, 0).0[3]),
            ((384, 384), [255, 0, 0, 255], 0)
        );
        std::fs::remove_dir_all(folder).unwrap();
    }
}
