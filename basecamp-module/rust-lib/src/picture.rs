//! Turning a picture file a person chose into one small enough to live in their name's profile.
//!
//! A name's sealed profile is at most 12 KiB, shared by everything on it, so a photo is cropped,
//! shrunk and packed until its entry fits. An avatar stays a PNG, in as many colours as fit:
//! every released reader draws PNG only. A banner is a JPEG, which holds a wide photo in a third
//! of the room; readers that don't know the entry ignore it.

use crate::avatar::{base64_encode, decode_jpeg, decode_png_within};
use serde_json::{json, Value};

/// The most characters each entry takes. Together they leave about 3 KB of the 12 for the
/// name's keys, its bio and what other apps keep on it.
pub const AVATAR_ROOM: usize = 4200;
pub const BANNER_ROOM: usize = 4900;
/// A picture that goes with a post: its bytes, sent in pieces of a message each, so far fewer than
/// a photo has. Its longest side, also the most that is drawn of a stranger's.
pub const POST_BYTES: usize = 30_000;
const POST_SIDE: u32 = 800;
/// The largest file read and the largest picture decoded.
const MAX_FILE: u64 = 40 * 1024 * 1024;
const MAX_SIDE: u32 = 12_000;
const MAX_PIXELS: u64 = 64_000_000;

#[derive(Clone)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// RGBA8, row by row.
    pub rgba: Vec<u8>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Avatar,
    Banner,
    Post,
}

impl Kind {
    pub fn parse(word: &str) -> Result<Self, String> {
        match word {
            "avatar" => Ok(Self::Avatar),
            "banner" => Ok(Self::Banner),
            "post" => Ok(Self::Post),
            _ => Err("a picture is an avatar, a banner or a post's".to_owned()),
        }
    }
}

/// The file at `path` as the entry for `kind`: `{entry, width, height, pixels}`, `pixels` as
/// `avatar` answers them, for the app to show before anything is saved.
pub fn prepare(path: &str, kind: Kind) -> Result<Value, String> {
    let picture = open(path)?;
    let (entry, shown) = pack(&picture, kind)?;
    Ok(json!({ "entry": entry, "width": shown.width, "height": shown.height, "pixels": base64_encode(&shown.rgba) }))
}

/// The pixels of a post's picture, `{width, height, pixels}`: it comes from a stranger, so nothing over
/// what `prepare` makes is read or drawn.
pub fn of_post(entry: &str) -> Result<Value, String> {
    const NO: &str = "that picture can't be shown";
    let packed = entry.strip_prefix("data:image/jpeg;base64,").or_else(|| entry.strip_prefix("data:image/png;base64,")).ok_or(NO)?;
    if packed.len() > POST_BYTES.div_ceil(3) * 4 {
        return Err(NO.to_owned());
    }
    let bytes = crate::avatar::base64_decode(packed).ok_or(NO)?;
    let most = u64::from(POST_SIDE) * u64::from(POST_SIDE);
    let (width, height, rgba) = if bytes.starts_with(&[0xff, 0xd8, 0xff]) { decode_jpeg(&bytes, POST_SIDE, most) } else { decode_png_within(&bytes, POST_SIDE, most) }.ok_or(NO)?;
    Ok(json!({ "width": width, "height": height, "pixels": base64_encode(&rgba) }))
}

fn open(path: &str) -> Result<Picture, String> {
    let path = std::path::Path::new(path);
    if !path.is_absolute() {
        return Err("give the picture's full path".to_owned());
    }
    let about = std::fs::metadata(path).map_err(|_| "that file can't be read".to_owned())?;
    if !about.is_file() {
        return Err("that isn't a file".to_owned());
    }
    if about.len() > MAX_FILE {
        return Err("that file is over 40 MB: choose a smaller picture".to_owned());
    }
    let bytes = std::fs::read(path).map_err(|_| "that file can't be read".to_owned())?;
    if let Some(picture) = decode(&bytes)? {
        return Ok(picture);
    }
    match convert(path)? {
        Some(bytes) => decode(&bytes)?.ok_or_else(|| NOT_A_PICTURE.to_owned()),
        None => Err(NOT_A_PICTURE.to_owned()),
    }
}

