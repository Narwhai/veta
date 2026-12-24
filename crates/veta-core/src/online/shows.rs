//! Shows on TMDB: their seasons and episodes, and deciding which one a folder of episodes is.

use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

use super::matching::{Alike, Evidence, Says, Way, compare_titles, compare_years, item_titles, sure, unsure};
use super::tmdb::{Hit, details, text};
use super::{Answer, Film, Lookup, Tmdb, Trouble};
use crate::item::Metadata;
use crate::property::id;

/// How many seasons TMDB gives in one answer.
const AT_ONCE: usize = 20;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Season {
    /// 0 is for specials.
    pub number: u32,
    /// How many episodes it has, whether or not they've been fetched.
    pub count: u32,
    /// `None` until they're needed: long shows have hundreds.
    pub episodes: Option<Vec<Aired>>,
}

/// An episode, as TMDB describes it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Aired {
    pub number: u32,
    pub title: String,
    /// `YYYY-MM-DD`.
    pub released: Option<String>,
    pub minutes: Option<u32>,
    pub overview: String,
    pub still: Option<String>,
}

impl Aired {
    /// As an episode's values. `season` is the one TMDB has it in.
    pub(crate) fn metadata(&self, season: u32) -> Metadata {
        let mut out = Metadata::new();
        let mut set = |id: &str, value: String| {
            if !value.trim().is_empty() {
                out.insert(id.into(), vec![value]);
            }
        };
        // Untitled ones are called by their number, which says less than the file does.
        if self.title != format!("Episode {}", self.number) {
            set(id::TITLE, self.title.clone());
        }
        set(id::SEASON, season.to_string());
        set(id::EPISODE, self.number.to_string());
        set(id::DESCRIPTION, self.overview.clone());
        let released = self.released.clone().unwrap_or_default();
        set(id::YEAR, released.get(..4).unwrap_or_default().to_owned());
        set(id::RELEASED, released);
        out
    }
}

/// An episode as a file has it: its season, when the name says, and its number.
pub type Place = (Option<u32>, u32);

impl Film {
    /// An episode of a show, and the season it's in. Anime often counts through all the seasons:
    /// its 27th can be the 2nd of season 3.
    pub fn episode(&self, season: Option<u32>, number: u32) -> Option<(u32, &Aired)> {
        let within = |season: u32, number: u32| {
            let season = self.seasons.iter().find(|s| s.number == season)?;
            Some((season.number, season.episodes.as_ref()?.iter().find(|e| e.number == number)?))
        };
        if let Some(found) = season.and_then(|s| within(s, number)) {
            return Some(found);
        }
        // Everything in one long season is counted through too.
        if !matches!(season, None | Some(1)) {
            return None;
        }
        // Some shows' numbers go on from season to season on TMDB as well.
        let is_counted_on =
            |s: &&Season| s.number > 1 && s.episodes.iter().flatten().all(|e| e.number > s.count.min(1));
        let long = self.seasons.iter().filter(is_counted_on).find_map(|s| within(s.number, number));
        if long.is_some() {
            return long;
        }
        let mut left = number;
        for season in self.seasons.iter().filter(|s| s.number > 0) {
            if left <= season.count {
                return within(season.number, left);
            }
            left -= season.count;
        }
        None
    }

    /// The seasons these episodes could be in: their own, or any when they're counted through.
    fn seasons_of(&self, places: &[Place]) -> Vec<u32> {
        let own = |(season, number): &Place| {
            let season = self.seasons.iter().find(|s| Some(s.number) == *season)?;
            (season.number != 1 || *number <= season.count || self.seasons.len() == 1).then_some(season.number)
        };
        let is_unknown = |(season, _): &Place| season.is_some_and(|n| n != 1);
        let mut wanted: Vec<u32> = Vec::new();
        for place in places {
            match own(place) {
                Some(season) => wanted.push(season),
                None if is_unknown(place) => {}
                None => wanted.extend(self.seasons.iter().map(|s| s.number).filter(|n| *n > 0)),
            }
        }
        wanted.sort_unstable();
        wanted.dedup();
        wanted
    }

    /// Whether a season one of these is in has yet to be fetched.
    pub(crate) fn lacks(&self, places: &[Place]) -> bool {
        let is_fetched = |n: u32| self.seasons.iter().any(|s| s.number == n && s.episodes.is_some());
        self.seasons_of(places).into_iter().any(|n| !is_fetched(n))
    }

