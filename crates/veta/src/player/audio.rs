//! Sound through rodio. The next file waits behind the one that plays, so an album goes on without a
//! gap between its songs.

use std::fs::File;
use std::path::Path;
use std::time::Duration;

use rodio::mixer::Mixer;
use rodio::{Decoder, DeviceSinkBuilder, MixerDeviceSink, Player};

/// The endings of what can be played here. The others (Opus, Monkey's Audio) open in their own app.
const PLAYABLE: [&str; 11] = ["mp3", "flac", "ogg", "oga", "m4a", "m4b", "aac", "wav", "aif", "aiff", "mka"];

/// Whether a file is one this plays, by its ending.
pub fn can_play(path: &Path) -> bool {
    let ending = path.extension().and_then(|e| e.to_str()).map(str::to_lowercase);
    ending.is_some_and(|e| PLAYABLE.contains(&e.as_str()))
}

/// Slider position (0 to 1) to amplitude: squared, so the slider feels even to the ear.
pub fn gain(volume: f32, muted: bool) -> f32 {
    if muted { 0.0 } else { volume.clamp(0.0, 1.0).powi(2) }
}

pub struct Engine {
    mixer: Mixer,
    /// The device sound goes to for as long as this is held. Tests have none.
    _device: Option<MixerDeviceSink>,
    player: Option<Player>,
}

impl Engine {
    /// Opens the default output device.
    pub fn open() -> Result<Engine, String> {
        let mut device =
            DeviceSinkBuilder::open_default_sink().map_err(|e| format!("Couldn't open the audio output: {e}"))?;
        device.log_on_drop(false);
        Ok(Engine { mixer: device.mixer().clone(), _device: Some(device), player: None })
    }

    /// Stops whatever plays and plays `path` from `at` seconds into it.
    pub fn load(&mut self, path: &Path, gain: f32, at: f64) -> Result<(), String> {
        self.player = None;
        let decoder = decoder(path)?;
        let (player, sound) = Player::new();
        player.set_volume(gain);
        // Held until it's where it should be, or its beginning would be heard first.
        player.pause();
        // Before it's heard at all: a player starts with a silence that takes some of what follows.
        player.append(decoder);
        self.mixer.add(sound);
        let sought = if at > 0.0 { seek(&player, at) } else { Ok(()) };
        player.play();
        self.player = Some(player);
        sought
    }

    /// Has `path` follow what plays.
    pub fn line_up(&self, path: &Path) -> Result<(), String> {
        if let Some(player) = &self.player {
            player.append(decoder(path)?);
        }
        Ok(())
    }

    /// How many files are left, the one that plays included.
    pub fn left(&self) -> usize {
        self.player.as_ref().map_or(0, Player::len)
    }

    pub fn stop(&mut self) {
        // Dropping a player stops it.
        self.player = None;
    }

    pub fn play(&self) {
        self.player.iter().for_each(Player::play);
    }

    pub fn pause(&self) {
        self.player.iter().for_each(Player::pause);
    }

    pub fn set_gain(&self, gain: f32) {
        self.player.iter().for_each(|p| p.set_volume(gain));
    }

    pub fn seek(&self, seconds: f64) -> Result<(), String> {
        self.player.as_ref().map_or(Ok(()), |p| seek(p, seconds))
    }

    /// Seconds into the file that plays.
    pub fn position(&self) -> Option<f64> {
        self.player.as_ref().map(|p| p.get_pos().as_secs_f64())
    }
}

fn seek(player: &Player, seconds: f64) -> Result<(), String> {
    player.try_seek(Duration::from_secs_f64(seconds.max(0.0))).map_err(|e| format!("Couldn't go there: {e}"))
}

fn decoder(path: &Path) -> Result<Decoder<std::io::BufReader<File>>, String> {
    let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy();
    let file = File::open(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => format!("{name} isn't there. Is its drive connected?"),
        _ => format!("Couldn't open {name}: {e}"),
    })?;
    Decoder::try_from(file).map_err(|e| format!("Can't play {name}: {e}"))
}

