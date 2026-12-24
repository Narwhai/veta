//! Deciding which film an item is. Being wrong is worse than asking: a wrong match looks as sure
//! as a right one. So a match is only made when the title is one the film has gone by, the year
//! agrees, and nothing else known speaks against it. Everything less is put to a person.

use super::{Answer, Film, Lookup, Tmdb, Trouble};

/// Goes up when this gets better, so what wasn't found is looked for again.
pub(super) const VERSION: u32 = 1;

/// How many films are looked at closely.
const CANDIDATES: usize = 5;
/// How many forms of a title are searched for.
const SEARCHES: usize = 4;

/// Looks an item up. `Err` means TMDB couldn't be asked, not that there's nothing.
pub fn look_up(tmdb: &Tmdb, item: &Lookup) -> Result<Answer, Trouble> {
    let by_imdb = || item.imdb.as_deref().map_or(Ok(None), |imdb| tmdb.by_imdb(imdb));
    let known = match item.tmdb {
        Some(id) => Some(id),
        None => by_imdb()?,
    };
    if let Some((film, _)) = known.map_or(Ok(None), |id| tmdb.film(id))? {
        return Ok(Answer::Sure(Box::new(film)));
    }
    let mut ids: Vec<u64> = Vec::new();
    let titles = item_titles(&item.title).into_iter().map(|t| t.text).filter(|t| !item.is_name(t));
    for title in titles.take(SEARCHES) {
        let mut hits = tmdb.search(&title, item.year, true)?;
        if hits.is_empty() && item.year.is_some() {
            hits = tmdb.search(&title, None, true)?;
        }
        // The ones from about the right year first, else a common title fills the list with others.
        hits.sort_by_key(|(_, year)| !matches!((year, item.year), (Some(a), Some(b)) if a.abs_diff(b) <= 1));
        ids.extend(
            hits.into_iter().map(|(id, _)| id).take(CANDIDATES).filter(|id| !ids.contains(id)).collect::<Vec<_>>(),
        );
        if ids.len() >= CANDIDATES {
            break;
        }
    }
    let mut candidates = Vec::new();
    for id in ids.into_iter().take(CANDIDATES) {
        if let Some((film, titles)) = tmdb.film(id)? {
            candidates.push((compare(item, &film, &titles), film));
        }
    }
    Ok(decide(candidates))
}

/// Whether one thing known about an item speaks for a film, against it, or neither.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Says {
    No,
    Nothing,
    Yes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Alike {
    Different,
    /// One title holds the other, or they're nearly the same.
    Close,
    Same,
    /// The item gives two names, and the film has gone by both.
    Both,
}

/// Ordered by likelihood.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Evidence {
    title: Alike,
    year: Says,
    director: Says,
    length: Says,
}

impl Evidence {
    fn is_sure(self) -> bool {
        let Evidence { title, year, director, length } = self;
        let agrees = director != Says::No && length != Says::No;
        match (title, year) {
            (Alike::Different, _) => false,
            (Alike::Close, _) => year == Says::Yes && director == Says::Yes && length != Says::No,
            // The director knows more than the length: there are cuts and copies with bits missing.
            (_, Says::Yes) => director == Says::Yes || agrees,
            (Alike::Both, Says::Nothing) => agrees && length == Says::Yes,
            _ => director == Says::Yes && length == Says::Yes,
        }
    }

    /// Whether it's worth showing to someone.
    fn is_possible(self) -> bool {
        let for_it = [self.year, self.director, self.length].into_iter().filter(|s| *s == Says::Yes).count();
        match self.title {
            Alike::Same | Alike::Both => self.year != Says::No || for_it > 0,
            Alike::Close => for_it > 0,
            Alike::Different => for_it > 1,
        }
    }
}

fn decide(mut candidates: Vec<(Evidence, Film)>) -> Answer {
    // Stable, so films as likely as each other stay in TMDB's order.
    candidates.sort_by_key(|(evidence, _)| std::cmp::Reverse(*evidence));
    let sure = candidates.iter().filter(|(e, _)| e.is_sure()).count();
    let is_clear = candidates.len() < 2 || candidates[0].0 > candidates[1].0;
    if sure == 1 || (sure > 1 && is_clear && candidates[0].0.is_sure()) {
        return Answer::Sure(Box::new(candidates.swap_remove(0).1));
    }
    let possible: Vec<Film> = candidates.into_iter().filter(|(e, _)| e.is_possible()).map(|(_, film)| film).collect();
    if possible.is_empty() { Answer::Nothing } else { Answer::Unsure(possible) }
}

