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
/// A picture in a room or a private conversation, which goes in larger pieces (Somewhere 0.7.0): at most so many bytes
/// and so long. One that comes out within POST_BYTES goes in the small pieces, which Somewhere before 0.7.0 draws
/// with `of_post`: so it is never longer than a post's.
pub const PHOTO_BYTES: usize = 100_000;
const PHOTO_SIDE: u32 = 1280;
/// A room's banner in Somewhere 0.7.0, three wide and one high: at most so many bytes and so wide.
pub const COVER_BYTES: usize = 60_000;
const COVER_WIDTH: u32 = 1200;
/// How wide the drawing of one is: Somewhere makes the banner for its older versions from it, and takes no larger one.
const COVER_SHOWN: u32 = 600;
/// The longest side of the pixels `prepare` shows of one: an app draws them one by one.
const SHOWN_SIDE: u32 = 720;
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
    Photo,
    Cover,
}

impl Kind {
    pub fn parse(word: &str) -> Result<Self, String> {
        match word {
            "avatar" => Ok(Self::Avatar),
            "banner" => Ok(Self::Banner),
            "post" => Ok(Self::Post),
            "photo" => Ok(Self::Photo),
            "cover" => Ok(Self::Cover),
            _ => Err("a picture is an avatar, a banner, a post's, a photo or a cover".to_owned()),
        }
    }
}

/// The file at `path` as the entry for `kind`: `{entry, width, height, pixels}`, `pixels` as
/// `avatar` answers them, for the app to show before anything is saved. Of a photo and a cover they are the
/// small ones, as `of_photo` answers them for 720 and 600.
pub fn prepare(path: &str, kind: Kind) -> Result<Value, String> {
    let picture = open(path)?;
    let (entry, shown) = pack(&picture, kind)?;
    Ok(match kind {
        Kind::Photo => with_entry(drawn(shown, SHOWN_SIDE), entry),
        Kind::Cover => with_entry(drawn(shown, COVER_SHOWN), entry),
        _ => json!({ "entry": entry, "width": shown.width, "height": shown.height, "pixels": base64_encode(&shown.rgba) }),
    })
}

/// The pixels of a post's picture, `{width, height, pixels}`: it comes from a stranger, so nothing over
/// what `prepare` makes is read or drawn.
pub fn of_post(entry: &str) -> Result<Value, String> {
    let (width, height, rgba) = strangers(entry, POST_BYTES, POST_SIDE)?;
    Ok(json!({ "width": width, "height": height, "pixels": base64_encode(&rgba) }))
}

/// The pixels of a picture out of a room or a conversation, `{width, height, pixels, full_width, full_height}`: at most
/// `side` long, or as they are when `side` is empty. Within the limits of a photo, checked before anything is decoded.
pub fn of_photo(entry: &str, side: &str) -> Result<Value, String> {
    let most = match side {
        "" => PHOTO_SIDE,
        _ => side.parse().ok().filter(|most| (16..=PHOTO_SIDE).contains(most) && !side.starts_with('+')).ok_or("the side is a number from 16 to 1280, or nothing for all of it")?,
    };
    let (width, height, rgba) = strangers(entry, PHOTO_BYTES, PHOTO_SIDE)?;
    Ok(drawn(Picture { width, height, rgba }, most))
}

/// `picture` for the screen, at most `most` long.
fn drawn(picture: Picture, most: u32) -> Value {
    let (full_width, full_height) = (picture.width, picture.height);
    let shown = if full_width.max(full_height) <= most { picture } else { within(&picture, most) };
    json!({ "width": shown.width, "height": shown.height, "pixels": base64_encode(&shown.rgba), "full_width": full_width, "full_height": full_height })
}

fn with_entry(mut answer: Value, entry: String) -> Value {
    answer["entry"] = json!(entry);
    answer
}

/// `picture` in its shape, scaled down until its longest side is `side`.
fn within(picture: &Picture, side: u32) -> Picture {
    let longest = picture.width.max(picture.height);
    let across = |length: u32| ((f64::from(length) * f64::from(side.min(longest)) / f64::from(longest)).round() as u32).clamp(1, side);
    cover(picture, across(picture.width), across(picture.height))
}

