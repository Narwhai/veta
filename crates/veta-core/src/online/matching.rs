//! Deciding which film an item is. Being wrong is worse than asking: a wrong match looks as sure
//! as a right one. So a match is only made when the title is one the film has gone by, the year
//! agrees, and nothing else known speaks against it. Everything less is put to a person.

use super::tmdb::Hit;
use super::{Answer, Film, Lookup, Tmdb, Trouble};

/// Goes up when this gets better, so what wasn't found is looked for again.
pub(super) const VERSION: u32 = 2;

/// How many films each way of searching adds to look at closely.
const CANDIDATES: usize = 5;
/// How many forms of a title are searched for.
const SEARCHES: usize = 4;

/// Looks up which film something is.
pub(super) fn look_up(tmdb: &Tmdb, item: &Lookup) -> Result<Answer, Trouble> {
    let by_imdb = || item.imdb.as_deref().map_or(Ok(None), |imdb| tmdb.by_imdb(imdb, item.kind));
    let known = match item.known {
        Some(id) => Some(id),
        None => by_imdb()?,
    };
    if let Some((film, _)) = known.map_or(Ok(None), |id| tmdb.film(id))? {
        return Ok(Answer::Sure(Box::new(film)));
    }
    let titles: Vec<String> =
        item_titles(&item.title).into_iter().map(|t| t.text).filter(|t| !item.is_name(t)).take(SEARCHES).collect();
    let mut found: Vec<(Evidence, Film)> = Vec::new();
    let mut seen: Vec<u64> = Vec::new();
    // Each way looks further than the one before, and only when that didn't settle it.
    for way in [Way::Year, Way::AnyYear, Way::PartOfTitle, Way::Director] {
        let asked = match way {
            Way::Year if item.year.is_none() => continue,
            Way::Year | Way::AnyYear => titles.clone(),
            Way::PartOfTitle => parts_of(&item.title, item.year.is_some()),
            Way::Director => item.possible_directors(),
        };
        let mut hits = Vec::new();
        for words in &asked {
            hits.extend(match way {
                Way::Year | Way::PartOfTitle => tmdb.search(words, item.year, true)?,
                Way::AnyYear => tmdb.search(words, None, true)?,
                Way::Director => tmdb.directed_by(words)?,
            });
        }
        for id in item.likeliest(hits, way, &mut seen) {
            if let Some((film, titles)) = tmdb.film(id)? {
                found.push((compare(item, &film, &titles), film));
            }
        }
        if let Some(at) = sure(&found, Evidence::is_sure) {
            return Ok(Answer::Sure(Box::new(found.swap_remove(at).1)));
        }
    }
    Ok(unsure(found, Evidence::is_possible))
}

/// Ways to search for a film.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Way {
    /// By title among a year's films.
    Year,
    AnyYear,
    /// By the title without its first or last words, for a word that's misspelled or isn't its.
    PartOfTitle,
    /// Among everything its director made.
    Director,
}

/// How well one thing known about an item agrees with a film.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Says {
    No,
    /// Off by more than it should be, and less than would settle it.
    Doubtful,
    Nothing,
    Nearly,
    Yes,
}

impl Says {
    fn agrees(self) -> bool {
        self >= Says::Nearly
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Alike {
    Different,
    /// One title holds the other, or they're nearly the same.
    Close,
    Same,
    /// The item gives two names, and the film has gone by both.
    Both,
}

/// Ordered by likelihood.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Evidence {
    pub title: Alike,
    pub director: Says,
    pub year: Says,
    pub length: Says,
}

impl Evidence {
    fn is_sure(self) -> bool {
        let Evidence { title, director, year, length } = self;
        let is_fine = |s: Says| s >= Says::Nothing;
        // The director knows more than the length: there are cuts and copies with bits missing.
        let is_theirs = director.agrees();
        match title {
            Alike::Different => false,
            Alike::Close => year.agrees() && is_theirs && is_fine(length),
            _ if year.agrees() => is_theirs || (is_fine(director) && is_fine(length)),
            _ if is_theirs && length.agrees() => true,
            // To the minute, and a year that may be when it came out somewhere else.
            _ if year == Says::Doubtful => is_fine(director) && length == Says::Yes,
            Alike::Both => year == Says::Nothing && is_fine(director) && length.agrees(),
            _ => false,
        }
    }

