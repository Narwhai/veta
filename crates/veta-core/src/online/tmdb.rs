//! TMDB's API (<https://developer.themoviedb.org>): searching for films, their details, and their
//! pictures.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::Value as Json;

use super::{Credit, Film, Role};
use crate::extract::language;
use crate::property::ItemType;

const API: &str = "https://api.themoviedb.org/3";
const PICTURES: &str = "https://image.tmdb.org/t/p";
const TIMEOUT: Duration = Duration::from_secs(20);
/// The least time between two requests. TMDB asks for no more than about 40 a second.
const PACE: Duration = Duration::from_millis(40);
/// How often a request that was told to wait is tried again.
const TRIES: u32 = 4;
const LARGEST: u64 = 8 * 1024 * 1024;
/// How many films a search by hand offers.
const OFFERED: usize = 10;
/// How many of a film's actors are kept, in the order they're billed.
const CAST: usize = 40;

/// Why TMDB didn't answer.
#[derive(Clone, Debug, PartialEq)]
pub enum Trouble {
    /// The key isn't accepted, so no other request will be either.
    Key(String),
    /// It can't be reached, or isn't well. Worth trying later.
    Away(String),
}

impl std::fmt::Display for Trouble {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (Trouble::Key(why) | Trouble::Away(why)) = self;
        f.write_str(why)
    }
}

impl std::error::Error for Trouble {}

/// How large a picture to fetch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Size {
    /// 500 pixels wide, for a poster.
    Poster,
    /// 780 pixels wide, for a scene.
    Scene,
    /// 300 pixels wide, for an episode in a list.
    Still,
    /// 154 pixels wide, for a list to choose from.
    Small,
}

impl Size {
    pub(crate) fn code(self) -> &'static str {
        match self {
            Size::Poster => "w500",
            Size::Scene => "w780",
            Size::Still => "w300",
            Size::Small => "w154",
        }
    }
}

/// A connection to TMDB. Threads can share one, and their requests are spaced out together.
pub struct Tmdb {
    agent: ureq::Agent,
    key: String,
    api: String,
    pictures: String,
    /// When the next request may go.
    next: Mutex<Instant>,
}

impl Tmdb {
    /// Takes either of the two keys TMDB gives: the short API key or the long access token.
    pub fn new(key: &str) -> Tmdb {
        Tmdb::at(key, API, PICTURES)
    }

