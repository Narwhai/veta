//! Pictures of files: a book's cover, or a still from a video that brings no picture of its own.

use std::path::Path;
use std::process::{Command, Stdio};

use image::codecs::jpeg::JpegEncoder;
use rbook::Epub;

use super::{Failure, Format};

/// Raised whenever pictures come out differently, so they're all made again.
pub const VERSION: i64 = 1;

/// Pictures fit in this, in pixels: twice a large card's size, for sharp screens.
const FIT: (u32, u32) = (640, 720);
const QUALITY: u8 = 85;

/// A JPEG for the file, or `None` when it has nothing to show.
pub fn read(path: &Path, format: Format) -> Result<Option<Vec<u8>>, Failure> {
    match format {
        Format::Epub => cover(path),
        Format::Pdf => Ok(super::pdf::cover(path, FIT)?.and_then(|page| encode(page.into()))),
        Format::Comic => Ok(super::comic::cover(path)?.and_then(|page| shrink(&page))),
        Format::Video => still(path),
        Format::Game => Ok(super::game::icon(path).and_then(encode)),
        Format::Audio => Ok(super::audio::cover(path)?.and_then(|cover| shrink(&cover))),
    }
}

fn cover(path: &Path) -> Result<Option<Vec<u8>>, Failure> {
    let unreadable = |e: rbook::ebook::errors::EbookError| Failure::File(e.to_string());
    let epub = Epub::options().skip_spine(true).skip_toc(true).open(path).map_err(unreadable)?;
    let manifest = epub.manifest();
    // EPUB 2's cover is an item's id, but some books give its path.
    let given = epub.metadata().by_property("cover").next().map(|m| m.value().to_owned());
    let by_path =
        || manifest.images().find(|i| given.as_ref().is_some_and(|g| i.href().as_str().ends_with(g.as_str())));
    let is_cover = |s: &str| s.to_lowercase().contains("cover");
    let by_name = || manifest.images().find(|i| is_cover(i.id()) || is_cover(i.href().as_str()));
    let Some(image) = manifest.cover_image().or_else(by_path).or_else(by_name) else { return Ok(None) };
    Ok(image.read_bytes().ok().and_then(|bytes| shrink(&bytes)))
}

/// Decodes any picture and makes a JPEG of it that fits. `None` if it isn't one.
fn shrink(bytes: &[u8]) -> Option<Vec<u8>> {
    let image = image::load_from_memory(bytes).ok()?;
    let fits = image.width() <= FIT.0 && image.height() <= FIT.1;
    let image = if fits { image } else { image.resize(FIT.0, FIT.1, image::imageops::FilterType::Triangle) };
    encode(image)
}

/// A JPEG of a picture. JPEG has no transparency; paper is white.
fn encode(image: image::DynamicImage) -> Option<Vec<u8>> {
    let mut page = image::RgbaImage::from_pixel(image.width(), image.height(), image::Rgba([255; 4]));
    image::imageops::overlay(&mut page, &image.into_rgba8(), 0, 0);
    let mut out = Vec::new();
    let rgb = image::DynamicImage::ImageRgba8(page).into_rgb8();
    JpegEncoder::new_with_quality(&mut out, QUALITY).encode_image(&rgb).ok()?;
    Some(out)
}

/// The picture attached to a video, else a frame from a fifth of the way in, past the titles.
fn still(path: &Path) -> Result<Option<Vec<u8>>, Failure> {
    let path = std::path::absolute(path).map_err(|e| Failure::File(e.to_string()))?;
    let entries = "format=duration:stream=codec_type:stream_disposition=attached_pic";
    let probe = run("ffprobe", &["-v", "error", "-of", "json", "-show_entries", entries, "-i"], &path, &[])?;
    let probe: serde_json::Value = serde_json::from_slice(&probe).unwrap_or_default();
    let streams = probe["streams"].as_array().map_or(&[][..], Vec::as_slice);
    let is_attached = |s: &serde_json::Value| s["disposition"]["attached_pic"] == 1;
    if streams.iter().any(is_attached) {
        // `v` is every picture and `V` leaves out the attached ones.
        let args = ["-map", "0:v", "-map", "-0:V", "-frames:v", "1", "-c:v", "png", "-f", "image2pipe", "-"];
        let picture = run("ffmpeg", &["-v", "error", "-nostdin", "-i"], &path, &args)?;
        if let Some(picture) = shrink(&picture) {
            return Ok(Some(picture));
        }
    }
    if !streams.iter().any(|s| s["codec_type"] == "video" && !is_attached(s)) {
        return Ok(None);
    }
    let seconds: f64 = probe["format"]["duration"].as_str().and_then(|d| d.parse().ok()).unwrap_or(0.0);
    let at = format!("{:.2}", seconds * 0.2);
    let (w, h) = FIT;
    // The most typical of 60 frames, which skips black ones, with DVD's oblong pixels squared.
    let filter = format!(
        "thumbnail=60,scale='trunc(iw*sar/2)*2':ih,setsar=1,\
         scale={w}:{h}:force_original_aspect_ratio=decrease:force_divisible_by=2"
    );
    let args =
        ["-map", "0:V:0", "-vf", &filter, "-frames:v", "1", "-c:v", "mjpeg", "-q:v", "4", "-f", "image2pipe", "-"];
    let frame = run("ffmpeg", &["-v", "error", "-nostdin", "-ss", &at, "-i"], &path, &args)?;
    Ok((!frame.is_empty()).then_some(frame))
}

/// What a program prints, given `path` between two sets of arguments. A program that fails on the
/// file prints nothing useful, which reads as no picture.
fn run(program: &str, before: &[&str], path: &Path, after: &[&str]) -> Result<Vec<u8>, Failure> {
    let output =
        Command::new(program).args(before).arg(path).args(after).stdin(Stdio::null()).stderr(Stdio::null()).output();
    output.map(|o| o.stdout).map_err(|e| Failure::Tool(format!("Couldn't run {program}: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_shrink_to_fit_and_lose_their_transparency() {
        let picture = |w, h| {
            let mut png = std::io::Cursor::new(Vec::new());
            image::RgbaImage::from_pixel(w, h, image::Rgba([200, 0, 0, 0]))
                .write_to(&mut png, image::ImageFormat::Png)
                .unwrap();
            image::load_from_memory(&shrink(&png.into_inner()).unwrap()).unwrap().into_rgb8()
        };
        let tall = picture(1000, 1440);
        assert_eq!(tall.dimensions(), (500, 720));
        assert!(tall.get_pixel(250, 360).0.iter().all(|c| *c > 250), "clear is white");
        assert_eq!(picture(30, 40).dimensions(), (30, 40));
        assert!(shrink(b"not a picture").is_none());
    }
}