fn compare(item: &Lookup, film: &Film, titles: &[String]) -> Evidence {
    let year = match (item.year, film.year()) {
        // Festivals and countries differ by a year.
        (Some(a), Some(b)) if a.abs_diff(b) <= 1 => Says::Yes,
        (Some(_), Some(_)) => Says::No,
        _ => Says::Nothing,
    };
    let length = match film.minutes.map(f64::from) {
        Some(film) if !item.lengths.is_empty() => {
            // A PAL transfer runs 4% short, and credits are sometimes cut.
            let off = (film * 0.08).max(3.0).min(film * 0.5);
            if item.lengths.iter().any(|l| (l - film).abs() <= off) { Says::Yes } else { Says::No }
        }
        _ => Says::Nothing,
    };
    let directors: Vec<&str> = film.people(super::Role::Director).collect();
    let is_theirs = |d: &&str| item.directors.iter().any(|i| same_person(i, d)) || item.is_by(d);
    let director = match (directors.is_empty(), directors.iter().any(is_theirs)) {
        (false, true) => Says::Yes,
        (false, false) if !item.directors.is_empty() => Says::No,
        _ => Says::Nothing,
    };
    Evidence { title: compare_titles(&item.title, titles), year, director, length }
}

fn compare_titles(item: &str, film: &[String]) -> Alike {
    let theirs: Vec<String> = film.iter().map(|t| key(t)).filter(|k| !k.is_empty()).collect();
    let (mut best, mut same) = (Alike::Different, Vec::new());
    for title in item_titles(item) {
        let ours = key(&title.text);
        let found = theirs.iter().map(|theirs| alike(&ours, theirs)).max().unwrap_or(Alike::Different);
        if found == Alike::Same {
            same.push(ours);
        }
        // Half of "Something - Else" can be all of another film's title.
        best = best.max(if title.is_whole { found } else { found.min(Alike::Close) });
    }
    // One that holds the other is the same name written twice.
    let are_two = |a: &String, b: &String| !a.contains(b.as_str()) && !b.contains(a.as_str());
    if same.iter().any(|a| same.iter().any(|b| are_two(a, b))) { Alike::Both } else { best }
}

impl Lookup {
    /// Whether a file's name or folder names this person: "Michael Snow - Wavelength".
    fn is_by(&self, person: &str) -> bool {
        let mut names: Vec<&str> = person.split_whitespace().collect();
        let forward = key(&names.concat());
        if names.is_empty() || forward.chars().count() < if forward.is_ascii() { 7 } else { 3 } {
            // Short names are in too many words.
            return false;
        }
        // Chinese, Japanese and Korean names go either way round.
        names.rotate_right(1);
        let backward = key(&names.concat());
        let texts = self.places.iter().chain([&self.title]);
        texts.map(|t| key(t)).any(|t| t.contains(&forward) || t.contains(&backward))
    }

    /// Whether a part of the title is only its director's name, so not worth searching for.
    fn is_name(&self, part: &str) -> bool {
        part != self.title && self.directors.iter().any(|d| same_person(d, part))
    }
}

fn alike(a: &str, b: &str) -> Alike {
    if a.is_empty() || b.is_empty() {
        return Alike::Different;
    }
    if a == b {
        return Alike::Same;
    }
    let (short, long) = if a.chars().count() <= b.chars().count() { (a, b) } else { (b, a) };
    let (short_len, long_len) = (short.chars().count(), long.chars().count());
    // "Alien" is in "Aliens vs. Predator", so what's held has to be most of it or long itself.
    let holds = long.contains(short) && (short_len * 2 >= long_len || short_len >= 12);
    let nearly = long_len >= 6 && distance(short, long) * 8 <= long_len;
    if holds || nearly { Alike::Close } else { Alike::Different }
}

/// How many letters have to change to turn one into the other.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let change = diagonal + usize::from(ca != *cb);
            diagonal = row[j + 1];
            row[j + 1] = change.min(row[j] + 1).min(diagonal + 1);
        }
    }
    row[b.len()]
}

/// Whether two names are one person's, whichever way round they're written.
fn same_person(a: &str, b: &str) -> bool {
    let parts = |name: &str| {
        let mut parts: Vec<String> = name.split([' ', '-', '.', ',']).map(key).filter(|p| !p.is_empty()).collect();
        parts.sort();
        parts
    };
    let (a, b) = (parts(a), parts(b));
    !a.is_empty() && (a == b || a.concat() == b.concat())
}