/// A picture that came from someone else, decoded when it is at most `bytes` long and its sides at most `side`.
fn strangers(entry: &str, bytes: usize, side: u32) -> Result<(u32, u32, Vec<u8>), String> {
    const NO: &str = "that picture can't be shown";
    let packed = entry.strip_prefix("data:image/jpeg;base64,").or_else(|| entry.strip_prefix("data:image/png;base64,")).ok_or(NO)?;
    if packed.len() > bytes.div_ceil(3) * 4 {
        return Err(NO.to_owned());
    }
    let bytes = crate::avatar::base64_decode(packed).ok_or(NO)?;
    let most = u64::from(side) * u64::from(side);
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) { decode_jpeg(&bytes, side, most) } else { decode_png_within(&bytes, side, most) }.ok_or_else(|| NO.to_owned())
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
        Kind::Photo => {
            let longest = picture.width.max(picture.height);
            // What a post may hold is a post's: nothing in between, small as a file but too long for `of_post`.
            let fits = |bytes: usize, side: u32| bytes <= PHOTO_BYTES && (bytes > POST_BYTES || side <= POST_SIDE);
            if longest <= PHOTO_SIDE {
                if let Some(made) = png_entry(&picture.rgba, picture.width, picture.height, 256).filter(|(entry, _)| fits(bytes_of(entry), longest)) {
                    return Ok(made);
                }
            }
            'sides: for side in [1280, 1120, 960, 800, 640, 480] {
                let side = side.min(longest);
                let mut small = within(picture, side);
                on_dark(&mut small);
                for quality in [90, 80, 70, 60] {
                    let bytes = jpeg(&small, quality)?;
                    if bytes.len() > PHOTO_BYTES {
                        continue;
                    }
                    if !fits(bytes.len(), side) {
                        break 'sides;
                    }
                    let (width, height, rgba) = decode_jpeg(&bytes, PHOTO_SIDE, u64::from(PHOTO_SIDE) * u64::from(PHOTO_SIDE)).ok_or("the picture couldn't be shrunk")?;
                    return Ok((format!("data:image/jpeg;base64,{}", base64_encode(&bytes)), Picture { width, height, rgba }));
                }
            }
            return pack(picture, Kind::Post);
        }
        Kind::Cover => {
            // Three to one exactly, and no larger than the part of the picture it shows.
            let high = (picture.width / 3).min(picture.height).min(COVER_WIDTH / 3).max(1);
            for part in [100, 85, 70, 55, 40] {
                let height = (high * part / 100).max(1);
                let mut small = cover(picture, height * 3, height);
                on_dark(&mut small);
                // The best quality that fits, if one worth seeing does.
                let (mut fits, mut low, mut high) = (None, 60_u8, 95_u8);
                while low <= high {
                    let quality = if fits.is_none() && high == 95 && low == 60 { 95 } else { low.midpoint(high) };
                    let bytes = jpeg(&small, quality)?;
                    if bytes.len() <= COVER_BYTES {
                        fits = Some(bytes);
                        low = quality + 1;
                    } else {
                        high = quality - 1;
                    }
                }
                if let Some(bytes) = fits {
                    let (width, height, rgba) = decode_jpeg(&bytes, COVER_WIDTH, u64::from(COVER_WIDTH) * u64::from(COVER_WIDTH)).ok_or("the picture couldn't be shrunk")?;
                    return Ok((format!("data:image/jpeg;base64,{}", base64_encode(&bytes)), Picture { width, height, rgba }));
                }
            }
        }
    }
    Err("that picture can't be made small enough: try a simpler one".to_owned())
}