    /// Whether some of these are in a season TMDB didn't have when this was fetched.
    pub(crate) fn is_behind(&self, places: &[Place]) -> bool {
        places.iter().any(|(season, _)| season.is_some_and(|n| self.seasons.iter().all(|s| s.number != n)))
    }
}

impl Tmdb {
    /// Shows by name, the likeliest first.
    fn search_shows(&self, title: &str, year: Option<u32>) -> Result<Vec<Hit>, Trouble> {
        let year = year.map(|y| y.to_string());
        let mut params = vec![("query", title), ("include_adult", "false")];
        params.extend(year.as_deref().map(|y| ("first_air_date_year", y)));
        let Some(answer) = self.get("/search/tv", &params)? else { return Ok(Vec::new()) };
        Ok(answer["results"].as_array().into_iter().flatten().filter_map(Hit::read).collect())
    }

    /// A show's details, with the seasons these episodes are in, or `None` when there's no such
    /// show. The titles are every one it has gone by.
    pub(super) fn show(&self, id: u64, places: &[Place]) -> Result<Option<(Film, Vec<String>)>, Trouble> {
        let path = format!("/tv/{id}");
        let more = [("append_to_response", "aggregate_credits,alternative_titles,translations,external_ids")];
        let Some((mut show, titles)) = self.get(&path, &more)?.as_ref().and_then(show) else { return Ok(None) };
        for some in show.seasons_of(places).chunks(AT_ONCE) {
            let named = some.iter().map(|n| format!("season/{n}")).collect::<Vec<_>>().join(",");
            let Some(answer) = self.get(&path, &[("append_to_response", &named)])? else { continue };
            for season in show.seasons.iter_mut().filter(|s| some.contains(&s.number)) {
                season.episodes = Some(episodes(&answer[format!("season/{}", season.number)]));
            }
        }
        Ok(Some((show, titles)))
    }

    /// Shows to choose from for a title a person typed.
    pub(super) fn find_shows(&self, title: &str, year: Option<u32>) -> Result<Vec<u64>, Trouble> {
        let mut found = self.search_shows(title, year)?;
        if found.is_empty() && year.is_some() {
            found = self.search_shows(title, None)?;
        }
        Ok(found.into_iter().map(|hit| hit.id).collect())
    }
}

fn episodes(season: &Json) -> Vec<Aired> {
    let read = |e: &Json| {
        Some(Aired {
            number: e["episode_number"].as_u64()?.try_into().ok()?,
            title: text(&e["name"]).unwrap_or_default(),
            released: text(&e["air_date"]),
            minutes: e["runtime"].as_u64().filter(|m| *m > 0).and_then(|m| m.try_into().ok()),
            overview: text(&e["overview"]).unwrap_or_default(),
            still: text(&e["still_path"]),
        })
    };
    season["episodes"].as_array().into_iter().flatten().filter_map(read).collect()
}

fn show(json: &Json) -> Option<(Film, Vec<String>)> {
    let (mut show, titles) = details(json)?;
    show.is_show = true;
    let read = |s: &Json| {
        let number = |key: &str| u32::try_from(s[key].as_u64()?).ok();
        Some(Season { number: number("season_number")?, count: number("episode_count")?, episodes: None })
    };
    show.seasons = json["seasons"].as_array().into_iter().flatten().filter_map(read).collect();
    show.seasons.sort_by_key(|s| s.number);
    Some((show, titles))
}

/// Looks up which show some episodes are from. Many share a name, so the episodes have to be
/// there and about as long.
pub(super) fn look_up(tmdb: &Tmdb, item: &Lookup) -> Result<Answer, Trouble> {
    if let Some((show, _)) = item.tmdb.map_or(Ok(None), |id| tmdb.show(id, &item.episodes))? {
        return Ok(Answer::Sure(Box::new(show)));
    }
    let titles: Vec<String> = item_titles(&item.title).into_iter().map(|t| t.text).take(3).collect();
    let (mut found, mut seen) = (Vec::new(), Vec::new());
    for way in [Way::Year, Way::AnyYear] {
        let year = if way == Way::Year { item.year } else { None };
        if way == Way::Year && year.is_none() {
            continue;
        }
        let mut hits = Vec::new();
        for title in &titles {
            hits.extend(tmdb.search_shows(title, year)?);
        }
        for id in item.likeliest(hits, way, &mut seen) {
            if let Some((show, titles)) = tmdb.show(id, &item.episodes)? {
                found.push((compare(item, &show, &titles), show));
            }
        }
        if let Some(at) = sure(&found, is_sure) {
            return Ok(Answer::Sure(Box::new(found.swap_remove(at).1)));
        }
    }
    Ok(unsure(found, |e| e.title >= Alike::Close && e.length > Says::No))
}