/// Letters and digits only, without case, accents or a leading article.
fn key(text: &str) -> String {
    let lower = text.trim().to_lowercase();
    let bare = ["the ", "a ", "an ", "le ", "la ", "les ", "el ", "los ", "las ", "der ", "die ", "das ", "il "]
        .iter()
        .find_map(|article| lower.strip_prefix(article))
        .filter(|rest| rest.chars().any(char::is_alphanumeric))
        .unwrap_or(&lower);
    bare.replace('&', "and").chars().filter(|c| c.is_alphanumeric()).map(plain).collect()
}

/// A letter without its accent, for the ones film titles have.
fn plain(c: char) -> char {
    const PAIRS: [(&str, char); 20] = [
        ("àáâãäåāăą", 'a'),
        ("çćč", 'c'),
        ("ďđ", 'd'),
        ("èéêëēęě", 'e'),
        ("ğģ", 'g'),
        ("ìíîïīįı", 'i'),
        ("ķ", 'k'),
        ("łļľ", 'l'),
        ("ñńňņ", 'n'),
        ("òóôõöøōő", 'o'),
        ("řŕ", 'r'),
        ("śšşș", 's'),
        ("ťţț", 't'),
        ("ùúûüūůűų", 'u'),
        ("ýÿ", 'y'),
        ("źżž", 'z'),
        ("ß", 's'),
        ("æ", 'a'),
        ("œ", 'o'),
        ("ħ", 'h'),
    ];
    if c.is_ascii() { c } else { PAIRS.iter().find(|(from, _)| from.contains(c)).map_or(c, |(_, to)| *to) }
}

struct Title {
    text: String,
    /// Not one side of a dash or comma, where the other can be the title and this someone's name.
    is_whole: bool,
}

/// The titles in what a file calls itself, the whole of it first: "A AKA B", "A (B)", "A / B",
/// "Someone - A", and a title in two scripts.
fn item_titles(whole: &str) -> Vec<Title> {
    let mut out: Vec<Title> = vec![Title { text: whole.to_owned(), is_whole: true }];
    let mut add = |t: &str, is_whole: bool| {
        let t = t.trim_matches(|c: char| c.is_whitespace() || "-–/|,\"＂“”".contains(c));
        // One letter finds everything, unless it's in a script where it's a word.
        let is_title = t.chars().filter(|c| c.is_alphanumeric()).count() > usize::from(t.is_ascii());
        if is_title && !out.iter().any(|o| o.text == t) {
            out.push(Title { text: t.to_owned(), is_whole });
        }
    };
    // Quoted: 'Kiyoshi Kurosawa's "Whirlpool of Joy"'.
    for (open, close) in [('＂', '＂'), ('“', '”'), ('"', '"')] {
        let quoted = whole.split_once(open).and_then(|(_, rest)| rest.split_once(close));
        quoted.iter().for_each(|(title, _)| add(title, true));
    }
    let (outside, inside) = brackets(whole);
    let mut names = vec![if inside.is_empty() { whole } else { &outside }];
    names.extend(inside.iter().map(|i| i.strip_prefix("aka ").or(i.strip_prefix("AKA ")).unwrap_or(i)));
    for separator in [" AKA ", " aka ", " a.k.a. ", " / ", " | "] {
        names = names.into_iter().flat_map(|n| n.split(separator)).collect();
    }
    names.iter().for_each(|n| add(n, true));
    for separator in [" - ", " – ", ", "] {
        for name in names.iter().filter(|n| n.contains(separator)) {
            // The title comes after a name, so the last part goes first.
            name.rsplit(separator).for_each(|part| add(part, false));
        }
    }
    let is_latin = |w: &&str| w.chars().all(|c| !c.is_alphabetic() || (c as u32) < 0x250);
    let (latin, other): (Vec<&str>, Vec<&str>) = whole.split_whitespace().partition(is_latin);
    if !latin.is_empty() && !other.is_empty() {
        add(&latin.join(" "), true);
        add(&other.join(" "), true);
        other.iter().for_each(|w| add(w, true));
    }
    out
}

/// What's outside brackets, and what's in each.
fn brackets(text: &str) -> (String, Vec<String>) {
    let (mut outside, mut inside, mut depth) = (String::new(), Vec::new(), 0usize);
    for c in text.chars() {
        match c {
            '(' | '[' => {
                depth += 1;
                if depth == 1 {
                    inside.push(String::new());
                }
            }
            ')' | ']' => depth = depth.saturating_sub(1),
            _ if depth == 0 => outside.push(c),
            _ => inside.last_mut().expect("pushed when it opened").push(c),
        }
    }
    (outside, inside)
}

#[cfg(test)]
mod tests {
    use super::super::tmdb::tests::{Server, film_json};
    use super::super::{Credit, Role};
    use super::*;
    use crate::item::ItemId;