/// How many bytes an entry's picture has.
fn bytes_of(entry: &str) -> usize {
    let packed = entry.split_once(',').map_or(entry, |(_, packed)| packed);
    packed.len() / 4 * 3 - packed.bytes().rev().take_while(|b| *b == b'=').count()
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

    /// Fine detail everywhere, as leaves or gravel have: `grain` says how much.
    fn detailed(width: u32, height: u32, grain: u32) -> Picture {
        let mut from = photo(width, height);
        let mut seed = 11_u32;
        for (i, pixel) in from.rgba.chunks_exact_mut(4).enumerate() {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let (x, y) = (i as u32 % width, i as u32 / width);
            let leaf = ((x / 5 * 7919 + y / 5 * 104_729) % 97) * grain / 97 + (seed >> 16) % (grain / 4 + 1);
            for c in &mut pixel[..3] {
                *c = c.saturating_add(leaf as u8);
            }
        }
        from
    }

    const GOLDEN: [(usize, u64, u64); 4] = [
        (29_383, 6_666_441_617_683_763_119, 10_248_654_753_349_575_513),
        (19_711, 13_647_818_295_953_308_460, 412_168_116_587_732_733),
        (39_143, 12_151_412_828_317_602_245, 1_206_003_870_768_415_284),
        (290, 15_693_786_845_035_260_887, 2_355_017_085_188_297_180),
    ];

    fn sum(text: &str) -> u64 {
        text.bytes().fold(0xcbf2_9ce4_8422_2325, |a, b| (a ^ u64::from(b)).wrapping_mul(0x100_0000_01b3))
    }

    #[test]
    fn a_posts_picture_is_byte_for_byte_what_0266_made() {
        let art = Picture { width: 200, height: 100, rgba: (0..20_000).flat_map(|i| [(i % 7 * 30) as u8, 90, 200, 255]).collect() };
        let made: Vec<(usize, u64, u64)> = [photo(1600, 1200), photo(300, 300), detailed(900, 1600, 120), art]
            .iter()
            .map(|from| pack(from, Kind::Post).unwrap().0)
            .map(|entry| (entry.len(), sum(&entry), sum(&of_post(&entry).unwrap().to_string())))
            .collect();
        assert_eq!(made, GOLDEN);
    }

    #[test]
    fn a_photo_is_as_sharp_as_its_bytes_allow() {
        for (from, least) in [(detailed(2400, 1800, 60), 800), (detailed(1500, 2000, 10), 1120), (detailed(1280, 720, 24), 1120)] {
            let (entry, shown) = pack(&from, Kind::Photo).unwrap();
            let (bytes, longest) = (bytes_of(&entry), shown.width.max(shown.height));
            assert!(bytes > POST_BYTES && bytes <= PHOTO_BYTES && (least..=1280).contains(&longest), "{bytes} {longest}");
            let (was, is) = (f64::from(from.width) / f64::from(from.height), f64::from(shown.width) / f64::from(shown.height));
            assert!((was / is - 1.0).abs() < 0.01);
            let all = of_photo(&entry, "").unwrap();
            assert_eq!((&all["width"], &all["full_height"], &all["pixels"]), (&json!(shown.width), &json!(shown.height), &json!(base64_encode(&shown.rgba))));
            let small = of_photo(&entry, "720").unwrap();
            let (w, h) = (small["width"].as_u64().unwrap(), small["height"].as_u64().unwrap());
            assert_eq!((w.max(h), &small["full_width"], &small["full_height"]), (720, &json!(shown.width), &json!(shown.height)));
            assert_eq!(small["pixels"].as_str().unwrap().len() as u64, (w * h * 4).div_ceil(3) * 4);
            assert!(of_post(&entry).is_err(), "over a post's limits");
        }
    }

    /// Somewhere sends up to 30,000 bytes in the small pieces, and 0.6.4 draws those with `of_post`.
    #[test]
    fn a_photo_that_goes_in_small_pieces_is_drawn_as_a_post_too() {
        let flat = |width: u32, height: u32| Picture { width, height, rgba: (0..width * height).flat_map(|i| [(i / width / 40 * 20 % 200) as u8, 90, 200, 255]).collect() };
        for from in [flat(1280, 900), flat(1100, 60), flat(3000, 2000), photo(300, 200), photo(20, 900), photo(5000, 40), flat(8, 8), flat(1, 1300)] {
            let (entry, shown) = pack(&from, Kind::Photo).unwrap();
            let bytes = bytes_of(&entry);
            assert!(bytes <= PHOTO_BYTES);
            assert_eq!(bytes <= POST_BYTES, of_post(&entry).is_ok(), "{bytes} bytes, {}x{}", shown.width, shown.height);
            assert!(of_photo(&entry, "720").is_ok());
        }
        // Pixel art of few colours, too large for a post, stays exactly as it is.
        let mut seed = 5_u32;
        let art = Picture { width: 1200, height: 700, rgba: (0..840_000).flat_map(|i| { if i % 5 == 0 { seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345); } [(seed >> 30) as u8 * 60, 90, 200, 255] }).collect() };
        let (entry, shown) = pack(&art, Kind::Photo).unwrap();
        assert!(entry.starts_with("data:image/png") && bytes_of(&entry) > POST_BYTES && shown.rgba == art.rgba, "{}", bytes_of(&entry));
    }

    /// Bytes nothing can be saved on.
    fn noise(width: u32, height: u32) -> Picture {
        let mut seed = 3_u32;
        let rgba = (0..width * height * 4)
            .map(|i| {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                if i % 4 == 3 { 255 } else { (seed >> 16) as u8 }
            })
            .collect();
        Picture { width, height, rgba }
    }

    #[test]
    fn a_cover_is_three_to_one_and_never_enlarged() {
        for (width, height, want) in [(2400, 1800, 1200), (1200, 400, 1200), (900, 1600, 900), (1000, 200, 600), (5000, 40, 120), (40, 700, 39), (3, 1, 3), (1, 1, 3), (2, 900, 3), (900, 1, 3)] {
            let (entry, shown) = pack(&photo(width, height), Kind::Cover).unwrap();
            assert_eq!((shown.width, shown.height), (want, want / 3), "{width}x{height}");
            assert!(entry.starts_with("data:image/jpeg;base64,") && bytes_of(&entry) <= COVER_BYTES);
            let read = of_photo(&entry, "").unwrap();
            assert_eq!((&read["width"], &read["pixels"]), (&json!(want), &json!(base64_encode(&shown.rgba))), "read as a photo is");
            assert!(of_photo(&entry, "600").is_ok());
        }
    }

    #[test]
    fn a_cover_is_as_good_as_its_bytes_allow() {
        // A smooth one keeps the best quality, a detailed one fills the room and stays wide, noise gets smaller.
        let smooth = Picture { width: 1500, height: 500, rgba: (0..750_000_u32).flat_map(|i| [(i % 1500 / 8) as u8, (i / 1500 / 3) as u8, 90, 255]).collect() };
        let (entry, _) = pack(&smooth, Kind::Cover).unwrap();
        let mut again = cover(&smooth, 1200, 400);
        on_dark(&mut again);
        assert_eq!(entry, format!("data:image/jpeg;base64,{}", base64_encode(&jpeg(&again, 95).unwrap())));
        for (grain, wide) in [(24, 1200), (60, 1020)] {
            let from = detailed(2400, 1800, grain);
            let (entry, shown) = pack(&from, Kind::Cover).unwrap();
            assert_eq!(shown.width, wide, "{grain}: {}", bytes_of(&entry));
            let mut small = cover(&from, wide, wide / 3);
            on_dark(&mut small);
            let at = (60..=95).find(|q| base64_encode(&jpeg(&small, *q).unwrap()) == entry[23..]).unwrap();
            assert!(at == 95 || jpeg(&small, at + 1).unwrap().len() > COVER_BYTES, "the next quality wouldn't fit: {at}");
        }
        let (entry, shown) = pack(&noise(1200, 400), Kind::Cover).unwrap();
        assert!(bytes_of(&entry) <= COVER_BYTES && (300..1200).contains(&shown.width) && shown.width == shown.height * 3, "{}", shown.width);
    }

    #[test]
    fn a_cover_shows_the_middle_on_the_dark_ground() {
        // Red above, green in the middle, blue below; and one that is all see-through.
        let bands = Picture { width: 300, height: 300, rgba: (0..90_000).flat_map(|i| match i / 300 / 100 { 0 => [255, 0, 0, 255], 1 => [0, 255, 0, 255], _ => [0, 0, 255, 255] }).collect() };
        let (_, shown) = pack(&bands, Kind::Cover).unwrap();
        assert!(shown.rgba.chunks_exact(4).all(|p| p[1] > 200 && p[0] < 60 && p[2] < 60));
        let (_, shown) = pack(&Picture { width: 30, height: 10, rgba: vec![0; 1200] }, Kind::Cover).unwrap();
        assert!(shown.rgba.chunks_exact(4).all(|p| p[3] == 255 && p[..3].iter().all(|c| c.abs_diff(0x17) < 3)));
    }

    #[test]
    fn a_covers_answer_has_a_small_drawing_and_nothing_of_the_file() {
        let dir = std::env::temp_dir().join(format!("names-cover-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("held.jpg");
        // Taller than wide by its own word: a quarter turn, with a place and a name in it.
        let plain = jpeg(&photo(900, 1500), 80).unwrap();
        let mut said = b"Exif\0\0MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0".to_vec();
        said.extend_from_slice(b"GPS 52.5N 13.4E Somebody");
        let mut file = vec![0xff, 0xd8, 0xff, 0xe1];
        file.extend_from_slice(&(said.len() as u16 + 2).to_be_bytes());
        file.extend_from_slice(&said);
        file.extend_from_slice(&plain[2..]);
        std::fs::write(&path, &file).unwrap();
        let made = prepare(path.to_str().unwrap(), Kind::parse("cover").unwrap()).unwrap();
        let _ = std::fs::remove_dir_all(dir);
        assert_eq!([&made["full_width"], &made["full_height"], &made["width"], &made["height"]], [1200, 400, 600, 200], "turned first: 1500 wide");
        assert_eq!(made["pixels"].as_str().unwrap().len(), (600_usize * 200 * 4).div_ceil(3) * 4);
        let entry = made["entry"].as_str().unwrap();
        let bytes = crate::avatar::base64_decode(entry.split_once(',').unwrap().1).unwrap();
        for word in [&b"Exif"[..], b"GPS", b"Somebody"] {
            assert!(!bytes.windows(word.len()).any(|w| w == word));
        }
        let read = of_photo(entry, "600").unwrap();
        assert_eq!([&read["width"], &read["height"], &read["pixels"]], [&made["width"], &made["height"], &made["pixels"]]);
        assert!(Kind::parse("Cover").unwrap_err().contains("or a cover"));
    }

    #[test]
    fn bytes_are_counted_without_the_filling() {
        for n in 0..9 {
            assert_eq!(bytes_of(&format!("data:image/png;base64,{}", base64_encode(&vec![7; n]))), n);
        }
    }

    #[test]
    fn a_strangers_photo_is_drawn_only_within_the_limits() {
        let jpeg_of = |width: u32, height: u32| format!("data:image/jpeg;base64,{}", base64_encode(&jpeg(&Picture { width, height, rgba: vec![9; (width * height * 4) as usize] }, 50).unwrap()));
        let png_of = |width: u32, height: u32| png_entry(&vec![9; (width * height * 4) as usize], width, height, 256).unwrap().0;
        assert!(of_photo(&jpeg_of(1280, 1280), "").is_ok() && of_photo(&png_of(1280, 16), "").is_ok());
        for bad in [jpeg_of(1281, 16), jpeg_of(16, 1281), png_of(1281, 16), png_of(16, 1281), String::new(), "data:image/jpeg;base64,!!".into(), "data:image/svg+xml;base64,AAAA".into(),
                    format!("data:image/png;base64,{}", "A".repeat(133_340)), format!("data:image/jpeg;base64,{}", base64_encode(&[0xff, 0xd8, 0xff, 0, 1, 2]))] {
            for side in ["", "720"] {
                assert!(of_photo(&bad, side).is_err(), "{}", &bad[..bad.len().min(40)]);
            }
        }
        // Bytes behind the picture count too.
        let whole = jpeg(&photo(64, 64), 80).unwrap();
        for (long, good) in [(PHOTO_BYTES, true), (PHOTO_BYTES + 3, false)] {
            let mut bytes = whole.clone();
            bytes.resize(long, 0);
            assert_eq!(of_photo(&format!("data:image/jpeg;base64,{}", base64_encode(&bytes)), "").is_ok(), good, "{long}");
        }
        for side in ["0", "15", "1281", "-1", "+720", "720.5", " 720", "x", "99999999999999999999"] {
            assert!(of_photo(&jpeg_of(64, 64), side).unwrap_err().contains("16 to 1280"), "{side}");
        }
        for (side, long) in [("16", 16), ("64", 64), ("1280", 64)] {
            assert_eq!(of_photo(&jpeg_of(64, 64), side).unwrap()["width"], long);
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
