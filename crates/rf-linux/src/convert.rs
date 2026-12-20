//! The converter's picture work on Linux: a picture file is decoded here (`look::decode::decode_whole`: the image crate, resvg for
//! SVG, jxl-oxide, and libheif's / libavif's and dcraw's command-line decoders for HEIC, AVIF and camera RAW when they are
//! installed) and written by `rf_convert` next to the original. Nothing is ever replaced, and the desktop's thumbnail is never
//! taken for the picture.
//!
//! Ported from upstream rustyfiles' Windows layer (`rf_win::convert`). Many files run side by side on a few threads of their own:
//! a decoded 24-megapixel photo is about 100 MB, and one thread a core would ask for gigabytes at once.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use rayon::prelude::*;
use rf_convert::{Picture, PictureFormat, PictureOptions};

/// The source's EXIF note as the result is to carry it, when `options` ask for it and `format` holds one (JPEG, PNG, WebP).
fn exif_for(source: &Path, format: PictureFormat, options: &PictureOptions) -> Option<Vec<u8>> {
    if options.metadata == rf_convert::Metadata::Remove || !matches!(format, PictureFormat::Jpeg | PictureFormat::Png | PictureFormat::Webp) {
        return None;
    }
    rf_convert::read_exif(source).and_then(|raw| rf_convert::prepare_exif(&raw, options.metadata))
}

/// BGRA (what the decoders here give) to RGBA, in place.
pub(crate) fn rgba_of(mut data: Vec<u8>) -> Vec<u8> {
    for px in data.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    data
}

/// One picture: `source` decoded, written as `format` into the folder it is in. Gives the new file.
///
/// Three ways in, by what the source is: a 16-bit PNG or TIFF going to PNG or TIFF stays 16-bit (the decoders below give 8 bits); an
/// animation going to GIF, PNG or WebP keeps its frames; anything else is its first frame as 8-bit RGBA.
pub fn picture(source: &Path, format: PictureFormat, options: &PictureOptions) -> anyhow::Result<PathBuf> {
    let dir = source.parent().ok_or_else(|| anyhow::anyhow!("{} has no folder", source.display()))?;
    let name = rf_convert::target_name(source, format.ext());
    let exif = exif_for(source, format, options);
    if matches!(format, PictureFormat::Png | PictureFormat::Tiff)
        && let Some(deep) = rf_convert::read_deep(source)
    {
        let bytes = rf_convert::encode_deep(&deep, format, options, exif.as_deref())?;
        drop(deep);
        return Ok(rf_convert::write_new(dir, &name, &bytes)?);
    }
    // (a drawing has no size of its own in pixels: it is drawn at the size asked for, not made big and then small)
    let ext = rf_convert::ext_of(source);
    let max_side = if matches!(ext.as_str(), "svg" | "svgz") { options.max_side.unwrap_or(u32::MAX) } else { u32::MAX };
    let decoded = crate::look::decode::decode_whole(source, max_side)?;
    let bytes = if decoded.frames.len() > 1 && !options.first_frame_only && rf_convert::holds_animation(format) {
        let frames: Vec<rf_convert::Frame> =
            decoded.frames.into_iter().map(|(f, delay_ms)| rf_convert::Frame { width: f.width, height: f.height, rgba: rgba_of(f.data), delay_ms }).collect();
        rf_convert::encode_animation(&frames, format, options)?
    } else {
        let (frame, _) = decoded.frames.into_iter().next().ok_or_else(|| anyhow::anyhow!("the picture has no frame"))?;
        let rgba = rgba_of(frame.data);
        rf_convert::encode_picture_with(Picture { width: frame.width, height: frame.height, rgba: &rgba }, format, options, exif.as_deref())?
    };
    Ok(rf_convert::write_new(dir, &name, &bytes)?)
}

/// What became of one file of a batch.
pub struct Outcome {
    pub source: PathBuf,
    /// The new file, or why there is none.
    pub result: anyhow::Result<PathBuf>,
}

/// How many pictures are worked on at once (see the top of this file).
fn workers() -> usize {
    (std::thread::available_parallelism().map_or(2, |n| n.get()) / 2).clamp(1, 6)
}

/// Converts `sources` to `format`, a few at a time. `progress(done, total, name)` is called from the workers as each file ends.
/// `cancel` stops the files not yet begun (one in work is finished: a half-written file is never left). The outcomes come in the
/// order of `sources`; a file that was not begun is not among them.
pub fn pictures(sources: &[PathBuf], format: PictureFormat, options: &PictureOptions, cancel: &AtomicBool, progress: &(dyn Fn(u32, u32, &str) + Sync)) -> Vec<Outcome> {
    pictures_with(sources, cancel, progress, &|source| picture(source, format, options))
}

