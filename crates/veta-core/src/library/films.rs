//! Which films the library's movies are, and what TMDB said about them.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use rusqlite::{Connection, OptionalExtension, params};

use super::{Library, Result, unix_now};
use crate::item::{Item, ItemId};
use crate::online::{Answer, BEHIND, Film, KEEP, Lookup, Match, REFRESH, RETRY};
use crate::property::{ItemType, id};
use crate::value::Value;

/// Throws away what's been kept as long as TMDB allows.
pub(super) fn expire(cache: &Connection, now: i64) -> Result<()> {
    for sql in ["DELETE FROM titles WHERE fetched < ?", "DELETE FROM pictures WHERE fetched < ?"] {
        cache.execute(sql, [now - KEEP])?;
    }
    Ok(())
}

fn keep_film(cache: &Connection, film: &Film, now: i64) -> Result<()> {
    cache.execute(
        "INSERT OR REPLACE INTO titles(kind, id, fetched, film) VALUES (?,?,?,?)",
        params![kind(film.is_show), film.id as i64, now, serde_json::to_string(film)?],
    )?;
    Ok(())
}

/// What the cache calls films and shows.
fn kind(is_show: bool) -> &'static str {
    if is_show { "show" } else { "film" }
}

fn read_film(cache: &Connection, is_show: bool, id: i64) -> Result<Option<Arc<Film>>> {
    let sql = "SELECT film FROM titles WHERE kind = ? AND id = ?";
    let film: Option<String> = cache.query_row(sql, params![kind(is_show), id], |r| r.get(0)).optional()?;
    Ok(film.and_then(|f| serde_json::from_str(&f).ok()).map(Arc::new))
}

/// Keeps which films an item could be, none when there's nothing like it.
fn keep_search(cache: &Connection, lookup: &Lookup, films: &[Film], now: i64) -> Result<()> {
    films.iter().try_for_each(|f| keep_film(cache, f, now))?;
    let ids: Vec<u64> = films.iter().map(|f| f.id).collect();
    cache.execute(
        "INSERT OR REPLACE INTO searches(item, asked, searched, films) VALUES (?,?,?,?)",
        params![lookup.item.to_string(), lookup.asked(), now, serde_json::to_string(&ids)?],
    )?;
    Ok(())
}

fn write_match(db: &Connection, item: ItemId, film: Option<u64>, chosen: bool) -> Result<()> {
    db.execute(
        "INSERT OR REPLACE INTO matches(item, film, chosen) VALUES (?,?,?)",
        params![item.to_string(), film.map(|id| id as i64), chosen],
    )?;
    Ok(())
}

impl Library {
    /// The matches of every item, or of one. Items without any aren't in it.
    pub(super) fn read_matches(&self, only: Option<&str>) -> Result<HashMap<String, Match>> {
        let mut stmt = self.db.prepare("SELECT id FROM items WHERE type = 'show'")?;
        let shows = stmt.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<HashSet<String>>>()?;
        let mut out = HashMap::new();
        let mut stmt = self.cache.prepare("SELECT item, films FROM searches WHERE ?1 IS NULL OR item = ?1")?;
        let mut rows = stmt.query([only])?;
        while let Some(row) = rows.next()? {
            let item: String = row.get(0)?;
            let ids: Vec<i64> = serde_json::from_str(&row.get::<_, String>(1)?)?;
            let mut films = Vec::new();
            for id in &ids {
                films.extend(read_film(&self.cache, shows.contains(&item), *id)?);
            }
            let found = match (ids.is_empty(), films.is_empty()) {
                (true, _) => Match::NotFound,
                // They were kept as long as they can be. It's looked up again.
                (false, true) => Match::Unknown,
                (false, false) => Match::Unsure(films),
            };
            out.insert(item, found);
        }
        let mut stmt = self.db.prepare("SELECT item, film, chosen FROM matches WHERE ?1 IS NULL OR item = ?1")?;
        let mut rows = stmt.query([only])?;
        while let Some(row) = rows.next()? {
            let item: String = row.get(0)?;
            let is_show = shows.contains(&item);
            let found = match row.get::<_, Option<i64>>(1)? {
                Some(id) => {
                    let film = read_film(&self.cache, is_show, id)?;
                    let film = film.unwrap_or_else(|| Arc::new(Film { id: id as u64, is_show, ..Film::default() }));
                    Match::Film { film, chosen: row.get(2)? }
                }
                None => Match::Refused,
            };
            out.insert(item, found);
        }
        Ok(out)
    }

    /// The movies to look up: new ones, ones that weren't found and have changed or waited long
    /// enough, and ones whose film was fetched a while ago.
    pub fn due(&self) -> Result<Vec<Lookup>> {
        self.due_at(unix_now())
    }

