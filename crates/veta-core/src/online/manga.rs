//! MangaUpdates (<https://api.mangaupdates.com>), for manga, manhwa and manhua. It needs no key. It
//! asks to be credited, for some time between requests, and for answers to be kept.

use std::time::Duration;

use serde_json::{Value as Json, json};

use super::host::Host;
use super::matching::{Alike, Evidence, Says, alike, compare_titles, item_titles, key, same_person, sure, unsure};
use super::tmdb::text;
use super::{Answer, Credit, Film, Lookup, Role, Trouble, Work};

const API: &str = "https://api.mangaupdates.com/v1";
const PICTURES: &str = "https://cdn.mangaupdates.com/image/";
/// It gives no number, only asks for "reasonable spacing".
const PACE: Duration = Duration::from_millis(1000);
/// How many series are looked at closely for one item. Each takes a request.
const CANDIDATES: usize = 4;
const OFFERED: usize = 8;

pub struct MangaUpdates {
    host: Host,
    api: String,
    pictures: String,
}

/// A series in a search's results.
struct Hit {
    id: u64,
    /// The name that was found, and the one the series goes by.
    names: [String; 2],
    votes: u64,
}

impl Default for MangaUpdates {
    fn default() -> MangaUpdates {
        MangaUpdates { host: Host::new("MangaUpdates", PACE), api: API.into(), pictures: PICTURES.into() }
    }
}

impl MangaUpdates {
    /// One at another address, for a stand-in in tests.
    pub fn at(address: &str) -> MangaUpdates {
        let host = Host::new("MangaUpdates", Duration::ZERO);
        MangaUpdates { host, api: address.to_owned(), pictures: format!("{address}/image/") }
    }

    /// Series by any of their names, the likeliest first.
    fn search(&self, title: &str, adult: bool) -> Result<Vec<Hit>, Trouble> {
        let mut asked = json!({
            "search": title,
            "stype": "title",
            "perpage": 25,
            // Left out: these are named after the series they're about.
            "filter_types": ["Novel", "Doujinshi", "Artbook", "Drama CD"],
        });
        if !adult {
            asked["exclude_genre"] = json!(["Adult", "Hentai"]);
        }
        let (url, body) = (format!("{}/series/search", self.api), asked.to_string());
        let send = |a: &ureq::Agent| a.post(&url).header("Content-Type", "application/json").send(body.as_str());
        let Some(answer) = self.host.ask(send)? else { return Ok(Vec::new()) };
        let read = |hit: &Json| {
            let record = &hit["record"];
            let names = [&hit["hit_title"], &record["title"]].map(|n| text(n).unwrap_or_default());
            Some(Hit { id: record["series_id"].as_u64()?, names, votes: record["rating_votes"].as_u64().unwrap_or(0) })
        };
        Ok(answer["results"].as_array().into_iter().flatten().filter_map(read).collect())
    }

    /// A series, and every name it goes by.
    fn series(&self, id: u64) -> Result<Option<(Film, Vec<String>)>, Trouble> {
        let url = format!("{}/series/{id}", self.api);
        Ok(self.host.ask(|a| a.get(&url).call())?.as_ref().and_then(series))
    }

    /// Series to choose from for what a person typed: a name, or a link to the page of one.
    pub(super) fn find(&self, typed: &str) -> Result<Vec<Film>, Trouble> {
        let ids = match linked(typed) {
            Some(id) => vec![id],
            None => {
                let mut hits = self.search(typed.trim(), false)?;
                if hits.is_empty() {
                    hits = self.search(typed.trim(), true)?;
                }
                hits.into_iter().map(|hit| hit.id).take(OFFERED).collect()
            }
        };
        let mut found = Vec::new();
        for id in ids {
            found.extend(self.series(id)?.map(|(series, _)| series));
        }
        Ok(found)
    }