fn is_sure(evidence: Evidence) -> bool {
    evidence.title >= Alike::Same && evidence.year >= Says::Nothing && evidence.length >= Says::Nearly
}

fn compare(item: &Lookup, show: &Film, titles: &[String]) -> Evidence {
    let aired: Vec<Option<&Aired>> =
        item.episodes.iter().map(|(season, number)| Some(show.episode(*season, *number)?.1)).collect();
    let missing = aired.iter().filter(|a| a.is_none()).count();
    // How far each is from as long as it should be, as a part of that.
    let mut off: Vec<f64> = item
        .lengths
        .iter()
        .zip(&aired)
        // 0 when a file couldn't be measured.
        .filter(|(length, _)| **length > 0.0)
        .filter_map(|(length, aired)| Some((length, f64::from((*aired)?.minutes?))))
        .map(|(length, minutes)| (length - minutes).abs() / minutes.max(10.0))
        .collect();
    off.sort_by(f64::total_cmp);
    let length = match (missing, off.get(off.len() / 2)) {
        (n, _) if n == aired.len() && n > 0 => Says::No,
        // Without its adverts, an hour's episode is 42 minutes.
        (0, Some(off)) if *off > 0.4 => Says::Doubtful,
        (0, Some(off)) if *off <= 0.12 => Says::Yes,
        (0, _) => Says::Nearly,
        _ => Says::Doubtful,
    };
    Evidence {
        title: compare_titles(&item.title, titles, &[]),
        director: Says::Nothing,
        year: compare_years(item.year, show.year()),
        length,
    }
}

#[cfg(test)]
mod tests {
    use super::super::tmdb::tests::Server;
    use super::*;
    use crate::item::ItemId;
    use crate::property::ItemType;

    fn season(number: u32, first: u32, count: u32) -> Season {
        let aired = |n| Aired { number: n, title: format!("Part {n}"), minutes: Some(24), ..Aired::default() };
        Season { number, count, episodes: Some((first..first + count).map(aired).collect()) }
    }

    fn at(show: &Film, season: Option<u32>, number: u32) -> Option<(u32, u32)> {
        show.episode(season, number).map(|(season, aired)| (season, aired.number))
    }

    #[test]
    fn episodes_are_found_however_they_are_counted() {
        let show = Film { seasons: vec![season(0, 1, 2), season(1, 1, 12), season(2, 1, 13)], ..Film::default() };
        assert_eq!(at(&show, Some(2), 3), Some((2, 3)));
        assert_eq!(at(&show, None, 3), Some((1, 3)));
        assert_eq!(at(&show, None, 15), Some((2, 3)), "through the seasons");
        assert_eq!(at(&show, Some(1), 15), Some((2, 3)), "or as if there were only one");
        assert_eq!(at(&show, Some(2), 15), None);
        assert_eq!((at(&show, None, 26), at(&show, Some(0), 2)), (None, Some((0, 2))));
        // TMDB itself doesn't start again.
        let long = Film { seasons: vec![season(1, 1, 61), season(2, 62, 16), season(3, 78, 14)], ..Film::default() };
        assert_eq!((at(&long, None, 80), at(&long, None, 5)), (Some((3, 80)), Some((1, 5))));
    }

    #[test]
    fn only_the_seasons_someone_has_are_fetched() {
        let mut show = Film { seasons: vec![season(1, 1, 12), season(2, 1, 13)], ..Film::default() };
        show.seasons.iter_mut().for_each(|s| s.episodes = None);
        assert_eq!(show.seasons_of(&[(Some(2), 1), (Some(2), 2)]), [2]);
        assert_eq!(show.seasons_of(&[(None, 1)]), [1, 2]);
        assert_eq!(show.seasons_of(&[(Some(1), 14)]), [1, 2], "it must be counted through");
        assert_eq!(show.seasons_of(&[(Some(7), 1)]), Vec::<u32>::new());
        assert!(show.lacks(&[(Some(1), 1)]) && show.is_behind(&[(Some(7), 1)]) && !show.is_behind(&[(None, 1)]));
    }