    fn film(id: u64, title: &str, year: u32, minutes: u32, director: &str) -> Film {
        let credit = Credit { person: 1, name: director.into(), role: Role::Director, character: None };
        Film {
            id,
            title: title.into(),
            original_title: title.into(),
            released: Some(format!("{year}-05-01")),
            minutes: Some(minutes),
            credits: vec![credit],
            ..Film::default()
        }
    }

    fn item(title: &str, year: Option<u32>, lengths: &[f64]) -> Lookup {
        Lookup {
            item: ItemId::new(),
            title: title.into(),
            year,
            lengths: lengths.to_vec(),
            directors: vec![],
            places: vec![],
            imdb: None,
            tmdb: None,
        }
    }

    fn answer(item: &Lookup, films: &[Film]) -> Answer {
        decide(films.iter().map(|f| (compare(item, f, std::slice::from_ref(&f.title)), f.clone())).collect())
    }

    /// The film it's sure of.
    fn sure(item: &Lookup, films: &[Film]) -> Option<u64> {
        match answer(item, films) {
            Answer::Sure(film) => Some(film.id),
            _ => None,
        }
    }

    #[test]
    fn a_title_and_year_that_agree_are_enough_unless_something_disagrees() {
        let stalker = [film(1, "Stalker", 1979, 162, "Andrei Tarkovsky")];
        assert_eq!(sure(&item("Stalker", Some(1980), &[161.0]), &stalker), Some(1), "a year either way");
        assert_eq!(sure(&item("Stalker", Some(1985), &[161.0]), &stalker), None);
        assert_eq!(sure(&item("Stalker", None, &[161.0]), &stalker), None);
        assert_eq!(sure(&item("Stalker", Some(1979), &[12.0]), &stalker), None, "a trailer isn't the film");
        assert_eq!(sure(&item("Stalker", Some(1979), &[80.0, 81.0, 161.0]), &stalker), Some(1), "in two parts");
        let by = |name: &str, length| Lookup { directors: vec![name.into()], ..item("Stalker", Some(1979), &[length]) };
        assert_eq!(sure(&by("Someone Else", 162.0), &stalker), None);
        assert_eq!(sure(&by("Tarkovsky, Andrei", 12.0), &stalker), Some(1), "a different cut of the same film");
        let angel = [film(2, "Angel", 1957, 3, "Joseph Cornell")];
        assert_eq!(sure(&item("Angel", Some(1957), &[3.7]), &angel), Some(2));
        assert_eq!(sure(&item("Angel", Some(1957), &[6.0]), &angel), None, "twice as long");
    }

    #[test]
    fn two_films_of_one_name_are_told_apart_or_put_to_a_person() {
        let films = [
            film(1, "Mahjong", 1996, 121, "Edward Yang"),
            film(2, "Mahjong", 1996, 90, "Someone"),
            film(3, "Mahjong", 2015, 121, "X"),
        ];
        assert_eq!(sure(&item("Mahjong", Some(1996), &[121.0]), &films), Some(1), "by its length");
        let Answer::Unsure(offered) = answer(&item("Mahjong", Some(1996), &[]), &films) else {
            panic!("it can't know")
        };
        assert_eq!(offered.iter().map(|f| f.id).collect::<Vec<_>>(), [1, 2], "not the one from another year");
        let in_folder = Lookup { places: vec!["Edward Yang".into()], ..item("Mahjong", Some(1996), &[]) };
        assert_eq!(sure(&in_folder, &films), Some(1), "by the folder it's in");
        let other = [film(4, "Quite Another", 1996, 60, "X")];
        assert_eq!(answer(&item("Mahjong", Some(1996), &[121.0]), &other), Answer::Nothing);
    }

    #[test]
    fn half_a_title_or_nearly_one_needs_the_director_too() {
        let title = "Rameau's Nephew by Diderot (Thanx to Dennis Young) by Wilma Schoen";
        let snow = [film(1, title, 1974, 267, "Michael Snow")];
        let mine = "Michael Snow - Rameaus Nephew by Diderot Thanx to Dennis Young by Wilma Schoen";
        assert_eq!(sure(&item(mine, Some(1974), &[255.0]), &snow), Some(1));
        let skies = [film(2, "Ten Skies", 2004, 102, "James Benning")];
        assert_eq!(sure(&item("James Benning, Ten Skies", Some(2004), &[101.0]), &skies), Some(2));
        for (mine, theirs) in [
            ("Dirty Harry", "Dirty Harry Returns"),
            ("Good Morning, Night", "Night"),
            ("Agust in the Water", "August in the Water"),
        ] {
            let films = [film(3, theirs, 1974, 100, "Some Director")];
            assert!(matches!(answer(&item(mine, Some(1974), &[100.0]), &films), Answer::Unsure(_)), "{mine}");
        }
    }