    /// A picture by its whole address, which has to be one of theirs.
    pub(super) fn picture(&self, url: &str) -> Result<Option<Vec<u8>>, Trouble> {
        if url.starts_with(&self.pictures) { self.host.picture(url) } else { Ok(None) }
    }
}

/// The series a link leads to. Their addresses have the number in base 36.
fn linked(typed: &str) -> Option<u64> {
    let (_, rest) = typed.split_once("mangaupdates.com/series/")?;
    u64::from_str_radix(rest.split(['/', '?', '#']).next()?, 36).ok()
}

fn series(json: &Json) -> Option<(Film, Vec<String>)> {
    let title = text(&json["title"])?;
    let list = |list: &Json, key: &str| -> Vec<String> {
        list.as_array().into_iter().flatten().filter_map(|v| text(&v[key])).collect()
    };
    let others = list(&json["associated"], "title");
    let origin = json["type"].as_str().unwrap_or_default();
    // Its country, and whether people there are named given name first in English.
    let (country, given_first) = match origin {
        "Manga" => (Some("Japan"), true),
        "Manhwa" => (Some("South Korea"), false),
        "Manhua" => (Some("China"), false),
        "Thai" => (Some("Thailand"), true),
        "Vietnamese" => (Some("Vietnam"), false),
        "Indonesian" => (Some("Indonesia"), true),
        "Filipino" => (Some("Philippines"), true),
        "Malaysian" => (Some("Malaysia"), true),
        "French" => (Some("France"), true),
        "Spanish" => (Some("Spain"), true),
        "German" => (Some("Germany"), true),
        "Russian" => (Some("Russia"), true),
        _ => (None, true),
    };
    let native = others.iter().find(|t| is_native(t, origin));
    let credit = |a: &Json| {
        let role = if a["type"] == "Artist" { Role::Artist } else { Role::Author };
        let name = person(&text(&a["name"])?, given_first);
        Some(Credit { person: a["author_id"].as_u64().unwrap_or(0), name, role, character: None, picture: None })
    };
    let original = |p: &&Json| p["type"] == "Original";
    let publishers = json["publishers"].as_array().into_iter().flatten().filter(original);
    let status = json["status"].as_str().unwrap_or_default();
    let found = Film {
        id: json["series_id"].as_u64()?,
        work: Work::Comic,
        original_title: native.unwrap_or(&title).clone(),
        released: text(&json["year"]).filter(|y| y.len() == 4 && y.bytes().all(|b| b.is_ascii_digit())),
        overview: described(json["description"].as_str().unwrap_or_default()),
        genres: list(&json["genres"], "genre"),
        countries: country.map(str::to_owned).into_iter().collect(),
        studios: publishers.filter_map(|p| text(&p["publisher_name"])).take(1).collect(),
        poster: text(&json["image"]["url"]["original"]),
        page: text(&json["url"]),
        credits: json["authors"].as_array().into_iter().flatten().filter_map(credit).collect(),
        volumes: volumes(status),
        title: title.clone(),
        ..Film::default()
    };
    let mut titles = vec![title];
    titles.extend(others);
    // "Onmyouji (OKANO Reiko)" is told from others by who made it.
    let bare = titles.iter().filter_map(|t| Some(t.strip_suffix(')')?.rsplit_once(" (")?.0.to_owned()));
    titles.extend(bare.collect::<Vec<_>>());
    Some((found, titles))
}

/// Whether a title is in its country's own script. Chinese characters alone could be a
/// translation of a Japanese one, but they come after it.
fn is_native(title: &str, origin: &str) -> bool {
    let is_kana = |c: char| ('\u{3040}'..='\u{30ff}').contains(&c);
    let is_hangul = |c: char| ('\u{ac00}'..='\u{d7af}').contains(&c);
    let is_han = |c: char| ('\u{4e00}'..='\u{9fff}').contains(&c);
    match origin {
        "Manga" => title.chars().any(|c| is_kana(c) || is_han(c)) && !title.chars().any(is_hangul),
        "Manhwa" => title.chars().any(is_hangul),
        "Manhua" => title.chars().any(is_han) && !title.chars().any(is_kana),
        _ => false,
    }
}