    /// One at other addresses, for a stand-in in tests.
    pub fn at(key: &str, api: &str, pictures: &str) -> Tmdb {
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(TIMEOUT))
            .http_status_as_error(false)
            .user_agent(concat!("Veta/", env!("CARGO_PKG_VERSION")))
            .build()
            .into();
        let (api, pictures) = (api.to_owned(), pictures.to_owned());
        Tmdb { agent, key: key.trim().to_owned(), api, pictures, next: Mutex::new(Instant::now()) }
    }

    /// Whether the key works.
    pub fn check(&self) -> Result<(), Trouble> {
        self.get("/configuration", &[]).map(|_| ())
    }

    /// The film's details, or `None` when there's no such film. The titles are every one it has
    /// gone by, for matching.
    pub(super) fn film(&self, id: u64) -> Result<Option<(Film, Vec<String>)>, Trouble> {
        let more = [("append_to_response", "credits,alternative_titles,translations,release_dates")];
        Ok(self.get(&format!("/movie/{id}"), &more)?.as_ref().and_then(details))
    }

    /// Films by title, the likeliest first.
    pub(super) fn search(&self, title: &str, year: Option<u32>, adult: bool) -> Result<Vec<Hit>, Trouble> {
        let year = year.map(|y| y.to_string());
        let mut params = vec![("query", title), ("include_adult", if adult { "true" } else { "false" })];
        params.extend(year.as_deref().map(|y| ("year", y)));
        let Some(answer) = self.get("/search/movie", &params)? else { return Ok(Vec::new()) };
        Ok(answer["results"].as_array().into_iter().flatten().filter_map(Hit::read).collect())
    }

    /// What the people called this directed.
    pub(super) fn directed_by(&self, name: &str) -> Result<Vec<Hit>, Trouble> {
        let Some(answer) = self.get("/search/person", &[("query", name)])? else { return Ok(Vec::new()) };
        let is_director = |p: &&Json| p["known_for_department"] == "Directing";
        let people = answer["results"].as_array().into_iter().flatten().filter(is_director);
        let mut films = Vec::new();
        for id in people.filter_map(|p| p["id"].as_u64()).take(2) {
            let Some(credits) = self.get(&format!("/person/{id}/movie_credits"), &[])? else { continue };
            let crew = credits["crew"].as_array().into_iter().flatten().filter(|c| c["job"] == "Director");
            films.extend(crew.filter_map(Hit::read));
        }
        Ok(films)
    }

    /// Films or shows to choose from for what a person typed: a title, one with its year, a link
    /// to its page, or its IMDb ID.
    pub fn find(&self, typed: &str, kind: ItemType) -> Result<Vec<Film>, Trouble> {
        let is_show = kind == ItemType::Show;
        let ids: Vec<u64> = match Typed::read(typed) {
            Typed::Tmdb(id) => vec![id],
            Typed::Imdb(id) => self.by_imdb(&id, kind)?.into_iter().collect(),
            Typed::Title(title, year) if is_show => self.find_shows(&title, year)?,
            Typed::Title(title, year) => {
                let mut found = self.search(&title, year, false)?;
                if found.is_empty() && year.is_some() {
                    // The number may be in the title, or the year wrong.
                    found = self.search(typed.trim(), None, false)?;
                    found.extend(self.search(&title, None, false)?);
                }
                if found.is_empty() {
                    found = self.search(&title, year, true)?;
                }
                let mut ids: Vec<u64> = found.into_iter().map(|hit| hit.id).collect();
                let mut seen = std::collections::HashSet::new();
                ids.retain(|id| seen.insert(*id));
                ids
            }
        };
        let mut films = Vec::new();
        for id in ids.into_iter().take(OFFERED) {
            let found = if is_show { self.show(id, &[])? } else { self.film(id)? };
            films.extend(found.map(|(film, _)| film));
        }
        Ok(films)
    }

    pub(super) fn by_imdb(&self, imdb: &str, kind: ItemType) -> Result<Option<u64>, Trouble> {
        // It goes in the address, so only what an IMDb ID can be.
        if !imdb.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Ok(None);
        }
        let answer = self.get(&format!("/find/{imdb}"), &[("external_source", "imdb_id")])?;
        let results = if kind == ItemType::Show { "tv_results" } else { "movie_results" };
        Ok(answer.and_then(|a| a[results][0]["id"].as_u64()))
    }

    /// A picture's bytes, or `None` when it's gone. It needs no key.
    pub fn picture(&self, path: &str, size: Size) -> Result<Option<Vec<u8>>, Trouble> {
        let name = path.trim_start_matches('/');
        if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-')) {
            return Ok(None);
        }
        let url = format!("{}/{}/{name}", self.pictures, size.code());
        let mut response = self.agent.get(&url).call().map_err(away)?;
        match response.status().as_u16() {
            200 => response.body_mut().with_config().limit(LARGEST).read_to_vec().map(Some).map_err(away),
            404 => Ok(None),
            status => Err(Trouble::Away(format!("TMDB's pictures answered with an error ({status})."))),
        }
    }

    /// Asks the API. `None` when there's no such thing.
    pub(super) fn get(&self, path: &str, params: &[(&str, &str)]) -> Result<Option<Json>, Trouble> {
        for attempt in 1.. {
            self.wait_for_turn();
            let mut request = self.agent.get(format!("{}{path}", self.api)).query("language", "en-US");
            for (name, value) in params {
                request = request.query(*name, *value);
            }
            // The token has dots in it and the short key doesn't.
            request = match self.key.contains('.') {
                true => request.header("Authorization", format!("Bearer {}", self.key)),
                false => request.query("api_key", &self.key),
            };
            let mut response = request.call().map_err(away)?;
            let status = response.status().as_u16();
            let wait = response.headers().get("retry-after").and_then(|v| v.to_str().ok()?.parse::<u64>().ok());
            let body = response.body_mut().with_config().limit(LARGEST).read_to_string().map_err(away)?;
            match status {
                200 => {
                    let unreadable = |_| Trouble::Away("TMDB's answer couldn't be read.".into());
                    return serde_json::from_str(&body).map(Some).map_err(unreadable);
                }
                401 => return Err(Trouble::Key("TMDB doesn't accept this key.".into())),
                404 => return Ok(None),
                429 if attempt < TRIES => std::thread::sleep(Duration::from_secs(wait.unwrap_or(2).clamp(1, 15))),
                500.. if attempt < TRIES => std::thread::sleep(Duration::from_secs(u64::from(attempt))),
                429 => return Err(Trouble::Away("TMDB asked for fewer requests. Try again in a while.".into())),
                _ => return Err(Trouble::Away(format!("TMDB answered with an error ({status})."))),
            }
        }
        unreachable!("every attempt returns or tries again")
    }

    /// Holds the thread until its request can go, a little after the one before.
    fn wait_for_turn(&self) {
        let mut next = self.next.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        let turn = (*next).max(now);
        *next = turn + PACE;
        drop(next);
        std::thread::sleep(turn - now);
    }
}

