//! What a video holds, read by FFmpeg's `ffprobe`: length, picture, and the languages of its
//! sound and subtitles. Files rarely say what film they are; [`super::guess`] reads their name.

use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::Value as Json;

use super::{Failure, language, name, push};
use crate::item::Metadata;
use crate::property::id;

pub fn read(path: &Path) -> Result<Metadata, Failure> {
    let output = Command::new("ffprobe")
        .args(["-v", "error", "-of", "json", "-show_format", "-show_streams", "-show_chapters", "-i"])
        // An absolute path can't be taken for an option or a protocol.
        .arg(std::path::absolute(path).map_err(|e| Failure::File(e.to_string()))?)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => Failure::Tool("Install FFmpeg to read videos: ffprobe isn't there.".into()),
            _ => Failure::Tool(format!("Couldn't run ffprobe: {e}")),
        })?;
    let json: Json = serde_json::from_slice(&output.stdout).unwrap_or_default();
    if !output.status.success() || json["format"].is_null() {
        let error = String::from_utf8_lossy(&output.stderr);
        let line = error.lines().last().unwrap_or("it isn't a video").trim();
        return Err(Failure::File(format!("ffprobe can't read it: {line}")));
    }
    Ok(metadata(&json))
}

fn metadata(probe: &Json) -> Metadata {
    let mut out = Metadata::new();
    let streams: Vec<&Json> = probe["streams"].as_array().into_iter().flatten().collect();
    let of_kind = |kind: &'static str| streams.iter().filter(move |s| s["codec_type"] == kind);

    if let Some(secs) = probe["format"]["duration"].as_str().and_then(|s| s.parse::<f64>().ok()).filter(|s| *s > 0.0) {
        push(&mut out, id::DURATION, secs.to_string());
    }
    // An embedded cover is a video stream too.
    if let Some(video) = of_kind("video").find(|s| s["disposition"]["attached_pic"] != 1) {
        if let (Some(w), Some(h)) = (video["width"].as_u64(), video["height"].as_u64()) {
            push(&mut out, id::RESOLUTION, resolution(w, h));
        }
        push(&mut out, id::VIDEO_CODEC, codec(video["codec_name"].as_str().unwrap_or_default()));
    }
    for (kind, property) in [("audio", id::AUDIO_LANGUAGE), ("subtitle", id::SUBTITLE_LANGUAGE)] {
        for name in of_kind(kind).filter_map(|s| language::name(tag(&s["tags"], "language")?)) {
            push(&mut out, property, name);
        }
    }
    match probe["chapters"].as_array().map_or(0, Vec::len) {
        0 => {}
        n => push(&mut out, id::CHAPTERS, n.to_string()),
    }
    let tags = &probe["format"]["tags"];
    if let Some((title, year)) = tag(tags, "title").and_then(name::from_title_tag) {
        push(&mut out, id::TITLE, title);
        push(&mut out, id::YEAR, year.map(|y| y.to_string()).unwrap_or_default());
    }
    for (key, property) in [("imdb", id::IMDB), ("tmdb", id::TMDB)] {
        push(&mut out, property, tag(tags, key).unwrap_or_default().trim_start_matches("movie/"));
    }
    out
}

/// Tag names come in any case.
fn tag<'a>(tags: &'a Json, name: &str) -> Option<&'a str> {
    tags.as_object()?.iter().find(|(k, _)| k.eq_ignore_ascii_case(name))?.1.as_str()
}

/// The name for a picture's size: "1080p" for 1920×800 and 1440×1080 alike, upright or not.
fn resolution(width: u64, height: u64) -> String {
    let (long, short) = (width.max(height) as f64, width.min(height) as f64);
    let lines = (long * 9.0 / 16.0).max(short);
    let known = [4320, 2160, 1440, 1080, 720, 576, 480, 360, 240].into_iter().find(|&n| lines >= f64::from(n) * 0.95);
    known.map_or_else(|| format!("{height}p"), |n| format!("{n}p"))
}

fn codec(name: &str) -> String {
    match name {
        "h264" => "H.264".into(),
        "hevc" => "H.265".into(),
        "mpeg4" => "MPEG-4".into(),
        "mpeg2video" => "MPEG-2".into(),
        other => other.to_uppercase(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_probe_becomes_properties() {
        let probe = serde_json::json!({
            "format": { "duration": "5400.250000", "tags": { "TITLE": "The.Film.1971.1080p.x264-GRP", "TMDB": "movie/993" } },
            "streams": [
                { "codec_type": "video", "codec_name": "mjpeg", "width": 600, "height": 900, "disposition": { "attached_pic": 1 } },
                { "codec_type": "video", "codec_name": "hevc", "width": 1920, "height": 800, "disposition": { "attached_pic": 0 } },
                { "codec_type": "audio", "tags": { "language": "ita" } },
                { "codec_type": "audio", "tags": { "language": "und" } },
                { "codec_type": "subtitle", "tags": { "LANGUAGE": "eng" } },
                { "codec_type": "subtitle", "tags": { "language": "eng" } },
            ],
            "chapters": [{}, {}],
        });
        let got = metadata(&probe);
        let want = [
            ("audio_language", "Italian"),
            ("chapters", "2"),
            ("duration", "5400.25"),
            ("resolution", "1080p"),
            ("subtitle_language", "English"),
            ("tmdb", "993"),
            ("video_codec", "H.265"),
        ];
        let got: Vec<(&str, String)> = got.iter().map(|(k, v)| (k.as_str(), v.join("+"))).collect();
        assert_eq!(got, want.map(|(k, v)| (k, v.to_owned())), "a release name isn't a title");
    }

    #[test]
    fn resolutions_go_by_the_picture_not_its_shape() {
        for (w, h, name) in [
            (3840, 1600, "2160p"),
            (1440, 1080, "1080p"),
            (1080, 1920, "1080p"),
            (720, 576, "576p"),
            (720, 480, "480p"),
            (100, 80, "80p"),
        ] {
            assert_eq!(resolution(w, h), name, "{w}x{h}");
        }
    }
}