/// "URASAWA Naoki" has the family name in capitals: "Naoki Urasawa".
fn person(name: &str, given_first: bool) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    let is_family = |w: &&&str| w.chars().count() > 1 && !w.chars().any(char::is_lowercase);
    let family = words.iter().take_while(is_family).count();
    if family == 0 || family == words.len() {
        return name.to_owned();
    }
    let lower = |w: &&str| {
        let mut chars = w.chars();
        chars.next().map(|c| c.to_string() + &chars.as_str().to_lowercase()).unwrap_or_default()
    };
    let family_name = words[..family].iter().map(lower).collect::<Vec<_>>().join(" ");
    let given = words[family..].join(" ");
    if given_first { format!("{given} {family_name}") } else { format!("{family_name} {given}") }
}

/// How many volumes there are: "22 Volumes (2000 - Complete)", "28 Tankoubon Volumes".
fn volumes(status: &str) -> Option<u32> {
    let words: Vec<&str> = status.split_whitespace().collect();
    let at = words.iter().position(|w| w.to_lowercase().starts_with("volume"))?;
    words[..at].iter().rev().take(2).find_map(|w| w.parse().ok())
}

/// A description without its links to shops and its Markdown.
fn described(text: &str) -> String {
    // "##### Note:" is a heading, and "####" a gap.
    let lines = text.lines().map(|l| l.trim().trim_start_matches(['#', ' ']));
    let lines = lines.filter(|l| !l.contains("](http") && !l.contains("://"));
    let text = lines.collect::<Vec<_>>().join("\n").replace("**", "").replace("<br>", "\n");
    let mut out = String::new();
    for paragraph in text.split("\n\n").map(str::trim).filter(|p| !p.is_empty()) {
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        out.push_str(paragraph);
    }
    // "From Viz:" on a line of its own only says whose words these are.
    match out.split_once('\n') {
        Some((whose, rest)) if whose.starts_with("From ") && whose.ends_with(':') && whose.len() < 40 => {
            format!("{whose} {}", rest.trim_start())
        }
        _ => out,
    }
}

/// Looks up which series a comic is.
pub(super) fn look_up(manga: &MangaUpdates, item: &Lookup) -> Result<Answer, Trouble> {
    if let Some((series, _)) = item.known.map_or(Ok(None), |id| manga.series(id))? {
        return Ok(Answer::Sure(Box::new(series)));
    }
    let titles: Vec<String> = item_titles(&item.title).into_iter().map(|t| key(&t.text)).collect();
    let mut found = Vec::new();
    for adult in [false, true] {
        let mut hits: Vec<(Alike, u64, u64)> = Vec::new();
        for hit in manga.search(&item.title, adult)? {
            let likeness = |name: &String| titles.iter().map(|t| alike(t, &key(name))).max();
            let best = hit.names.iter().filter_map(likeness).max().unwrap_or(Alike::Different);
            if best > Alike::Different {
                hits.push((best, hit.votes, hit.id));
            }
        }
        // Of several by the name, the one more people have read first.
        hits.sort_by_key(|(alike, votes, _)| std::cmp::Reverse((*alike, *votes)));
        for (_, _, id) in hits.into_iter().take(CANDIDATES) {
            if let Some((series, titles)) = manga.series(id)? {
                found.push((compare(item, &series, &titles), series));
            }
        }
        if let Some(at) = sure(&found, is_sure) {
            return Ok(Answer::Sure(Box::new(found.swap_remove(at).1)));
        }
        if !found.is_empty() {
            break;
        }
    }
    Ok(unsure(found, is_possible))
}