const NOT_A_PICTURE: &str = "that isn't a picture Names can read: choose a PNG or a JPEG";

/// A PNG or a JPEG decoded, the right way up; None if the bytes are neither.
fn decode(bytes: &[u8]) -> Result<Option<Picture>, String> {
    let made = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        decode_png_within(bytes, MAX_SIDE, MAX_PIXELS)
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        decode_jpeg(bytes, MAX_SIDE, MAX_PIXELS).map(|(width, height, rgba)| {
            let turned = turn(Picture { width, height, rgba }, orientation(bytes));
            (turned.width, turned.height, turned.rgba)
        })
    } else {
        return Ok(None);
    };
    let (width, height, rgba) = made.ok_or("that picture is damaged or too large")?;
    Ok(Some(Picture { width, height, rgba }))
}

/// Other formats (HEIC from an iPhone, WebP, TIFF, GIF) through the converter every Mac has.
#[cfg(target_os = "macos")]
fn convert(path: &std::path::Path) -> Result<Option<Vec<u8>>, String> {
    let mut mark = [0_u8; 8];
    getrandom::getrandom(&mut mark).map_err(|_| "no randomness".to_owned())?;
    let out = std::env::temp_dir().join(format!("names-picture-{:016x}.jpg", u64::from_le_bytes(mark)));
    let mut child = std::process::Command::new("/usr/bin/sips")
        .args(["-s", "format", "jpeg", "-Z", "2000"])
        .arg(path)
        .arg("--out")
        .arg(&out)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|_| NOT_A_PICTURE.to_owned())?;
    let started = std::time::Instant::now();
    let done = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) if started.elapsed() < std::time::Duration::from_secs(12) => std::thread::sleep(std::time::Duration::from_millis(30)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break false;
            }
        }
    };
    let bytes = if done { std::fs::read(&out).ok() } else { None };
    let _ = std::fs::remove_file(&out);
    Ok(bytes)
}

#[cfg(not(target_os = "macos"))]
fn convert(_: &std::path::Path) -> Result<Option<Vec<u8>>, String> {
    Ok(None)
}

/// Which way up a camera held the picture (EXIF tag 0x0112), 1 when it doesn't say.
fn orientation(jpeg: &[u8]) -> u16 {
    fn find(jpeg: &[u8]) -> Option<u16> {
        let mut at = 2;
        loop {
            let head = jpeg.get(at..at + 4)?;
            if head[0] != 0xff || head[1] == 0xda {
                return None;
            }
            let length = usize::from(u16::from_be_bytes([head[2], head[3]]));
            let body = jpeg.get(at + 4..at + 2 + length.max(2))?;
            if head[1] == 0xe1 && body.starts_with(b"Exif\0\0") {
                return tag(&body[6..]);
            }
            at += 2 + length.max(2);
        }
    }
    fn tag(tiff: &[u8]) -> Option<u16> {
        let little = match tiff.get(..2)? {
            b"II" => true,
            b"MM" => false,
            _ => return None,
        };
        let two = |at: usize| tiff.get(at..at.checked_add(2)?).map(|b| if little { u16::from_le_bytes([b[0], b[1]]) } else { u16::from_be_bytes([b[0], b[1]]) });
        let four = |at: usize| tiff.get(at..at.checked_add(4)?).map(|b| if little { u32::from_le_bytes([b[0], b[1], b[2], b[3]]) } else { u32::from_be_bytes([b[0], b[1], b[2], b[3]]) });
        let start = four(4)? as usize;
        for i in 0..usize::from(two(start)?) {
            let entry = start.checked_add(2 + i * 12)?;
            if two(entry)? == 0x0112 {
                return two(entry + 8);
            }
        }
        None
    }
    find(jpeg).filter(|way| (1..=8).contains(way)).unwrap_or(1)
}

