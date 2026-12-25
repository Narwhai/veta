//! Handing files to the system: opening one in its app, and showing it in the file manager.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Opens a file in the app the system has for it.
pub fn open(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Err(format!("{} isn't there. Is its drive connected?", path.display()));
    }
    let mut cmd = if cfg!(target_os = "windows") {
        let mut c = Command::new("explorer");
        c.arg(path);
        c
    } else {
        let mut c = Command::new(if cfg!(target_os = "macos") { "open" } else { "xdg-open" });
        c.arg(path);
        c
    };
    launch(&mut cmd).map_err(|e| format!("Couldn't open {}: {e}", path.display()))
}

/// Whether the system has an app for a file. Only Linux can be asked; the others say so themselves.
pub fn has_app(path: &Path) -> bool {
    if !cfg!(target_os = "linux") {
        return true;
    }
    let ask = |args: [&str; 2], last: &std::ffi::OsStr| {
        let output = Command::new("xdg-mime").args(args).arg(last).stderr(Stdio::null()).output().ok()?;
        Some(String::from_utf8_lossy(&output.stdout).trim().to_owned()).filter(|s| !s.is_empty())
    };
    let Some(kind) = ask(["query", "filetype"], path.as_os_str()) else { return false };
    kind != "application/octet-stream" && ask(["query", "default"], kind.as_ref()).is_some()
}

/// Opens the folder a file is in, selecting the file where the system can.
pub fn reveal(path: &Path) -> Result<(), String> {
    let folder = path.parent().ok_or_else(|| format!("{} has no folder", path.display()))?;
    let mut cmd = if cfg!(target_os = "macos") {
        let mut c = Command::new("open");
        c.arg("-R").arg(path);
        c
    } else if cfg!(target_os = "windows") {
        let mut c = Command::new("explorer");
        c.arg(format!("/select,{}", path.display()));
        c
    } else {
        // File managers take this over D-Bus; xdg-open can only open the folder.
        let shown = Command::new("dbus-send")
            .args(["--session", "--dest=org.freedesktop.FileManager1", "--type=method_call"])
            .args(["/org/freedesktop/FileManager1", "org.freedesktop.FileManager1.ShowItems"])
            .arg(format!("array:string:{}", uri(path)))
            .arg("string:")
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if shown {
            return Ok(());
        }
        let mut c = Command::new("xdg-open");
        c.arg(folder);
        c
    };
    launch(&mut cmd).map_err(|e| format!("Couldn't open {}: {e}", folder.display()))
}

/// Peri, the music player: <https://github.com/Narwhai/peri>.
#[derive(Clone, Debug, PartialEq)]
pub struct Peri {
    /// The program, and what goes before the files.
    command: Vec<String>,
}

impl Peri {
    /// Looks for it among the system's apps, and then the programs a terminal has.
    pub fn find() -> Option<Peri> {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let own = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).or(home.map(|h| h.join(".local/share")));
        let shared = std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
        let folders = own.into_iter().chain(shared.split(':').map(PathBuf::from)).map(|f| f.join("applications"));
        let entries = folders.filter_map(|f| std::fs::read_dir(f).ok()).flatten().flatten().map(|e| e.path());
        let named = entries.filter(|p| {
            // An app image's is named after its file.
            let name = p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
            name.ends_with(".desktop") && name.contains("peri")
        });
        let by_entry = named.filter_map(|p| std::fs::read_to_string(p).ok()).find_map(|entry| exec(&entry));
        let paths = std::env::var_os("PATH").unwrap_or_default();
        let by_path = || std::env::split_paths(&paths).map(|p| p.join("peri")).find(|p| p.is_file());
        let command = by_entry.or_else(|| Some(vec![by_path()?.to_str()?.to_owned()]))?;
        Some(Peri { command })
    }

    /// Has it show the album these songs are on.
    pub fn open(&self, songs: &[PathBuf]) -> Result<(), String> {
        if !songs.first().is_some_and(|s| s.exists()) {
            return Err("Those files aren't there. Is their drive connected?".into());
        }
        let (program, before) = self.command.split_first().ok_or("Peri has no command")?;
        launch(Command::new(program).args(before).args(songs)).map_err(|e| format!("Couldn't open Peri: {e}"))
    }
}

/// What a desktop entry runs, if it's Peri's.
fn exec(entry: &str) -> Option<Vec<String>> {
    let get = |key: &str| entry.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix('='));
    if get("StartupWMClass") != Some("io.github.narwhai.Peri") {
        return None;
    }
    // Quotes hold a word with spaces, and "%U" and the like stand for files.
    let mut words: Vec<String> = Vec::new();
    let (mut word, mut is_quoted) = (String::new(), false);
    let mut chars = get("Exec")?.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => is_quoted = !is_quoted,
            '\\' if is_quoted => word.extend(chars.next()),
            ' ' if !is_quoted => words.push(std::mem::take(&mut word)),
            c => word.push(c),
        }
    }
    words.push(word);
    words.retain(|w| !w.is_empty() && !(w.len() == 2 && w.starts_with('%')));
    (!words.is_empty()).then_some(words)
}

/// Starts a program without waiting for it here. A thread waits instead, so it isn't left behind
/// as a zombie.
fn launch(cmd: &mut Command) -> std::io::Result<()> {
    let mut child = cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// A `file://` URI, percent-encoding every byte that isn't unreserved or a `/`. Commas separate
/// `dbus-send`'s arrays, and they're encoded too.
fn uri(path: &Path) -> String {
    let mut uri = String::from("file://");
    for &b in path.as_os_str().as_encoded_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => uri.push(char::from(b)),
            _ => uri.push_str(&format!("%{b:02X}")),
        }
    }
    uri
}

#[cfg(test)]
mod tests {
    #[test]
    fn peris_entry_says_how_to_run_it() {
        let entry =
            |exec: &str| format!("[Desktop Entry]\nName=Peri\nExec={exec}\nStartupWMClass=io.github.narwhai.Peri\n");
        let words = |e: &str| super::exec(&entry(e)).unwrap();
        assert_eq!(words("env A=1 /home/x/peri.appimage"), ["env", "A=1", "/home/x/peri.appimage"]);
        assert_eq!(words("\"/opt/my apps/peri\" %U"), ["/opt/my apps/peri"]);
        assert_eq!(super::exec("[Desktop Entry]\nName=Periscope\nExec=periscope\n"), None);
    }

    #[test]
    fn uris_encode_what_they_must() {
        assert_eq!(super::uri("/a b/ü,c.mkv".as_ref()), "file:///a%20b/%C3%BC%2Cc.mkv");
    }
}