/// One that's only like it, and from another time or by someone else, is no question to ask.
fn is_possible(evidence: Evidence) -> bool {
    let Evidence { title, director, year, length } = evidence;
    title >= Alike::Same || (title == Alike::Close && [director, year, length].iter().all(|s| *s > Says::No))
}

fn is_sure(evidence: Evidence) -> bool {
    let Evidence { title, director, year, length } = evidence;
    title >= Alike::Same && director > Says::No && year > Says::No && length > Says::No
}

fn compare(item: &Lookup, series: &Film, titles: &[String]) -> Evidence {
    let year = match (item.year, series.year()) {
        (Some(ours), Some(theirs)) if ours.abs_diff(theirs) <= 1 => Says::Yes,
        // A volume comes out before its series does only when it's another series.
        (Some(ours), Some(theirs)) if ours < theirs => Says::No,
        // Later is when that volume or translation came out.
        _ => Says::Nothing,
    };
    let length = match (item.last_volume, series.volumes) {
        (Some(ours), Some(all)) if ours > all => Says::No,
        // Someone who has all of a long one has this one.
        (Some(ours), Some(all)) if ours == all && all > 2 => Says::Yes,
        (Some(_), Some(_)) => Says::Nearly,
        _ => Says::Nothing,
    };
    let people = || series.credits.iter().map(|c| c.name.as_str());
    let director = match item.directors.is_empty() || series.credits.is_empty() {
        true => Says::Nothing,
        false if people().any(|p| item.directors.iter().any(|ours| same_person(ours, p))) => Says::Yes,
        false => Says::No,
    };
    Evidence { title: compare_titles(&item.title, titles, &[]), director, year, length }
}

#[cfg(test)]
mod tests {
    use super::super::Titles;
    use super::super::tmdb::tests::Server;
    use super::*;
    use crate::item::ItemId;
    use crate::property::{ItemType, id};

    fn comic(title: &str, year: Option<u32>, last_volume: Option<u32>) -> Lookup {
        Lookup {
            title: title.into(),
            year,
            last_volume,
            directors: vec![],
            ..Lookup::empty(ItemId::new(), ItemType::Comic)
        }
    }

    fn series_json(id: u64, title: &str, year: &str, status: &str) -> String {
        json!({
            "series_id": id, "title": title, "year": year, "type": "Manga", "status": status,
            "url": "https://www.mangaupdates.com/series/njeqwry/x",
            "associated": [{ "title": "20th Century Boys" }, { "title": "20세기 소년" }, { "title": "20世紀少年" }],
            "authors": [
                { "name": "URASAWA Naoki", "type": "Author", "author_id": 5 },
                { "name": "URASAWA Naoki", "type": "Artist", "author_id": 5 },
            ],
            "publishers": [{ "publisher_name": "Viz", "type": "English" }, { "publisher_name": "Shogakukan", "type": "Original" }],
            "genres": [{ "genre": "Mystery" }],
            "image": { "url": { "original": "https://cdn.mangaupdates.com/image/i1.jpg" } },
            "description": "From Viz:  \nHumanity, saved.\n\n**Official:**  [Shop](https://shop.example)  \n\n#####  \n\n##### #### Again, **saved**.",
        })
        .to_string()
    }

    #[test]
    fn a_series_becomes_a_comics_values_and_keeps_its_own_title() {
        let json =
            series_json(9, "20 Seiki Shounen", "1999", "22 Volumes (2000 - Complete)  \n11 Kanzenban (Complete)");
        let (series, titles) = series(&serde_json::from_str(&json).unwrap()).unwrap();
        assert!(titles.iter().any(|t| t == "20th Century Boys"));
        assert_eq!((series.volumes, series.original_title.as_str()), (Some(22), "20世紀少年"));
        let meta = series.metadata(Titles::English);
        let get = |id: &str| meta.get(id).map(|v| v.join("+")).unwrap_or_default();
        assert_eq!((get(id::TITLE), get(id::ORIGINAL_TITLE)), (String::new(), "20世紀少年".into()));
        assert_eq!((get(id::AUTHOR), get(id::ARTIST)), ("Naoki Urasawa".into(), "Naoki Urasawa".into()));
        assert_eq!(
            (get(id::PUBLISHER), get(id::COUNTRY), get(id::YEAR)),
            ("Shogakukan".into(), "Japan".into(), "1999".into())
        );
        assert_eq!(get(id::DESCRIPTION), "From Viz: Humanity, saved.\n\nAgain, saved.");
        assert_eq!(series.metadata(Titles::Original).get(id::TITLE).unwrap(), &["20世紀少年"]);
        assert_eq!(series.url(), "https://www.mangaupdates.com/series/njeqwry/x");
    }