    #[test]
    fn two_names_for_one_film_make_up_for_a_missing_year() {
        let license = film(1, "License to Live", 1998, 109, "Kiyoshi Kurosawa");
        let titles = ["License to Live", "ニンゲン合格", "Ningen Gokaku"].map(str::to_owned);
        let is_sure = |title, length| compare(&item(title, None, &[length]), &license, &titles).is_sure();
        assert!(is_sure("Ningen gôkaku / License to Live", 109.5));
        assert!(!is_sure("Ningen gôkaku / License to Live", 60.0));
        assert!(!is_sure("License to Live", 109.5));
        assert!(!is_sure("License to Live / The License to Live", 109.5), "that's one name");
    }

    #[test]
    fn titles_are_found_in_what_files_call_themselves() {
        for (whole, holds) in [
            ("Cheopcheopsanjung AKA Lost in the Mountains", &["Cheopcheopsanjung", "Lost in the Mountains"][..]),
            ("Prikosnoveniye AKA Contact AKA The Touch", &["Prikosnoveniye", "Contact", "The Touch"]),
            ("Une nouvelle vie (A New Life)", &["Une nouvelle vie", "A New Life"]),
            ("Michael Snow - Wavelength", &["Wavelength"]),
            (
                "Kiyoshi Kurosawa's ＂Whirlpool of Joy＂ (aka Yorokobi no uzumaki)",
                &["Whirlpool of Joy", "Yorokobi no uzumaki"],
            ),
            ("The Soul Odyssey 蒸发旅日记 蒸発旅日記", &["The Soul Odyssey", "蒸发旅日记"]),
            ("Горькие деньги / Bitter Money", &["Горькие деньги", "Bitter Money"]),
        ] {
            let titles: Vec<String> = item_titles(whole).into_iter().map(|t| t.text).collect();
            assert_eq!(titles[0], whole);
            holds.iter().for_each(|h| assert!(titles.iter().any(|t| t == h), "{h} in {titles:?}"));
        }
        assert_eq!(item_titles("M").len(), 1);
        assert_eq!(key("Amélie & the Cœur"), "amelieandthecour");
        assert_eq!(key("The"), "the");
    }

    #[test]
    fn people_are_known_whichever_way_round_their_names_go() {
        assert!(same_person("Jang Joon-Hwan", "Joon-hwan Jang") && !same_person("Jang Joon-Hwan", "Jang Hoon"));
        let is_by = |place: &str, person| Lookup { places: vec![place.into()], ..item("x", None, &[]) }.is_by(person);
        assert!(is_by("Oxhide.2005.Liu.Jiayin.VOSTFR.1080p", "Jiayin Liu"));
        assert!(is_by("Swain 1950 dir Gregory Markopoulos", "Gregory Markopoulos"));
        assert!(!is_by("The Liang Family", "Li An") && !is_by("Oxhide", "Jiayin Liu"));
    }

    #[test]
    fn a_film_is_found_under_a_name_the_search_does_not_show() {
        let hit = r#"{"results":[{"id":77,"release_date":"1985-01-30"}]}"#;
        let server = Server::start(vec![
            ("/search/movie?query=Histoire%20de%20Taipei&year=1985", 200, hit.into()),
            ("/movie/77", 200, film_json(77, "Taipei Story", "青梅竹馬", "1985-01-30", 119, "Edward Yang")),
        ]);
        let mine = item("Histoire de Taipei", Some(1985), &[119.0]);
        let Answer::Sure(film) = look_up(&server.client("k"), &mine).unwrap() else {
            panic!("{:?}", server.asked.lock().unwrap())
        };
        assert_eq!(film.title, "Taipei Story");
    }

    #[test]
    fn an_id_in_the_file_settles_it() {
        let server = Server::start(vec![
            ("/find/tt0000077?external_source=imdb_id", 200, r#"{"movie_results":[{"id":77}]}"#.into()),
            ("/movie/77", 200, film_json(77, "Taipei Story", "青梅竹馬", "1985-01-30", 119, "Edward Yang")),
        ]);
        let mine = Lookup { imdb: Some("tt0000077".into()), ..item("whatever", None, &[]) };
        assert!(matches!(look_up(&server.client("k"), &mine), Ok(Answer::Sure(_))));
        assert!(!server.asked.lock().unwrap().iter().any(|a| a.contains("/search")));
        assert_eq!(look_up(&server.client("k"), &item("No Such Film", Some(1990), &[90.0])), Ok(Answer::Nothing));
    }
}