/// A film in a list, which has less about it than its page.
pub(super) struct Hit {
    pub id: u64,
    pub year: Option<u32>,
    pub titles: [String; 2],
}

impl Hit {
    pub(super) fn read(json: &Json) -> Option<Hit> {
        let either = |film: &str, show: &str| json[film].as_str().or(json[show].as_str()).unwrap_or_default();
        let year = either("release_date", "first_air_date").get(..4).and_then(|y| y.parse().ok());
        let titles = [either("title", "name"), either("original_title", "original_name")];
        Some(Hit { id: json["id"].as_u64()?, year, titles: titles.map(str::to_owned) })
    }
}

#[derive(Debug, PartialEq)]
enum Typed {
    Title(String, Option<u32>),
    Tmdb(u64),
    Imdb(String),
}

impl Typed {
    fn read(typed: &str) -> Typed {
        let typed = typed.trim();
        let link = |kind: &str| typed.split_once(&format!("themoviedb.org/{kind}/"));
        if let Some((_, rest)) = link("movie").or_else(|| link("tv")) {
            let end = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
            if let Ok(id) = rest[..end].parse() {
                return Typed::Tmdb(id);
            }
        }
        let is_imdb =
            |w: &&str| w.strip_prefix("tt").is_some_and(|n| n.len() >= 7 && n.bytes().all(|b| b.is_ascii_digit()));
        if let Some(id) = typed.split(['/', ' ', '?']).find(is_imdb) {
            return Typed::Imdb(id.to_owned());
        }
        if let Some((title, last)) = typed.rsplit_once(' ')
            && let Ok(year @ 1880..=2100) = last.trim_matches(['(', ')', '[', ']']).parse()
        {
            return Typed::Title(title.trim().to_owned(), Some(year));
        }
        Typed::Title(typed.to_owned(), None)
    }
}

/// The kind of failure, never the address: the key can be in it.
fn away(e: ureq::Error) -> Trouble {
    Trouble::Away(match e {
        ureq::Error::Timeout(_) => "TMDB took too long to answer.".into(),
        ureq::Error::HostNotFound | ureq::Error::ConnectionFailed | ureq::Error::Io(_) => {
            "TMDB can't be reached. Is this computer online?".into()
        }
        _ => "The connection to TMDB failed.".into(),
    })
}

/// When it was first shown anywhere. TMDB's own date is often when it came out in cinemas, a year
/// or two after the festival people date it by.
fn first_shown(json: &Json) -> Option<String> {
    let countries = json["release_dates"]["results"].as_array().into_iter().flatten();
    let dates = countries.flat_map(|c| c["release_dates"].as_array().into_iter().flatten());
    let dates = dates.map(|d| &d["release_date"]).chain([&json["release_date"], &json["first_air_date"]]);
    dates.filter_map(|d| d.as_str()?.get(..10)).min().map(str::to_owned)
}

/// What's spoken, the language it was made in first, by the names files' languages have here.
fn languages(json: &Json) -> Vec<String> {
    let spoken =
        json["spoken_languages"].as_array().into_iter().flatten().map(|l| (&l["iso_639_1"], &l["english_name"]));
    let mut out: Vec<String> = Vec::new();
    for (code, name) in std::iter::once((&json["original_language"], &Json::Null)).chain(spoken) {
        let named = match code.as_str().unwrap_or_default() {
            // TMDB's own code for it, and "no language" for silent films.
            "cn" => Some("Cantonese".to_owned()),
            "xx" | "" => None,
            code => match (language::name(code), name.as_str()) {
                // Ours is only the code when it isn't in the table.
                (Some(ours), Some(theirs)) if ours.eq_ignore_ascii_case(code) => Some(theirs.to_owned()),
                (ours, _) => ours,
            },
        };
        out.extend(named.filter(|n| !out.contains(n)));
    }
    out
}

pub(super) fn text(v: &Json) -> Option<String> {
    v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned)
}