/// A batch run with the caller's choice of how to convert each file.
pub fn pictures_with(
    sources: &[PathBuf],
    cancel: &AtomicBool,
    progress: &(dyn Fn(u32, u32, &str) + Sync),
    convert: &(dyn Fn(&Path) -> anyhow::Result<PathBuf> + Sync),
) -> Vec<Outcome> {
    let total = sources.len() as u32;
    let done = AtomicU32::new(0);
    let run = || {
        sources
            .par_iter()
            .filter_map(|source| {
                if cancel.load(Ordering::Relaxed) {
                    return None;
                }
                let result = convert(source);
                let name = source.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                progress(done.fetch_add(1, Ordering::Relaxed) + 1, total, &name);
                Some(Outcome { source: source.clone(), result })
            })
            .collect()
    };
    match rayon::ThreadPoolBuilder::new().num_threads(workers().min(sources.len().max(1))).thread_name(|i| format!("convert-{i}")).build() {
        Ok(pool) => pool.install(run),
        // (no threads to be had: one after the other on this one)
        Err(_) => run(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rf-linux-convert-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn photo(path: &Path, w: u32, h: u32) {
        image::RgbaImage::from_fn(w, h, |x, y| image::Rgba([(x * 255 / w) as u8, (y * 255 / h) as u8, 90, 255])).save(path).unwrap();
    }

    #[test]
    fn a_picture_is_written_next_to_its_original_and_the_original_stays() {
        let dir = folder("one");
        let src = dir.join("a.png");
        photo(&src, 300, 200);
        let before = std::fs::read(&src).unwrap();
        let out = picture(&src, PictureFormat::Jpeg, &PictureOptions::default()).unwrap();
        assert_eq!(out, dir.join("a.jpg"));
        assert_eq!(std::fs::read(&src).unwrap(), before, "the original is not touched");
        let made = image::open(&out).unwrap();
        assert_eq!((made.width(), made.height()), (300, 200), "the whole picture, not a thumbnail of it");
        // colours come through the right way round (BGRA in, RGBA out): the top-right corner is red
        let px = made.to_rgb8().get_pixel(299, 0).0;
        assert!(px[0] > 200 && px[2] < 140, "{px:?}");
        // a second run keeps the first result
        assert_eq!(picture(&src, PictureFormat::Jpeg, &PictureOptions::default()).unwrap(), dir.join("a (2).jpg"));
        // the longest side asked for
        let small = picture(&src, PictureFormat::Webp, &PictureOptions { max_side: Some(150), ..Default::default() }).unwrap();
        assert_eq!(image::image_dimensions(&small).unwrap(), (150, 100));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_svg_is_drawn_at_the_size_asked_for() {
        let dir = folder("svg");
        let src = dir.join("d.svg");
        std::fs::write(&src, r#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"><rect width="40" height="20" fill="blue"/></svg>"#).unwrap();
        let out = picture(&src, PictureFormat::Png, &PictureOptions { max_side: Some(400), ..Default::default() }).unwrap();
        assert_eq!(image::image_dimensions(&out).unwrap(), (400, 200));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_batch_reports_every_file_and_a_broken_one_does_not_stop_the_rest() {
        let dir = folder("batch");
        let mut files: Vec<PathBuf> = ["a.png", "b.bmp", "c.gif"].iter().map(|n| dir.join(n)).collect();
        for f in &files {
            photo(f, 64, 48);
        }
        let broken = dir.join("broken.png");
        std::fs::write(&broken, b"this is no picture").unwrap();
        files.push(broken.clone());
        let calls = AtomicU32::new(0);
        let out = pictures(&files, PictureFormat::Png, &PictureOptions::default(), &AtomicBool::new(false), &|done, total, _| {
            assert!(done >= 1 && done <= total && total == 4);
            calls.fetch_add(1, Ordering::Relaxed);
        });
        assert_eq!(calls.load(Ordering::Relaxed), 4);
        assert_eq!(out.len(), 4);
        for o in &out {
            if o.source == broken {
                assert!(o.result.is_err(), "a file that is no picture is an error, not a thumbnail");
            } else {
                let made = o.result.as_ref().unwrap_or_else(|e| panic!("{}: {e:#}", o.source.display()));
                assert!(image::open(made).is_ok(), "{}", made.display());
            }
        }
        // cancelled before it began: nothing
        assert!(pictures(&files, PictureFormat::Png, &PictureOptions::default(), &AtomicBool::new(true), &|_, _, _| {}).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_animation_keeps_its_frames() {
        use image::codecs::gif::GifEncoder;
        let dir = folder("anim");
        let src = dir.join("spin.gif");
        {
            let mut enc = GifEncoder::new(std::fs::File::create(&src).unwrap());
            for i in 0..3u8 {
                let img = image::RgbaImage::from_pixel(16, 16, image::Rgba([i * 80, 0, 0, 255]));
                enc.encode_frame(image::Frame::from_parts(img, 0, 0, image::Delay::from_numer_denom_ms(100, 1))).unwrap();
            }
        }
        let out = picture(&src, PictureFormat::Webp, &PictureOptions::default()).unwrap();
        let decoded = crate::look::decode::decode_whole(&out, u32::MAX).unwrap();
        assert_eq!(decoded.frames.len(), 3);
        let first = picture(&src, PictureFormat::Webp, &PictureOptions { first_frame_only: true, ..Default::default() }).unwrap();
        assert_eq!(crate::look::decode::decode_whole(&first, u32::MAX).unwrap().frames.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