    fn lookup(title: &str, year: Option<u32>, length: f64) -> Lookup {
        Lookup {
            item: ItemId::new(),
            kind: ItemType::Show,
            title: title.into(),
            year,
            lengths: vec![length; 2],
            directors: vec![],
            places: vec![],
            imdb: None,
            tmdb: None,
            episodes: vec![(Some(1), 1), (Some(1), 2)],
        }
    }

    fn show_json(id: u64, name: &str, year: u32, count: u32) -> String {
        serde_json::json!({
            "id": id, "name": name, "original_name": name, "original_language": "zh", "first_air_date": format!("{year}-12-27"),
            "seasons": [{ "season_number": 1, "episode_count": count }], "networks": [{ "name": "CCTV-8" }],
            "created_by": [{ "id": 12453, "name": "Wong Kar-wai" }], "external_ids": { "imdb_id": "tt1" },
            "aggregate_credits": { "cast": [{ "id": 1, "name": "Hu Ge", "order": 0, "roles": [{ "character": "A Bao" }] }],
                "crew": [{ "id": 2, "name": "Someone", "jobs": [{ "job": "Writer", "episode_count": 3 }] }] },
            "alternative_titles": { "results": [{ "iso_3166_1": "CN", "title": "Fan Hua" }] },
        })
        .to_string()
    }

    fn season_json(minutes: u32) -> String {
        let episode = |n: u32| serde_json::json!({ "episode_number": n, "name": format!("Episode {n}"), "runtime": minutes, "air_date": "2023-12-27", "still_path": format!("/s{n}.jpg") });
        serde_json::json!({ "season/1": { "episodes": [episode(1), episode(2)] } }).to_string()
    }

    #[test]
    fn a_show_is_told_from_another_of_the_same_name_by_its_episodes() {
        let hits = r#"{"results":[{"id":1,"name":"Blossoms Shanghai","first_air_date":"1999-01-01"},{"id":2,"name":"Blossoms Shanghai","first_air_date":"2023-12-27"}]}"#;
        let server = Server::start(vec![
            ("/search/tv", 200, hits.into()),
            ("/tv/1?append_to_response=season%2F1", 200, season_json(10)),
            ("/tv/1", 200, show_json(1, "Blossoms Shanghai", 1999, 2)),
            ("/tv/2?append_to_response=season%2F1", 200, season_json(46)),
            ("/tv/2", 200, show_json(2, "Blossoms Shanghai", 2023, 30)),
        ]);
        let answer = look_up(&server.client("k"), &lookup("Blossoms Shanghai", None, 45.0)).unwrap();
        let Answer::Sure(show) = answer else { panic!("{answer:?}") };
        assert_eq!((show.id, show.url().as_str()), (2, "https://www.themoviedb.org/tv/2"));
        let meta = show.metadata(Default::default());
        let get = |id: &str| meta.get(id).map(|v| v.join("+")).unwrap_or_default();
        assert_eq!((get(id::CREATOR), get(id::CAST)), ("Wong Kar-wai".into(), "Hu Ge".into()));
        assert_eq!(
            (get(id::STUDIO), get(id::WRITER), get(id::IMDB)),
            ("CCTV-8".into(), "Someone".into(), "tt1".into())
        );
        let (season, aired) = show.episode(Some(1), 2).unwrap();
        let meta = aired.metadata(season);
        assert_eq!(meta.get(id::RELEASED).unwrap(), &["2023-12-27"]);
        assert!(!meta.contains_key(id::TITLE), "“Episode 2” is no title");
        // Neither has a 45th episode, so there's nothing to go by.
        let none = Lookup { episodes: vec![(Some(4), 1)], ..lookup("Blossoms Shanghai", None, 45.0) };
        assert_eq!(look_up(&server.client("k"), &none), Ok(Answer::Nothing));
        // By another of its names.
        let other = look_up(&server.client("k"), &lookup("Fan Hua", None, 45.0)).unwrap();
        assert!(matches!(other, Answer::Sure(show) if show.id == 2));
    }
}