    #[test]
    fn names_and_counts_are_read_as_they_are_written() {
        for (written, given_first, name) in [
            ("URASAWA Naoki", true, "Naoki Urasawa"),
            ("KI Soryeong", false, "Ki Soryeong"),
            ("CLAMP", true, "CLAMP"),
            ("Chugong", false, "Chugong"),
            ("Studio Gaga", true, "Studio Gaga"),
        ] {
            assert_eq!(person(written, given_first), name);
        }
        for (status, count) in [
            ("18 Volumes (Complete)  \n9 Volumes (Kanzenban, Complete)", Some(18)),
            ("28 Tankoubon Volumes (Complete)", Some(28)),
            ("200 Chapters + Prologue (Complete)  \n15 Volumes (Complete)", Some(15)),
            ("43 Volumes (Ongoing)\n\n*[MORI Kouji](https://x) took over", Some(43)),
            ("Oneshot", None),
        ] {
            assert_eq!(volumes(status), count, "{status}");
        }
        assert_eq!(linked("https://www.mangaupdates.com/series/x7a8kfp/monster"), Some(72274276213));
        assert_eq!(linked("monster"), None);
    }

    #[test]
    fn a_comic_is_told_from_others_of_its_name_by_its_volumes() {
        let hits = json!({ "results": [
            { "hit_title": "20th Century Boys Guide", "record": { "series_id": 3, "title": "Guide", "rating_votes": 9 } },
            { "hit_title": "20th Century Boys", "record": { "series_id": 2, "title": "Other", "rating_votes": 1 } },
            { "hit_title": "20th Century Boys", "record": { "series_id": 1, "title": "20 Seiki Shounen", "rating_votes": 1866 } },
        ] });
        let server = Server::start(vec![
            ("/series/search", 200, hits.to_string()),
            ("/series/1", 200, series_json(1, "20 Seiki Shounen", "1999", "22 Volumes (Complete)")),
            ("/series/2", 200, series_json(2, "Other", "1985", "3 Volumes (Complete)")),
            ("/series/3", 200, series_json(3, "Guide", "2009", "1 Volume (Complete)")),
        ]);
        let manga = MangaUpdates::at(&server.address);
        let find = |item: &Lookup| look_up(&manga, item).unwrap();
        let sure = |item: &Lookup| match find(item) {
            Answer::Sure(series) => Some(series.id),
            _ => None,
        };
        assert_eq!(sure(&comic("20th Century Boys", Some(2000), Some(22))), Some(1));
        // Two volumes from who knows when could be either's.
        let Answer::Unsure(offered) = find(&comic("20th Century Boys", None, Some(2))) else { panic!("it can't know") };
        assert_eq!(offered[0].id, 1, "the better known first");
        let by = Lookup { directors: vec!["Someone Else".into()], ..comic("20th Century Boys", Some(2000), Some(22)) };
        assert_eq!(sure(&by), None);
        assert_eq!(find(&comic("Quite Another", None, Some(1))), Answer::Nothing);
        assert_eq!(find(&comic("20th Century Boy", Some(1970), None)), Answer::Nothing, "it hadn't begun");
        assert_eq!(manga.picture("https://elsewhere.example/a.jpg"), Ok(None));
    }
}
