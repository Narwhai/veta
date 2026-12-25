//! Asking a server politely: spaced out, waiting when it says to, and giving up in time.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::Value as Json;

use super::Trouble;

/// Open Library can take ten for a question about many books.
const TIMEOUT: Duration = Duration::from_secs(40);
/// How often a request that was told to wait is tried again.
const TRIES: u32 = 4;
const LARGEST: u64 = 8 * 1024 * 1024;

type Sent = Result<ureq::http::Response<ureq::Body>, ureq::Error>;

/// Threads can share one, and their requests are spaced out together.
pub(super) struct Host {
    /// What it's called in messages.
    name: &'static str,
    agent: ureq::Agent,
    /// The least time between two requests.
    pace: Duration,
    /// When the next request may go.
    next: Mutex<Instant>,
}

impl Host {
    pub fn new(name: &'static str, pace: Duration) -> Host {
        // Whoever runs it can see who's asking, and where to complain.
        let me = concat!("Veta/", env!("CARGO_PKG_VERSION"), " (https://github.com/Narwhai/veta)");
        let config = ureq::Agent::config_builder().timeout_global(Some(TIMEOUT)).http_status_as_error(false);
        Host { name, agent: config.user_agent(me).build().into(), pace, next: Mutex::new(Instant::now()) }
    }

    /// Asks for JSON. `None` when there's no such thing.
    pub fn ask(&self, send: impl Fn(&ureq::Agent) -> Sent) -> Result<Option<Json>, Trouble> {
        let name = self.name;
        for attempt in 1.. {
            self.wait_for_turn();
            let mut response = send(&self.agent).map_err(|e| self.away(e))?;
            let status = response.status().as_u16();
            let wait = response.headers().get("retry-after").and_then(|v| v.to_str().ok()?.parse::<u64>().ok());
            let body = response.body_mut().with_config().limit(LARGEST).read_to_string().map_err(|e| self.away(e))?;
            match status {
                200 => {
                    let unreadable = |_| Trouble::Away(format!("{name}'s answer couldn't be read."));
                    return serde_json::from_str(&body).map(Some).map_err(unreadable);
                }
                401 => return Err(Trouble::Key(format!("{name} doesn't accept this key."))),
                404 => return Ok(None),
                429 if attempt < TRIES => std::thread::sleep(Duration::from_secs(wait.unwrap_or(2).clamp(1, 15))),
                500.. if attempt < TRIES => std::thread::sleep(Duration::from_secs(u64::from(attempt))),
                429 => return Err(Trouble::Away(format!("{name} asked for fewer requests. Try again in a while."))),
                _ => return Err(Trouble::Away(format!("{name} answered with an error ({status})."))),
            }
        }
        unreachable!("every attempt returns or tries again")
    }

    /// A picture's bytes, or `None` when it's gone. Pictures come from somewhere built for it, so
    /// they don't wait their turn.
    pub fn picture(&self, url: &str) -> Result<Option<Vec<u8>>, Trouble> {
        let mut response = self.agent.get(url).call().map_err(|e| self.away(e))?;
        match response.status().as_u16() {
            200 => {
                let bytes = response.body_mut().with_config().limit(LARGEST).read_to_vec();
                bytes.map(Some).map_err(|e| self.away(e))
            }
            404 => Ok(None),
            status => Err(Trouble::Away(format!("{}'s pictures answered with an error ({status}).", self.name))),
        }
    }

    /// Holds the thread until its request can go, a little after the one before.
    fn wait_for_turn(&self) {
        let mut next = self.next.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        let turn = (*next).max(now);
        *next = turn + self.pace;
        drop(next);
        std::thread::sleep(turn - now);
    }

    /// The kind of failure, never the address: a key can be in it.
    fn away(&self, e: ureq::Error) -> Trouble {
        let name = self.name;
        Trouble::Away(match e {
            ureq::Error::Timeout(_) => format!("{name} took too long to answer."),
            ureq::Error::HostNotFound | ureq::Error::ConnectionFailed | ureq::Error::Io(_) => {
                format!("{name} can't be reached. Is this computer online?")
            }
            _ => format!("The connection to {name} failed."),
        })
    }
}
