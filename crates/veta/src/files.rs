//! Handing files to the system: opening one in its app, and showing it in the file manager.

use std::path::Path;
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
    fn uris_encode_what_they_must() {
        assert_eq!(super::uri("/a b/ü,c.mkv".as_ref()), "file:///a%20b/%C3%BC%2Cc.mkv");
    }
}