    pub(super) fn due_at(&self, now: i64) -> Result<Vec<Lookup>> {
        let mut fetched = self.cache.prepare("SELECT 1 FROM titles WHERE kind = ? AND id = ? AND fetched >= ?")?;
        let mut searched =
            self.cache.prepare("SELECT 1 FROM searches WHERE item = ? AND asked = ? AND searched >= ?")?;
        let mut out = Vec::new();
        for item in self.items.iter().filter(|i| i.item_type.is_on_tmdb()) {
            let mut lookup = self.lookup(item);
            let is_done = match &item.matched {
                Match::Refused => true,
                Match::Unknown => false,
                Match::Film { film, .. } => {
                    lookup.tmdb = Some(film.id);
                    // Someone with a new season wants it sooner than the show would be fetched again.
                    let keeps = if film.is_behind(&lookup.episodes) { BEHIND } else { REFRESH };
                    let is_kept = fetched.exists(params![kind(film.is_show), film.id as i64, now - keeps])?;
                    is_kept && !film.lacks(&lookup.episodes)
                }
                Match::NotFound | Match::Unsure(_) => {
                    searched.exists(params![item.id.to_string(), lookup.asked(), now - RETRY])?
                }
            };
            if !is_done {
                out.push(lookup);
            }
        }
        Ok(out)
    }

    /// Keeps what came of looking items up. One a person has decided about in the meantime stays
    /// as they said.
    pub fn answer(&mut self, answers: &[(Lookup, Answer)]) -> Result<()> {
        self.answer_at(answers, unix_now())
    }

    pub(super) fn answer_at(&mut self, answers: &[(Lookup, Answer)], now: i64) -> Result<()> {
        let cache = self.cache.transaction()?;
        let tx = self.db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        for (lookup, answer) in answers {
            let item = lookup.item.to_string();
            let read = |r: &rusqlite::Row| Ok((r.get::<_, Option<i64>>(0)?, r.get::<_, bool>(1)?));
            let known = tx.query_row("SELECT film, chosen FROM matches WHERE item = ?", [&item], read).optional()?;
            let asked = lookup.tmdb.map(|id| id as i64);
            // A film a person chose only changes when TMDB hasn't got it any more.
            let is_decided = known.is_some_and(|(film, chosen)| chosen && (film.is_none() || film != asked));
            let is_there: bool =
                tx.query_row("SELECT EXISTS (SELECT 1 FROM items WHERE id = ?)", [&item], |r| r.get(0))?;
            if is_decided || !is_there {
                continue;
            }
            let possible = match answer {
                Answer::Sure(film) => {
                    keep_film(&cache, film, now)?;
                    cache.execute("DELETE FROM searches WHERE item = ?", [&item])?;
                    let is_chosen = known == Some((Some(film.id as i64), true));
                    write_match(&tx, lookup.item, Some(film.id), is_chosen)?;
                    continue;
                }
                Answer::Unsure(films) => films.as_slice(),
                Answer::Nothing => &[],
            };
            tx.execute("DELETE FROM matches WHERE item = ?", [&item])?;
            keep_search(&cache, lookup, possible, now)?;
        }
        // The cache goes first. If the other fails, the items are only looked up again.
        cache.commit()?;
        tx.commit()?;
        self.reload()
    }

    /// Makes an item this film, because a person said so.
    pub fn choose(&mut self, item: ItemId, film: &Film) -> Result<()> {
        if self.item(item).is_none_or(|i| (i.item_type == ItemType::Show) != film.is_show) {
            return Err("A film can't be a show.".into());
        }
        keep_film(&self.cache, film, unix_now())?;
        write_match(&self.db, item, Some(film.id), true)?;
        self.refresh(item)
    }

    /// Leaves an item without a film, because a person said so. It isn't looked up again.
    pub fn refuse(&mut self, item: ItemId) -> Result<()> {
        write_match(&self.db, item, None, true)?;
        self.refresh(item)
    }

    /// Forgets which film an item is, so it's looked up again.
    pub fn forget_match(&mut self, item: ItemId) -> Result<()> {
        self.db.execute("DELETE FROM matches WHERE item = ?", [item.to_string()])?;
        self.cache.execute("DELETE FROM searches WHERE item = ?", [item.to_string()])?;
        self.refresh(item)
    }
}

impl Library {
    fn lookup(&self, item: &Item) -> Lookup {
        let mut lookup = Lookup::new(item);
        for episode in self.children(item) {
            let number = |id: &str| match episode.value(id) {
                Value::Number(n) => Some(*n as u32),
                _ => None,
            };
            if let Some(n) = number(id::EPISODE) {
                lookup.episodes.push((number(id::SEASON), n));
                let seconds = episode.main_file().and_then(|f| f.seconds);
                lookup.lengths.push(seconds.unwrap_or_default() / 60.0);
            }
        }
        lookup
    }
}

impl Lookup {
    /// What an item says about itself. Only of use before it's matched: after, that's the film.
    fn new(item: &Item) -> Lookup {
        let first = |id: &str| item.value(id).texts().first().cloned();
        let year = match item.value(id::YEAR) {
            Value::Number(n) => Some(*n as u32),
            _ => None,
        };
        let mut lengths: Vec<f64> = item.files.iter().filter_map(|f| f.seconds).map(|s| s / 60.0).collect();
        if lengths.len() > 1 {
            lengths.push(lengths.iter().sum());
        }
        // A file's name and the two folders it's in.
        let near = |f: &crate::item::File| -> Vec<String> {
            f.path.iter().rev().take(3).map(|p| p.to_string_lossy().into_owned()).collect()
        };
        Lookup {
            item: item.id,
            kind: item.item_type,
            episodes: Vec::new(),
            title: item.title().to_owned(),
            year,
            lengths,
            directors: item.value(id::DIRECTOR).texts().to_vec(),
            places: item.files.iter().flat_map(near).collect(),
            imdb: first(id::IMDB),
            tmdb: first(id::TMDB).and_then(|id| id.parse().ok()),
        }
    }
}
