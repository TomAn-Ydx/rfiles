//! Media/document properties from the Windows property system (duration, resolution, frame
//! rate, bitrate, camera…), formatted by Windows itself (localized). Blocking: off the UI thread.
// The Linux implementation: a picture reports the resolution its own EXIF orientation leaves it
// at and the camera's position when its EXIF carries one; a video's resolution and duration
// come from the player's own demuxers, which the preview pane appends (rf_player::facts).
// Everything else has no Linux property handler yet.
use std::path::Path;
/// Returns non-empty properties as (label, value).
pub fn media_props(path: &Path) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    // a header-only read, so cheap enough for the preview pane's background task; None for
    // anything that is not a picture whose size the app knows how to read
    if let Some((w, h)) = crate::look::decode::dimensions(path) {
        out.push(("Resolution", format!("{w} px x {h} px")));
    }
    if let Some((lat, lon)) = gps(path) {
        out.push(("Location", format!("{lat:.6}, {lon:.6}")));
    }
    out
}

/// Decimal degrees of the file's GPS position, negative west and south; `None` when no EXIF
/// carries a position. The coordinates arrive as the degrees/minutes/seconds string kamadak-exif
/// renders ("51.5079 deg 30.48 min 28.44 sec N") — its rational accessor is not public — and the
/// reference letter after the seconds signs it.
fn gps(path: &Path) -> Option<(f64, f64)> {
    let raw = exif_raw(path)?;
    let ex = exif::Reader::new().read_raw(raw).ok()?;
    let lat = dms(&ex.get_field(exif::Tag::GPSLatitude, exif::In::PRIMARY)?.display_value().with_unit(&ex).to_string())?;
    let lon = dms(&ex.get_field(exif::Tag::GPSLongitude, exif::In::PRIMARY)?.display_value().with_unit(&ex).to_string())?;
    Some((lat, lon))
}
fn dms(s: &str) -> Option<f64> {
    let t: Vec<&str> = s.split_whitespace().collect();
    if t.len() < 6 {
        return None;
    }
    let (d, m, sec) = (t[0].parse::<f64>().ok()?, t[2].parse::<f64>().ok()?, t[4].parse::<f64>().ok()?);
    // the reference letter arrives either on its own ("… sec W") or glued to the seconds
    // ("… secW"), kamadak's unit display adding no space of its own
    let letter = match t.get(6).copied() {
        Some(l) if l.len() == 1 => l,
        _ => t.last()?.strip_prefix("sec").unwrap_or_default(),
    };
    let sign = match letter {
        "S" | "W" => -1.0,
        _ => 1.0,
    };
    Some(sign * (d + m / 60.0 + sec / 3600.0))
}
/// The EXIF note a file carries: what the image crate's decoder exposes (a JPEG's APP1, a PNG's
/// eXIf, WebP), or for HEIF the box the image crate does not read.
fn exif_raw(path: &Path) -> Option<Vec<u8>> {
    use image::ImageDecoder;
    if let Ok(r) = image::ImageReader::open(path).and_then(|r| r.with_guessed_format()) {
        if let Ok(mut d) = r.into_decoder() {
            if let Some(raw) = d.exif_metadata().ok().flatten() {
                return Some(raw);
            }
        }
    }
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    if crate::look::decode::HEIF_EXTENSIONS.contains(&ext.as_str()) {
        use std::io::Read;
        // the `meta` box comes first in practice; a megabyte is plenty
        let mut head = Vec::new();
        std::fs::File::open(path).ok()?.take(1 << 20).read_to_end(&mut head).ok()?;
        return crate::look::heif::exif(&head).map(|t| t.to_vec());
    }
    None
}