    /// Whether it's worth showing to someone.
    fn is_possible(self) -> bool {
        if self.director == Says::No && !(self.year.agrees() && self.length.agrees()) {
            return false;
        }
        let said = [self.year, self.director, self.length];
        let known = said.iter().filter(|s| **s != Says::Nothing).count();
        let agree = said.iter().filter(|s| s.agrees()).count();
        match self.title {
            Alike::Same | Alike::Both => self.year != Says::No || agree > 0,
            // Someone wrong about the year is still likelier than another film like it by the same
            // person.
            Alike::Close => agree >= known.min(2) || (self.director.agrees() && self.year != Says::No),
            Alike::Different => agree > 2,
        }
    }

    /// Whether nothing speaks more for the other, and something speaks less.
    fn beats(self, other: Evidence) -> bool {
        let parts = |e: Evidence| [e.director, e.year, e.length];
        let is_behind = self.title < other.title || parts(self).iter().zip(parts(other)).any(|(a, b)| *a < b);
        self != other && !is_behind
    }
}

/// The one film it must be, if there is one. Of several that would do, it has to be better in
/// some way and worse in none.
pub(super) fn sure(found: &[(Evidence, Film)], is_sure: fn(Evidence) -> bool) -> Option<usize> {
    let sure: Vec<usize> = (0..found.len()).filter(|&n| is_sure(found[n].0)).collect();
    let is_best = |&&n: &&usize| sure.iter().all(|&other| other == n || found[n].0.beats(found[other].0));
    sure.iter().find(is_best).copied()
}

pub(super) fn unsure(mut found: Vec<(Evidence, Film)>, is_possible: fn(Evidence) -> bool) -> Answer {
    // Stable, so films as likely as each other stay in TMDB's order.
    found.sort_by_key(|(evidence, _)| std::cmp::Reverse(*evidence));
    let possible: Vec<Film> = found.into_iter().filter(|(e, _)| is_possible(*e)).map(|(_, film)| film).collect();
    if possible.is_empty() { Answer::Nothing } else { Answer::Unsure(possible) }
}

pub(super) fn compare_years(item: Option<u32>, film: Option<u32>) -> Says {
    match (item, film) {
        (Some(a), Some(b)) => match a.abs_diff(b) {
            0 => Says::Yes,
            // Festivals and countries differ by a year.
            1 => Says::Nearly,
            2 | 3 => Says::Doubtful,
            _ => Says::No,
        },
        _ => Says::Nothing,
    }
}

fn compare(item: &Lookup, film: &Film, titles: &[String]) -> Evidence {
    let year = compare_years(item.year, film.year());
    let length = match film.minutes.map(f64::from) {
        Some(film) if !item.lengths.is_empty() => {
            let off = item.lengths.iter().map(|l| (l - film).abs()).fold(f64::INFINITY, f64::min);
            // A PAL transfer runs 4% short, and credits are sometimes cut. Shorts are too often
            // the same length for that to say much.
            match off {
                off if off <= 1.5 && film >= 40.0 => Says::Yes,
                off if off <= (film * 0.08).max(3.0).min(film * 0.5) => Says::Nearly,
                _ => Says::No,
            }
        }
        _ => Says::Nothing,
    };
    let directors: Vec<&str> = film.people(super::Role::Director).collect();
    let is_theirs = |d: &&&str| item.directors.iter().any(|i| same_person(i, d)) || item.is_by(d);
    let theirs: Vec<&str> = directors.iter().filter(is_theirs).copied().collect();
    let director = match (directors.is_empty(), theirs.is_empty()) {
        (false, false) => Says::Yes,
        (false, true) if !item.directors.is_empty() => Says::No,
        _ => Says::Nothing,
    };
    Evidence { title: compare_titles(&item.title, titles, &theirs), director, year, length }
}

/// `directors` are the film's that the item names too, whose names aren't part of its title:
/// "Larry-Jordan Undertow".
pub(super) fn compare_titles(item: &str, film: &[String], directors: &[&str]) -> Alike {
    let theirs: Vec<String> = film.iter().map(|t| key(t)).filter(|k| !k.is_empty()).collect();
    let mut ours: Vec<(String, bool)> = item_titles(item).into_iter().map(|t| (key(&t.text), t.is_whole)).collect();
    let whole = ours[0].0.clone();
    let names = directors.iter().flat_map(|d| name_keys(d)).filter(|n| whole.contains(n.as_str()));
    ours.extend(names.map(|n| (whole.replacen(&n, "", 1), true)).collect::<Vec<_>>());
    let (mut best, mut same) = (Alike::Different, Vec::new());
    for (ours, is_whole) in ours {
        let found = theirs.iter().map(|theirs| alike(&ours, theirs)).max().unwrap_or(Alike::Different);
        if found == Alike::Same {
            same.push(ours);
        }
        // Half of "Something - Else" can be all of another film's title.
        best = best.max(if is_whole { found } else { found.min(Alike::Close) });
    }
    // One that holds the other is the same name written twice.
    let are_two = |a: &String, b: &String| !a.contains(b.as_str()) && !b.contains(a.as_str());
    if same.iter().any(|a| same.iter().any(|b| are_two(a, b))) { Alike::Both } else { best }
}

impl Lookup {
    /// Whether a file's name or folder names this person: "Michael Snow - Wavelength".
    fn is_by(&self, person: &str) -> bool {
        let names = name_keys(person);
        let texts = self.places.iter().chain([&self.title]);
        texts.map(|t| key(t)).any(|t| names.iter().any(|n| t.contains(n.as_str())))
    }