#[cfg(test)]
pub mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};

    use super::*;

    const RATE: u32 = 8000;

    fn wav(name: &str, seconds: f32, sample: i16) -> PathBuf {
        let path = std::env::temp_dir().join(format!("veta-audio-{}-{name}.wav", std::process::id()));
        write_wav(&path, seconds, sample);
        path
    }

    /// A mono WAV of one unchanging sample.
    pub fn write_wav(path: &Path, seconds: f32, sample: i16) {
        let count = (seconds * RATE as f32) as u32;
        let mut bytes = Vec::new();
        bytes.extend(b"RIFF");
        bytes.extend((36 + count * 2).to_le_bytes());
        bytes.extend(b"WAVEfmt ");
        bytes.extend(16u32.to_le_bytes());
        for half in [1u16, 1] {
            bytes.extend(half.to_le_bytes());
        }
        bytes.extend(RATE.to_le_bytes());
        bytes.extend((RATE * 2).to_le_bytes());
        for half in [2u16, 16] {
            bytes.extend(half.to_le_bytes());
        }
        bytes.extend(b"data");
        bytes.extend((count * 2).to_le_bytes());
        (0..count).for_each(|_| bytes.extend(sample.to_le_bytes()));
        std::fs::write(path, bytes).unwrap();
    }

    /// An engine that makes no sound, and plays faster than it would.
    pub fn quick() -> Engine {
        let (mixer, mut source) = rodio::mixer::mixer(1.try_into().unwrap(), RATE.try_into().unwrap());
        std::thread::spawn(move || {
            // Until the test is over.
            loop {
                source.by_ref().take(400).for_each(drop);
                std::thread::sleep(Duration::from_millis(1));
            }
        });
        Engine { mixer, _device: None, player: None }
    }

    /// An engine whose sound is collected, faster than it would play.
    struct Heard {
        engine: Engine,
        samples: Arc<Mutex<Vec<f32>>>,
        is_over: Arc<AtomicBool>,
    }

    impl Heard {
        fn new() -> Heard {
            let (mixer, mut source) = rodio::mixer::mixer(1.try_into().unwrap(), RATE.try_into().unwrap());
            let (samples, is_over) = (Arc::<Mutex<Vec<f32>>>::default(), Arc::<AtomicBool>::default());
            let (into, over) = (samples.clone(), is_over.clone());
            std::thread::spawn(move || {
                while !over.load(Ordering::Relaxed) {
                    let some: Vec<f32> = source.by_ref().take(80).collect();
                    into.lock().unwrap().extend(some);
                    std::thread::sleep(Duration::from_micros(200));
                }
            });
            Heard { engine: Engine { mixer, _device: None, player: None }, samples, is_over }
        }

        fn wait_until_done(&self) {
            for _ in 0..5000 {
                if self.engine.left() == 0 {
                    return;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            panic!("it never ends");
        }

        /// How many samples of each level were heard, in order. Silence is 0.
        fn levels(&self) -> Vec<(i32, usize)> {
            let samples = self.samples.lock().unwrap();
            let level = |s: &f32| (s * 10.0).round() as i32;
            samples.chunk_by(|a, b| level(a) == level(b)).map(|run| (level(&run[0]), run.len())).collect()
        }
    }

    impl Drop for Heard {
        fn drop(&mut self) {
            self.is_over.store(true, Ordering::Relaxed);
        }
    }

    #[test]
    fn one_file_follows_another_without_a_gap() {
        let (one, two) = (wav("one", 0.5, i16::MAX / 2), wav("two", 0.25, i16::MAX / 5));
        let mut heard = Heard::new();
        heard.engine.load(&one, 1.0, 0.0).unwrap();
        heard.engine.line_up(&two).unwrap();
        assert_eq!(heard.engine.left(), 2);
        heard.wait_until_done();
        let levels: Vec<_> = heard.levels().into_iter().skip_while(|(level, _)| *level == 0).collect();
        assert_eq!((levels[0], levels[1]), ((5, 4000), (2, 2000)), "nothing between them: {levels:?}");
    }

    #[test]
    fn it_starts_where_it_was_left() {
        let long = wav("long", 2.0, i16::MAX / 2);
        let mut heard = Heard::new();
        heard.engine.load(&long, 1.0, 1.5).unwrap();
        heard.wait_until_done();
        let played: usize = heard.levels().iter().filter(|(level, _)| *level == 5).map(|(_, n)| n).sum();
        assert!((3900..=4100).contains(&played), "half a second is left, and {played} samples were heard");
    }

    #[test]
    fn what_cannot_play_says_so() {
        let mut heard = Heard::new();
        let gone = heard.engine.load(Path::new("/nowhere/song.flac"), 1.0, 0.0);
        assert_eq!(gone.unwrap_err(), "song.flac isn't there. Is its drive connected?");
        let odd = std::env::temp_dir().join(format!("veta-audio-{}-odd.mp3", std::process::id()));
        std::fs::write(&odd, "not music").unwrap();
        assert!(heard.engine.load(&odd, 1.0, 0.0).unwrap_err().starts_with("Can't play "));
        assert!(can_play(Path::new("a/B.FLAC")) && !can_play(Path::new("a/b.opus")));
    }

    #[test]
    fn gain_is_squared_and_muting_silences() {
        assert_eq!((gain(1.0, false), gain(0.5, false), gain(0.8, true)), (1.0, 0.25, 0.0));
    }
}