/// Reads a film's details or a show's, and every title it has gone by. The two differ in what a
/// few things are called.
pub(super) fn details(json: &Json) -> Option<(Film, Vec<String>)> {
    let names = |list: &Json, key: &str| -> Vec<String> {
        list.as_array().into_iter().flatten().filter_map(|v| text(&v[key])).collect()
    };
    let either = |film: &str, show: &str| text(&json[film]).or_else(|| text(&json[show]));
    let title = either("title", "name").or_else(|| either("original_title", "original_name"))?;
    let mut credits = Vec::new();
    let mut add = |person: &Json, role: Role| {
        if let (Some(id), Some(name)) = (person["id"].as_u64(), text(&person["name"])) {
            credits.push(Credit { person: id, name, role, character: None });
        }
    };
    json["created_by"].as_array().into_iter().flatten().for_each(|p| add(p, Role::Creator));
    for all in [&json["credits"], &json["aggregate_credits"]] {
        for person in all["crew"].as_array().into_iter().flatten() {
            // A show's people have a list of what they did.
            let jobs = person["jobs"].as_array().into_iter().flatten().map(|j| &j["job"]);
            for job in jobs.chain([&person["job"]]).filter_map(Json::as_str) {
                match job {
                    "Director" => add(person, Role::Director),
                    "Writer" | "Screenplay" | "Story" => add(person, Role::Writer),
                    "Director of Photography" => add(person, Role::Cinematographer),
                    "Original Music Composer" => add(person, Role::Composer),
                    "Editor" => add(person, Role::Editor),
                    _ => {}
                }
            }
        }
    }
    let mut cast: Vec<&Json> = [&json["credits"], &json["aggregate_credits"]]
        .into_iter()
        .flat_map(|all| all["cast"].as_array().into_iter().flatten())
        .collect();
    cast.sort_by_key(|p| p["order"].as_u64().unwrap_or(u64::MAX));
    credits.extend(cast.into_iter().take(CAST).filter_map(|p| {
        let character = text(&p["character"]).or_else(|| text(&p["roles"][0]["character"]));
        Some(Credit { person: p["id"].as_u64()?, name: text(&p["name"])?, role: Role::Cast, character })
    }));
    let mut studios = names(&json["networks"], "name");
    if studios.is_empty() {
        studios = names(&json["production_companies"], "name");
    }
    let found = Film {
        id: json["id"].as_u64()?,
        is_show: false,
        original_title: either("original_title", "original_name").unwrap_or_else(|| title.clone()),
        released: first_shown(json),
        minutes: json["runtime"].as_u64().filter(|m| *m > 0).and_then(|m| m.try_into().ok()),
        overview: text(&json["overview"]).unwrap_or_default(),
        genres: names(&json["genres"], "name"),
        languages: languages(json),
        countries: names(&json["production_countries"], "name"),
        studios,
        collection: text(&json["belongs_to_collection"]["name"]).map(|c| c.trim_end_matches(" Collection").to_owned()),
        imdb: text(&json["imdb_id"]).or_else(|| text(&json["external_ids"]["imdb_id"])),
        poster: text(&json["poster_path"]),
        backdrop: text(&json["backdrop_path"]),
        credits,
        seasons: Vec::new(),
        title,
    };
    let mut titles = vec![found.title.clone(), found.original_title.clone()];
    titles.extend(names(&json["alternative_titles"]["titles"], "title"));
    titles.extend(names(&json["alternative_titles"]["results"], "title"));
    let translated = json["translations"]["translations"].as_array().into_iter().flatten();
    titles.extend(translated.flat_map(|t| [text(&t["data"]["title"]), text(&t["data"]["name"])]).flatten());
    Some((found, titles))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    /// A stand-in for TMDB, answering from a table of path and query to status and body.
    pub(crate) struct Server {
        pub address: String,
        /// What was asked, headers included.
        pub asked: Arc<Mutex<Vec<String>>>,
    }

    impl Server {
        pub(crate) fn start(answers: Vec<(&str, u16, String)>) -> Server {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let address = format!("http://{}", listener.local_addr().unwrap());
            let asked = Arc::new(Mutex::new(Vec::new()));
            let log = asked.clone();
            // Several answers for one address come one after another, the last again and again.
            let mut table: HashMap<String, Vec<(u16, String)>> = HashMap::new();
            for (path, status, body) in answers {
                table.entry(path.to_owned()).or_default().push((status, body));
            }
            std::thread::spawn(move || {
                for stream in listener.incoming() {
                    let Ok(mut stream) = stream else { return };
                    let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
                    let request: Vec<String> =
                        lines.by_ref().map_while(|l| l.ok()).take_while(|l| !l.is_empty()).collect();
                    let Some(path) = request.first().and_then(|l| l.split(' ').nth(1)).map(str::to_owned) else {
                        continue;
                    };
                    log.lock().unwrap().push(request.join("\n"));
                    let matching = |key: &&String| {
                        path.starts_with(key.split('?').next().unwrap()) && {
                            let query = path.split_once('?').map_or("", |(_, q)| q);
                            let parts: Vec<&str> = query.split('&').collect();
                            key.split_once('?').is_none_or(|(_, q)| q.split('&').all(|p| parts.contains(&p)))
                        }
                    };
                    let key = table.keys().filter(matching).max_by_key(|k| k.len()).cloned();
                    let (status, body) = match key.and_then(|k| table.get_mut(&k)) {
                        Some(answers) if answers.len() > 1 => answers.remove(0),
                        Some(answers) => answers[0].clone(),
                        None => (404, r#"{"status_code":34}"#.to_owned()),
                    };
                    let head = format!(
                        "HTTP/1.1 {status} X\r\nretry-after: 1\r\nconnection: close\r\ncontent-length: {}\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all((head + &body).as_bytes());
                }
            });
            Server { address, asked }
        }

        pub(crate) fn client(&self, key: &str) -> Tmdb {
            Tmdb::at(key, &self.address, &format!("{}/pictures", self.address))
        }
    }

    /// A film as TMDB sends it.
    pub(crate) fn film_json(id: u64, title: &str, original: &str, date: &str, runtime: u32, director: &str) -> String {
        serde_json::json!({
            "id": id, "title": title, "original_title": original, "original_language": "zh", "release_date": date, "runtime": runtime,
            "overview": "About it.", "imdb_id": format!("tt{id:07}"), "poster_path": format!("/p{id}.jpg"), "backdrop_path": null,
            "genres": [{ "id": 18, "name": "Drama" }], "production_countries": [{ "iso_3166_1": "TW", "name": "Taiwan" }],
            "spoken_languages": [{ "english_name": "Mandarin", "iso_639_1": "zh", "name": "普通话" }],
            "production_companies": [{ "id": 1, "name": "Evergreen Film" }],
            "release_dates": { "results": [
                { "iso_3166_1": "US", "release_dates": [{ "type": 3, "release_date": "2017-04-07T00:00:00.000Z" }] },
                { "iso_3166_1": "FR", "release_dates": [{ "type": 1, "release_date": "" }] },
            ] },
            "belongs_to_collection": { "id": 9, "name": "The Trilogy Collection" },
            "credits": {
                "crew": [
                    { "id": 5, "name": director, "job": "Director", "department": "Directing" },
                    { "id": 5, "name": director, "job": "Screenplay", "department": "Writing" },
                    { "id": 5, "name": director, "job": "Story", "department": "Writing" },
                    { "id": 6, "name": "Someone", "job": "Gaffer", "department": "Lighting" },
                ],
                "cast": [
                    { "id": 8, "name": "Second", "character": "Chin", "order": 1 },
                    { "id": 7, "name": "First", "character": "", "order": 0 },
                ],
            },
            "alternative_titles": { "titles": [{ "iso_3166_1": "TW", "title": "Qing mei zhu ma", "type": "" }] },
            "translations": { "translations": [{ "iso_639_1": "fr", "data": { "title": "Histoire de Taipei", "overview": "" } }] },
        })
        .to_string()
    }

    #[test]
    fn a_films_details_become_an_items_values() {
        let server = Server::start(vec![(
            "/movie/77",
            200,
            film_json(77, "Taipei Story", "青梅竹馬", "1985-01-30", 119, "Edward Yang"),
        )]);
        let (film, titles) = server.client("shortkey").film(77).unwrap().unwrap();
        assert_eq!(titles, ["Taipei Story", "青梅竹馬", "Qing mei zhu ma", "Histoire de Taipei"]);
        let meta = film.metadata(crate::online::Titles::English);
        for (id, values) in [
            ("title", &["Taipei Story"][..]),
            ("english_title", &["Taipei Story"]),
            ("original_title", &["青梅竹馬"]),
            ("year", &["1985"]),
            ("released", &["1985-01-30"]),
            ("director", &["Edward Yang"]),
            ("writer", &["Edward Yang"]),
            ("cast", &["First", "Second"]),
            ("series", &["The Trilogy"]),
            ("country", &["Taiwan"]),
            ("language", &["Chinese"]),
            ("tmdb", &["77"]),
        ] {
            assert_eq!(
                meta.get(id).map(Vec::as_slice),
                Some(&values.iter().map(|v| v.to_string()).collect::<Vec<_>>()[..]),
                "{id}"
            );
        }
        let asked = server.asked.lock().unwrap()[0].clone();
        assert!(asked.contains("api_key=shortkey") && !asked.to_lowercase().contains("authorization"));
        assert_eq!(server.client("k").film(78), Ok(None), "there's no such film");
    }

    #[test]
    fn a_film_is_from_when_it_was_first_shown() {
        let shown = |date: &str| serde_json::json!({ "release_dates": [{ "release_date": date }] });
        let film = serde_json::json!({
            "release_date": "2018-03-22",
            "release_dates": { "results": [shown("2018-03-15T00:00:00.000Z"), shown("2017-10-13T00:00:00.000Z")] },
        });
        assert_eq!(first_shown(&film).as_deref(), Some("2017-10-13"));
        assert_eq!(first_shown(&serde_json::json!({ "release_date": "" })), None);
    }

    #[test]
    fn a_token_goes_in_a_header_and_a_bad_key_stops_everything() {
        let server =
            Server::start(vec![("/configuration", 200, "{}".into()), ("/movie/1", 401, r#"{"status_code":7}"#.into())]);
        let tmdb = server.client(" aaa.bbb.ccc\n");
        assert_eq!(tmdb.check(), Ok(()));
        assert!(matches!(tmdb.film(1), Err(Trouble::Key(_))));
        let asked = server.asked.lock().unwrap();
        assert!(asked[0].to_lowercase().contains("authorization: bearer aaa.bbb.ccc") && !asked[0].contains("api_key"));
    }

    #[test]
    fn it_waits_when_told_to_and_says_when_it_cannot_connect() {
        let server = Server::start(vec![("/configuration", 429, "{}".into()), ("/configuration", 200, "{}".into())]);
        assert_eq!(server.client("k").check(), Ok(()));
        assert_eq!(server.asked.lock().unwrap().len(), 2);
        let nobody = Tmdb::at("secret", "http://127.0.0.1:1", "http://127.0.0.1:1");
        let Err(Trouble::Away(why)) = nobody.check() else { panic!("nobody answers") };
        assert!(!why.contains("secret"));
    }

    #[test]
    fn a_person_can_search_by_title_link_or_id() {
        for (typed, read) in [
            ("Taipei Story", Typed::Title("Taipei Story".into(), None)),
            (" Taipei Story (1985) ", Typed::Title("Taipei Story".into(), Some(1985))),
            ("2046", Typed::Title("2046".into(), None)),
            ("https://www.themoviedb.org/movie/64000-qing-mei-zhu-ma?language=en-US", Typed::Tmdb(64000)),
            ("https://www.imdb.com/title/tt0089866/", Typed::Imdb("tt0089866".into())),
            ("tt0089866", Typed::Imdb("tt0089866".into())),
        ] {
            assert_eq!(Typed::read(typed), read);
        }
        let film = film_json(9, "Blade Runner 2049", "Blade Runner 2049", "2017-10-04", 163, "Denis Villeneuve");
        let server = Server::start(vec![
            ("/search/movie?query=Blade%20Runner%202049", 200, r#"{"results":[{"id":9}]}"#.into()),
            ("/movie/9", 200, film),
        ]);
        let found = server.client("k").find("Blade Runner 2049", ItemType::Movie).unwrap();
        assert_eq!(found.iter().map(|f| f.id).collect::<Vec<_>>(), [9], "2049 isn't its year");
    }

    #[test]
    fn pictures_are_only_asked_for_by_name() {
        let server = Server::start(vec![("/pictures/w500/abc.jpg", 200, "bytes".into())]);
        let tmdb = server.client("k");
        assert_eq!(tmdb.picture("/abc.jpg", Size::Poster), Ok(Some(b"bytes".to_vec())));
        assert_eq!(tmdb.picture("/gone.jpg", Size::Poster), Ok(None));
        assert_eq!(tmdb.picture("/../movie/1?x", Size::Poster), Ok(None));
        assert!(!server.asked.lock().unwrap().iter().any(|a| a.contains("api_key") || a.contains("movie")));
    }
}