    /// Whether a part of the title is only its director's name, so not worth searching for.
    fn is_name(&self, part: &str) -> bool {
        part != self.title && self.directors.iter().any(|d| same_person(d, part))
    }

    /// Who could have made it, as far as its name says. Folders aren't asked about: what people
    /// call theirs is nobody else's business.
    fn possible_directors(&self) -> Vec<String> {
        let mut names = self.directors.clone();
        // "Marie Menken" in "Lights - Marie Menken", and "Larry-Jordan" before a title.
        names.extend(item_titles(&self.title).into_iter().filter(|t| !t.is_whole).map(|t| t.text));
        names.extend(self.title.split_whitespace().next().filter(|w| w.contains('-')).map(|w| w.replace('-', " ")));
        let is_name = |n: &String| {
            let words = n.split_whitespace().count();
            (2..=4).contains(&words) && n.chars().all(|c| c.is_alphabetic() || " .'’-".contains(c))
        };
        names.retain(is_name);
        names.truncate(3);
        names
    }

    /// The hits to look at closely, the likeliest first, leaving out the ones in `seen`.
    pub(super) fn likeliest(&self, hits: Vec<Hit>, way: Way, seen: &mut Vec<u64>) -> Vec<u64> {
        let titles = item_titles(&self.title);
        let mut ranked: Vec<(bool, Alike, u64)> = Vec::new();
        for hit in hits {
            let is_near = matches!((hit.year, self.year), (Some(a), Some(b)) if a.abs_diff(b) <= 1);
            let theirs = hit.titles.iter().map(|t| key(t));
            let title = theirs.flat_map(|t| titles.iter().map(move |ours| alike(&key(&ours.text), &t))).max();
            let title = title.unwrap_or(Alike::Different);
            // The first search can know a name that isn't in the list. The wider ones only bring back
            // films from the right time, or with a title like it.
            let is_first = way == Way::Year || (way == Way::AnyYear && self.year.is_none());
            let is_worth_it = is_first || is_near || title > Alike::Different;
            if is_worth_it && !seen.contains(&hit.id) {
                seen.push(hit.id);
                ranked.push((is_near, title, hit.id));
            }
        }
        ranked.sort_by_key(|(is_near, title, _)| std::cmp::Reverse((*title, *is_near)));
        ranked.truncate(CANDIDATES);
        ranked.into_iter().map(|(_, _, id)| id).collect()
    }
}

/// A title without its first or last word or two. One word is only enough within a year.
fn parts_of(title: &str, has_year: bool) -> Vec<String> {
    let words: Vec<&str> = title.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric)).collect();
    let mut out = Vec::new();
    for cut in [1, 2] {
        let left = words.len().saturating_sub(cut);
        if left >= if has_year && cut == 1 { 1 } else { 2 } {
            out.extend([words[cut..].join(" "), words[..left].join(" ")]);
        }
    }
    out
}

/// The words of a name, without initials unless there's little else.
fn name_parts(name: &str) -> Vec<String> {
    let parts: Vec<String> = name.split([' ', '-', '.', ',']).map(letters).filter(|p| !p.is_empty()).collect();
    let long: Vec<String> = parts.iter().filter(|p| p.chars().count() > 1 || !p.is_ascii()).cloned().collect();
    if long.len() > 1 { long } else { parts }
}