fn turn(from: Picture, way: u16) -> Picture {
    if way == 1 {
        return from;
    }
    let (w, h) = (from.width as usize, from.height as usize);
    let (width, height) = if way >= 5 { (h, w) } else { (w, h) };
    let mut rgba = Vec::with_capacity(from.rgba.len());
    for y in 0..height {
        for x in 0..width {
            let (sx, sy) = match way {
                2 => (w - 1 - x, y),
                3 => (w - 1 - x, h - 1 - y),
                4 => (x, h - 1 - y),
                5 => (y, x),
                6 => (y, h - 1 - x),
                7 => (w - 1 - y, h - 1 - x),
                _ => (w - 1 - y, x),
            };
            let at = (sy * w + sx) * 4;
            rgba.extend_from_slice(&from.rgba[at..at + 4]);
        }
    }
    Picture { width: width as u32, height: height as u32, rgba }
}

/// The middle of the picture with the shape `across`:`down`, scaled down to `width`×`height`,
/// each pixel the average of those it covers.
fn cover(from: &Picture, width: u32, height: u32) -> Picture {
    let (w, h) = (f64::from(from.width), f64::from(from.height));
    let scale = (w / f64::from(width)).min(h / f64::from(height));
    let (left, top) = ((w - scale * f64::from(width)) / 2.0, (h - scale * f64::from(height)) / 2.0);
    let span = |start: f64, i: u32, limit: u32| {
        let a = (start + f64::from(i) * scale).max(0.0) as u32;
        let b = ((start + f64::from(i + 1) * scale).ceil() as u32).clamp(a + 1, limit.max(a + 1));
        (a.min(limit - 1), b.min(limit))
    };
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        let (y0, y1) = span(top, y, from.height);
        for x in 0..width {
            let (x0, x1) = span(left, x, from.width);
            let (mut sum, mut alpha, mut count) = ([0_u64; 3], 0_u64, 0_u64);
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let at = (sy as usize * from.width as usize + sx as usize) * 4;
                    let a = u64::from(from.rgba[at + 3]);
                    for c in 0..3 {
                        sum[c] += u64::from(from.rgba[at + c]) * a;
                    }
                    alpha += a;
                    count += 1;
                }
            }
            if alpha == 0 {
                rgba.extend_from_slice(&[0, 0, 0, 0]);
            } else {
                rgba.extend(sum.iter().map(|s| ((s + alpha / 2) / alpha) as u8));
                rgba.push(((alpha + count / 2) / count) as u8);
            }
        }
    }
    Picture { width, height, rgba }
}

fn pack(picture: &Picture, kind: Kind) -> Result<(String, Picture), String> {
    match kind {
        Kind::Avatar => {
            // Small pixel art is kept pixel for pixel.
            if picture.width.max(picture.height) <= 128 {
                let entry = png_entry(&picture.rgba, picture.width, picture.height, 256);
                if let Some((entry, shown)) = entry.filter(|(entry, _)| entry.len() <= AVATAR_ROOM) {
                    return Ok((entry, shown));
                }
            }
            for side in [96, 80, 64, 48] {
                let small = cover(picture, side, side);
                for colours in [256, 64, 48, 32, 24, 16] {
                    if let Some((entry, shown)) = png_entry(&small.rgba, side, side, colours).filter(|(entry, _)| entry.len() <= AVATAR_ROOM) {
                        return Ok((entry, shown));
                    }
                }
            }
        }
        Kind::Banner => {
            for width in [480, 420, 360, 300, 240] {
                let mut small = cover(picture, width, width / 3);
                on_dark(&mut small);
                for quality in [80, 70, 60, 50, 42] {
                    let bytes = jpeg(&small, quality)?;
                    let entry = format!("data:image/jpeg;base64,{}", base64_encode(&bytes));
                    if entry.len() <= BANNER_ROOM {
                        let (w, h, rgba) = decode_jpeg(&bytes, 1024, 1024 * 1024).ok_or("the picture couldn't be shrunk")?;
                        return Ok((entry, Picture { width: w, height: h, rgba }));
                    }
                }
            }
        }
        Kind::Post => {
            let longest = picture.width.max(picture.height);
            // Drawings and pixel art of few colours stay exactly as they are.
            if longest <= POST_SIDE {
                if let Some(made) = png_entry(&picture.rgba, picture.width, picture.height, 256).filter(|(entry, _)| entry.len() <= POST_BYTES / 3 * 4) {
                    return Ok(made);
                }
            }
            for side in [800, 640, 560, 480, 400, 320, 240] {
                let part = f64::from(side.min(longest)) / f64::from(longest);
                let across = |length: u32| ((f64::from(length) * part).round() as u32).clamp(8, POST_SIDE);
                let mut small = cover(picture, across(picture.width), across(picture.height));
                on_dark(&mut small);
                for quality in [80, 70, 60, 50] {
                    let bytes = jpeg(&small, quality)?;
                    if bytes.len() <= POST_BYTES {
                        let (width, height, rgba) = decode_jpeg(&bytes, POST_SIDE, 1024 * 1024).ok_or("the picture couldn't be shrunk")?;
                        return Ok((format!("data:image/jpeg;base64,{}", base64_encode(&bytes)), Picture { width, height, rgba }));
                    }
                }
            }
        }
    }
    Err("that picture can't be made small enough: try a simpler one".to_owned())
}