/// A name as it can be found in a text, whichever way round: Chinese, Japanese and Korean ones go
/// both ways. None for a short one, which is in too many words.
fn name_keys(name: &str) -> Vec<String> {
    let words: Vec<&str> = name.split_whitespace().collect();
    let long: Vec<&str> = words.iter().filter(|w| letters(w).chars().count() > 1 || !w.is_ascii()).copied().collect();
    let mut out: Vec<String> = Vec::new();
    for mut words in [words, long] {
        for _ in 0..2 {
            let found = letters(&words.concat());
            if found.chars().count() >= if found.is_ascii() { 7 } else { 3 } && !out.contains(&found) {
                out.push(found);
            }
            if !words.is_empty() {
                words.rotate_right(1);
            }
        }
    }
    out
}

pub(super) fn alike(a: &str, b: &str) -> Alike {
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
    let nearly = long_len >= 6 && distance(short, long) * 7 <= long_len;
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

/// Whether two names are one person's, whichever way round they're written. A letter may differ in
/// a long one: "Joaquím Jordà" is also "Joaquín Jordá".
pub(super) fn same_person(a: &str, b: &str) -> bool {
    let sorted = |name: &str| {
        let mut parts = name_parts(name);
        parts.sort();
        parts.concat()
    };
    let (a, b) = (sorted(a), sorted(b));
    !a.is_empty() && (a == b || (a.chars().count() >= 10 && distance(&a, &b) <= 1))
}

/// Letters and digits only, without case, accents or a leading article.
pub(super) fn key(text: &str) -> String {
    let lower = text.trim().to_lowercase();
    let bare = ["the ", "a ", "an ", "le ", "la ", "les ", "el ", "los ", "las ", "der ", "die ", "das ", "il "]
        .iter()
        .find_map(|article| lower.strip_prefix(article))
        .filter(|rest| rest.chars().any(char::is_alphanumeric))
        .unwrap_or(&lower);
    letters(&bare.replace('&', "and"))
}

/// A person's name as it's compared. One in signs alone is kept as it is.
pub fn name_key(name: &str) -> String {
    let key = letters(name);
    if key.is_empty() { name.trim().to_owned() } else { key }
}

/// Letters and digits only, without case or accents.
fn letters(text: &str) -> String {
    text.to_lowercase().chars().filter(|c| c.is_alphanumeric()).map(plain).collect()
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

pub(super) struct Title {
    pub text: String,
    /// Not one side of a dash or comma, where the other can be the title and this someone's name.
    is_whole: bool,
}

/// The titles in what a file calls itself, the whole of it first: "A AKA B", "A (B)", "A / B",
/// "Someone - A", and a title in two scripts.
pub(super) fn item_titles(whole: &str) -> Vec<Title> {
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
    // "Larry-Jordan Undertow": spaces made into dashes, but not the one before the title.
    if let Some((_, rest)) = whole.split_once(' ').filter(|(first, _)| first.contains('-')) {
        add(rest, false);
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
    use crate::property::ItemType;

    fn film(id: u64, title: &str, year: u32, minutes: u32, director: &str) -> Film {
        let credit = Credit { person: 1, name: director.into(), role: Role::Director, character: None, picture: None };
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
        let lengths = lengths.to_vec();
        Lookup { title: title.into(), year, lengths, ..Lookup::empty(ItemId::new(), ItemType::Movie) }
    }

    fn answer(item: &Lookup, films: &[Film]) -> Answer {
        let found = films.iter().map(|f| (compare(item, f, std::slice::from_ref(&f.title)), f.clone()));
        let mut found: Vec<_> = found.collect();
        match super::sure(&found, Evidence::is_sure) {
            Some(at) => Answer::Sure(Box::new(found.swap_remove(at).1)),
            None => unsure(found, Evidence::is_possible),
        }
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
    fn the_better_of_two_that_would_do_has_to_be_better_in_every_way() {
        let cleaners = item("Cleaners", Some(2019), &[79.0]);
        let (mine, other) = (film(1, "Cleaners", 2019, 79, "A B"), film(2, "The Cleaners", 2018, 85, "C D"));
        assert_eq!(sure(&cleaners, &[other.clone(), mine]), Some(1));
        // One's year is right, the other's director is.
        let (a, b) = (film(1, "Cleaners", 2019, 90, "Someone Known"), film(2, "Cleaners", 2018, 79, "C D"));
        let by = Lookup { directors: vec![], places: vec!["Cleaners by Someone Known".into()], ..cleaners.clone() };
        assert_eq!(sure(&by, &[a, b]), None);
    }

    #[test]
    fn a_year_that_is_a_little_off_needs_the_length_to_the_minute() {
        let money = [film(1, "Bitter Money", 2018, 163, "Wang Bing")];
        assert_eq!(sure(&item("Bitter Money", Some(2016), &[163.2]), &money), Some(1));
        assert_eq!(sure(&item("Bitter Money", Some(2016), &[159.0]), &money), None);
        assert_eq!(sure(&item("Bitter Money", Some(2012), &[163.2]), &money), None);
        let short = [film(2, "Waltz", 2021, 7, "Someone")];
        assert_eq!(sure(&item("Waltz", Some(2019), &[7.0]), &short), None, "many shorts are seven minutes");
    }

    #[test]
    fn a_short_by_someone_else_is_not_it() {
        let films = [film(1, "Untitled", 2023, 2, "Stijn Coninx")];
        let mine = Lookup { directors: vec!["Park Kyujae".into()], ..item("untitled", Some(2023), &[2.3]) };
        assert!(matches!(answer(&mine, &films), Answer::Unsure(_)));
    }

    #[test]
    fn a_misspelled_title_by_the_right_director_is_worth_showing() {
        let mine = Lookup { directors: vec!["Jesus Garay".into()], ..item("La Banyera", Some(1989), &[]) };
        let films = [film(1, "La bañera", 1991, 90, "Jesús Garay"), film(2, "Manderley", 1981, 100, "Jesús Garay")];
        let Answer::Unsure(offered) = answer(&mine, &films) else { panic!("the year is off") };
        assert_eq!(offered.iter().map(|f| f.id).collect::<Vec<_>>(), [1]);
    }

    #[test]
    fn a_directors_name_is_not_part_of_the_title() {
        let undertow = [film(1, "Undertow", 1955, 10, "Larry Jordan")];
        assert_eq!(sure(&item("Larry-Jordan Undertow", Some(1955), &[9.6]), &undertow), Some(1));
        let also = [film(1, "Undertow", 1955, 7, "Lawrence Jordan")];
        assert!(matches!(answer(&item("Larry-Jordan Undertow", Some(1955), &[9.6]), &also), Answer::Unsure(_)));
        let lights = [film(2, "Lights", 1966, 6, "Marie Menken")];
        assert_eq!(sure(&item("Lights - Marie Menken", Some(1966), &[6.2]), &lights), Some(2));
        assert_eq!(item("Lights - Marie Menken", None, &[]).possible_directors(), ["Marie Menken"]);
        assert_eq!(item("Larry-Jordan Undertow", None, &[]).possible_directors(), ["Larry Jordan"]);
        assert_eq!(item("Taipei Story", None, &[]).possible_directors(), Vec::<String>::new());
    }

    #[test]
    fn a_film_is_found_among_its_directors_when_searching_for_it_does_not() {
        let films = r#"{"crew":[{"id":5,"job":"Producer","title":"Happy-End","release_date":"1996-01-01"},
            {"id":6,"job":"Director","title":"Outer Space","release_date":"1999-01-01"},
            {"id":7,"job":"Director","title":"Happy-End","release_date":"1996-01-01"}]}"#;
        let server = Server::start(vec![
            ("/search/movie", 200, r#"{"results":[]}"#.into()),
            (
                "/search/person?query=Peter%20Tscherkassky",
                200,
                r#"{"results":[{"id":3,"known_for_department":"Directing"}]}"#.into(),
            ),
            ("/person/3/movie_credits", 200, films.into()),
            ("/movie/7", 200, film_json(7, "Happy-End", "Happy-End", "1996-01-01", 11, "Peter Tscherkassky")),
        ]);
        let mine = item("Peter Tscherkassky - Happy-End", Some(1996), &[10.5]);
        let Ok(Answer::Sure(film)) = look_up(&server.client("k"), &mine) else { panic!("it's his") };
        assert_eq!(film.id, 7);
        assert!(!server.asked.lock().unwrap().iter().any(|a| a.contains("/movie/6") || a.contains("/movie/5")));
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
        assert!(is_by("Swain 1950 dir Gregory Markopoulos", "Gregory J. Markopoulos"));
        assert!(same_person("Joaquím Jordà", "Joaquín Jordá") && !same_person("John Ford", "John Cord"));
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