/// A JPEG has no see-through pixels: they go onto the app's own dark ground.
fn on_dark(picture: &mut Picture) {
    for pixel in picture.rgba.chunks_exact_mut(4) {
        let a = u32::from(pixel[3]);
        for (channel, ground) in pixel[..3].iter_mut().zip([0x17_u32, 0x17, 0x17]) {
            *channel = ((u32::from(*channel) * a + ground * (255 - a)) / 255) as u8;
        }
        pixel[3] = 255;
    }
}

fn jpeg(picture: &Picture, quality: u8) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    let mut encoder = jpeg_encoder::Encoder::new(&mut bytes, quality);
    encoder.set_optimized_huffman_tables(true);
    encoder.set_sampling_factor(jpeg_encoder::SamplingFactor::F_2_2);
    encoder
        .encode(&picture.rgba, picture.width as u16, picture.height as u16, jpeg_encoder::ColorType::Rgba)
        .map_err(|_| "the picture couldn't be shrunk".to_owned())?;
    Ok(bytes)
}

/// A palette PNG of at most `colours` colours; None at 256 when the picture has more than that
/// (256 is taken only when nothing is lost).
fn png_entry(rgba: &[u8], width: u32, height: u32, colours: usize) -> Option<(String, Picture)> {
    let mut counts = std::collections::BTreeMap::<[u8; 4], u32>::new();
    for pixel in rgba.chunks_exact(4) {
        *counts.entry([pixel[0], pixel[1], pixel[2], pixel[3]]).or_default() += 1;
    }
    let palette: Vec<[u8; 4]> = if counts.len() <= colours {
        counts.keys().copied().collect()
    } else if colours == 256 {
        return None;
    } else {
        median_cut(counts.into_iter().collect(), colours)
    };
    let mut near = std::collections::HashMap::<[u8; 4], u8>::new();
    let indices: Vec<u8> = rgba
        .chunks_exact(4)
        .map(|p| {
            let pixel = [p[0], p[1], p[2], p[3]];
            *near.entry(pixel).or_insert_with(|| {
                let far = |c: &[u8; 4]| (0..4).map(|i| (i32::from(c[i]) - i32::from(pixel[i])).pow(2)).sum::<i32>();
                (0..palette.len()).min_by_key(|&i| far(&palette[i])).unwrap_or(0) as u8
            })
        })
        .collect();
    let depth = match palette.len() {
        0..=2 => 1,
        3..=4 => 2,
        5..=16 => 4,
        _ => 8,
    };
    let mut rows = Vec::new();
    for row in indices.chunks(width as usize) {
        for group in row.chunks(8 / depth) {
            let mut byte = 0;
            for (i, index) in group.iter().enumerate() {
                byte |= index << (8 - depth * (i + 1));
            }
            rows.push(byte);
        }
    }
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(png::ColorType::Indexed);
    encoder.set_depth(match depth {
        1 => png::BitDepth::One,
        2 => png::BitDepth::Two,
        4 => png::BitDepth::Four,
        _ => png::BitDepth::Eight,
    });
    encoder.set_palette(palette.iter().flat_map(|c| [c[0], c[1], c[2]]).collect::<Vec<u8>>());
    if palette.iter().any(|c| c[3] < 255) {
        encoder.set_trns(palette.iter().map(|c| c[3]).collect::<Vec<u8>>());
    }
    encoder.set_compression(png::Compression::High);
    encoder.set_filter(png::Filter::NoFilter);
    encoder.write_header().ok()?.write_image_data(&rows).ok()?;
    let shown = indices.iter().flat_map(|&i| palette[i as usize]).collect();
    Some((format!("data:image/png;base64,{}", base64_encode(&bytes)), Picture { width, height, rgba: shown }))
}

/// `count` colours that stand for all of `colours` (each with how often it occurs): the group
/// that varies most is halved until there are enough, and each gives its average.
fn median_cut(colours: Vec<([u8; 4], u32)>, count: usize) -> Vec<[u8; 4]> {
    let spread = |group: &[([u8; 4], u32)]| {
        (0..4)
            .map(|c| {
                let low = group.iter().map(|(p, _)| p[c]).min().unwrap_or(0);
                let high = group.iter().map(|(p, _)| p[c]).max().unwrap_or(0);
                (u64::from(high - low), c)
            })
            .max()
            .unwrap_or((0, 0))
    };
    let weight = |group: &[([u8; 4], u32)]| group.iter().map(|(_, n)| u64::from(*n)).sum::<u64>();
    let mut groups = vec![colours];
    while groups.len() < count {
        let Some(at) = (0..groups.len()).filter(|&i| groups[i].len() > 1).max_by_key(|&i| spread(&groups[i]).0 * weight(&groups[i]).isqrt()) else { break };
        let mut group = groups.swap_remove(at);
        let channel = spread(&group).1;
        group.sort_by_key(|(p, _)| p[channel]);
        let half = weight(&group) / 2;
        let mut seen = 0;
        let cut = group.iter().position(|(_, n)| { seen += u64::from(*n); seen > half }).unwrap_or(0).clamp(1, group.len() - 1);
        let rest = group.split_off(cut);
        groups.push(group);
        groups.push(rest);
    }
    groups
        .iter()
        .map(|group| {
            let all = weight(group).max(1);
            std::array::from_fn(|c| ((group.iter().map(|(p, n)| u64::from(p[c]) * u64::from(*n)).sum::<u64>() + all / 2) / all) as u8)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Something like a photo: smooth shades with fine noise on them.
    fn photo(width: u32, height: u32) -> Picture {
        let mut seed = 7_u32;
        let mut rgba = Vec::new();
        for y in 0..height {
            for x in 0..width {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                let noise = (seed >> 16) % 24;
                rgba.extend_from_slice(&[(x * 200 / width + noise) as u8, (y * 200 / height + noise) as u8, ((x + y) * 200 / (width + height) + noise) as u8, 255]);
            }
        }
        Picture { width, height, rgba }
    }

    #[test]
    fn a_photo_fits_as_an_avatar_and_as_a_banner_and_reads_back_as_shown() {
        for (width, height) in [(1600, 1200), (900, 1600), (300, 300), (40, 700)] {
            let from = photo(width, height);
            let (entry, shown) = pack(&from, Kind::Avatar).unwrap();
            assert!(entry.len() <= AVATAR_ROOM && shown.width >= 64 && shown.width == shown.height, "{} {}", entry.len(), shown.width);
            let read = crate::avatar::pixels(&entry).unwrap();
            assert_eq!(read["pixels"], json!(base64_encode(&shown.rgba)), "every reader draws what was shown");
            let (entry, shown) = pack(&from, Kind::Banner).unwrap();
            assert!(entry.len() <= BANNER_ROOM && shown.width >= 240 && shown.width == shown.height * 3, "{} {}", entry.len(), shown.width);
            let read = crate::avatar::banner_pixels(&entry).unwrap();
            assert_eq!(read["pixels"], json!(base64_encode(&shown.rgba)));
        }
    }

    #[test]
    fn a_posts_picture_keeps_its_shape_and_reads_back_as_shown() {
        for (width, height) in [(1600, 1200), (900, 1600), (300, 300), (5000, 40)] {
            let from = photo(width, height);
            let (entry, shown) = pack(&from, Kind::Post).unwrap();
            assert!(entry.len() <= 40_100 && shown.width.max(shown.height) <= 800, "{} {}x{}", entry.len(), shown.width, shown.height);
            if width < 5000 {
                let (was, is) = (f64::from(width) / f64::from(height), f64::from(shown.width) / f64::from(shown.height));
                assert!((was / is - 1.0).abs() < 0.02 && shown.width.max(shown.height) >= 300, "{}x{}", shown.width, shown.height);
            }
            let read = of_post(&entry).unwrap();
            assert_eq!((&read["width"], &read["pixels"]), (&json!(shown.width), &json!(base64_encode(&shown.rgba))));
        }
        let art = Picture { width: 200, height: 100, rgba: (0..20_000).flat_map(|i| [(i % 7 * 30) as u8, 90, 200, 255]).collect() };
        let (entry, shown) = pack(&art, Kind::Post).unwrap();
        assert!(entry.starts_with("data:image/png") && shown.rgba == art.rgba);
    }

    #[test]
    fn a_strangers_picture_is_drawn_only_within_the_limits() {
        let large = Picture { width: 1200, height: 900, rgba: vec![9; 1200 * 900 * 4] };
        let bytes = jpeg(&large, 50).unwrap();
        assert!(bytes.len() < POST_BYTES, "small as a file");
        for bad in [format!("data:image/jpeg;base64,{}", base64_encode(&bytes)), png_entry(&large.rgba, 1200, 900, 256).unwrap().0, String::new(), "data:image/jpeg;base64,!!".into(),
                    "data:image/svg+xml;base64,AAAA".into(), format!("data:image/png;base64,{}", "A".repeat(60_000)), format!("data:image/jpeg;base64,{}", base64_encode(&[0xff, 0xd8, 0xff, 0, 1, 2]))] {
            assert!(of_post(&bad).is_err(), "{}", &bad[..bad.len().min(40)]);
        }
    }

    #[test]
    fn small_pixel_art_is_kept_exactly() {
        let art = Picture { width: 24, height: 24, rgba: (0..576).flat_map(|i| if i % 5 == 0 { [0, 0, 0, 0] } else { [(i % 7 * 30) as u8, 90, 200, 255] }).collect() };
        let (entry, shown) = pack(&art, Kind::Avatar).unwrap();
        assert_eq!((shown.width, shown.rgba.clone()), (24, art.rgba.clone()));
        assert_eq!(crate::avatar::pixels(&entry).unwrap()["pixels"], json!(base64_encode(&art.rgba)));
    }

    #[test]
    fn a_picture_is_turned_the_right_way_up() {
        // 2×1: red, blue. Held so that it must turn a quarter clockwise, red ends on top.
        let two = Picture { width: 2, height: 1, rgba: vec![255, 0, 0, 255, 0, 0, 255, 255] };
        let up = turn(two.clone(), 6);
        assert_eq!((up.width, up.height, &up.rgba[..4]), (1, 2, &[255, 0, 0, 255][..]));
        assert_eq!(&turn(two.clone(), 8).rgba[..4], &[0, 0, 255, 255]);
        assert_eq!(&turn(two, 3).rgba[..4], &[0, 0, 255, 255]);
        let mut jpeg = vec![0xff, 0xd8, 0xff, 0xe1, 0, 34];
        jpeg.extend_from_slice(b"Exif\0\0MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0");
        assert_eq!(orientation(&jpeg), 6);
        for cut in 0..jpeg.len() {
            orientation(&jpeg[..cut]);
        }
    }

    #[test]
    fn what_is_not_a_picture_is_refused_in_words() {
        let dir = std::env::temp_dir().join(format!("names-picture-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let text = dir.join("notes.png");
        std::fs::write(&text, "hello").unwrap();
        assert!(prepare(text.to_str().unwrap(), Kind::Avatar).unwrap_err().contains("PNG or a JPEG"));
        std::fs::write(&text, b"\x89PNG\r\n\x1a\nbroken").unwrap();
        assert!(prepare(text.to_str().unwrap(), Kind::Avatar).unwrap_err().contains("damaged"));
        assert!(prepare("notes.png", Kind::Avatar).unwrap_err().contains("full path"));
        assert!(prepare(dir.to_str().unwrap(), Kind::Avatar).unwrap_err().contains("isn't a file"));
        assert!(prepare("/no/such/file.png", Kind::Banner).unwrap_err().contains("can't be read"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
