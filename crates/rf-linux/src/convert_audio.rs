//! The converter's audio work on Linux: an audio file is decoded by `rf_convert::audio` (symphonia, and filmcraft's Opus decoder)
//! and written as WAV, FLAC or MP3 (rf-convert's own MP3 encoder), all pure Rust. The result is a new file next to the original;
//! it is made as the audio goes through, so a cancel removes the half-written file and nothing else.
//!
//! Ported from upstream rustyfiles' Windows layer (`rf_win::convert_audio`), which writes MP3 and AAC through Windows' encoders.
//! Linux has no AAC encoder to count on, so AAC (M4A) is not a target here ([`TARGETS`]).
//!
//! This runs in a helper process (`rf_app::convert_audio`): the decoders are third party code and the released build aborts on a
//! panic.

use std::io::BufWriter;
use std::path::{Path, PathBuf};

use anyhow::Context;
use rf_convert::audio::{AudioFormat, AudioOptions, AudioReader, FlacSink, Mp3Sink, PcmSink, WavSink, create_new_in, mp3_rate, output_bits, plain_output, transcode};

/// The audio formats written on Linux, in the order the interface shows them.
pub const TARGETS: [AudioFormat; 3] = [AudioFormat::Mp3, AudioFormat::Flac, AudioFormat::Wav];

/// The targets to offer for a selection with these extensions (lower case, no dot): `rf_convert::audio_targets` without the ones
/// this system does not write.
pub fn targets<'a>(exts: impl IntoIterator<Item = &'a str>) -> Vec<AudioFormat> {
    rf_convert::audio_targets(exts).into_iter().filter(|f| TARGETS.contains(f)).collect()
}

/// Converts `source` to `format` next to it. `on_dest` is told the new file's name as soon as it exists (a caller that has to kill
/// the process removes it). `progress(0..=1)`; `cancel()` is asked between blocks. Gives the new file, or `None` when it was
/// cancelled (nothing is left). A file that fails is removed too: no half-written file stays.
pub fn convert_file(
    source: &Path,
    format: AudioFormat,
    options: &AudioOptions,
    on_dest: &dyn Fn(&Path),
    progress: &mut dyn FnMut(f32),
    cancel: &dyn Fn() -> bool,
) -> anyhow::Result<Option<PathBuf>> {
    anyhow::ensure!(TARGETS.contains(&format), "{} files are not written on this system", format.label());
    let reader = AudioReader::open(source)?;
    let (src_rate, src_ch, src_bits) = (reader.sample_rate, reader.channels, reader.bits_per_sample);
    let dir = source.parent().with_context(|| format!("{} has no folder", source.display()))?;
    let (rate, channels) = match format {
        // (MPEG-1 Layer III: 32, 44.1 or 48 kHz, mono or stereo; a surround mix is brought down to two)
        AudioFormat::Mp3 => (mp3_rate(src_rate, options.sample_rate), options.channels.unwrap_or(src_ch).clamp(1, 2)),
        _ => plain_output(src_rate, src_ch, format, options),
    };
    let (file, dest) = create_new_in(dir, &rf_convert::target_name(source, format.ext()))?;
    on_dest(&dest);
    let made = (|| -> anyhow::Result<bool> {
        let w = BufWriter::new(file);
        let sink: Box<dyn PcmSink> = match format {
            AudioFormat::Wav => Box::new(WavSink::new(w, rate, channels, output_bits(options, src_bits))?),
            AudioFormat::Flac => Box::new(FlacSink::new(w, rate, channels, output_bits(options, src_bits))?),
            _ => Box::new(Mp3Sink::new(w, rate, channels, options.bitrate_kbps)?),
        };
        transcode(reader, rate, channels, sink, progress, cancel)
    })();
    match made {
        Ok(true) => {
            if options.keep_tags {
                // (a source with odd tags is still converted: the sound is what was asked for)
                if let Err(e) = rf_convert::audio::copy_tags(source, &dest, format) {
                    log::warn!("convert audio: {}: {e:#}", source.display());
                }
            }
            Ok(Some(dest))
        }
        Ok(false) => {
            let _ = std::fs::remove_file(&dest);
            Ok(None)
        }
        Err(e) => {
            let _ = std::fs::remove_file(&dest);
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aac_is_not_offered_here() {
        assert_eq!(targets(["wav"]), [AudioFormat::Mp3, AudioFormat::Flac]);
        assert_eq!(targets(["mp3", "ogg"]), TARGETS);
        assert!(targets(["png"]).is_empty());
    }

    #[test]
    fn mp3_flac_and_wav_are_written_and_a_cancel_leaves_nothing() {
        let dir = std::env::temp_dir().join(format!("rf-linux-convert-audio-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // a 96 kHz 24-bit file: MP3 brings it to 48 kHz, FLAC and WAV keep it
        let wav = dir.join("tone.wav");
        let mut s = WavSink::new(std::fs::File::create(&wav).unwrap(), 96_000, 2, 24).unwrap();
        let tone: Vec<f32> = (0..96_000)
            .flat_map(|i| {
                let x = (2.0 * std::f32::consts::PI * 440.0 * i as f32 / 96_000.0).sin() * 0.4;
                [x, x]
            })
            .collect();
        s.write(&tone).unwrap();
        Box::new(s).finish().unwrap();
        for (format, rate) in [(AudioFormat::Mp3, 48_000), (AudioFormat::Flac, 96_000), (AudioFormat::Wav, 96_000)] {
            let mut last = 0.0;
            let named = std::cell::RefCell::new(None);
            let made = convert_file(&wav, format, &AudioOptions::default(), &|p| *named.borrow_mut() = Some(p.to_path_buf()), &mut |p| last = p, &|| false)
                .unwrap_or_else(|e| panic!("{}: {e:#}", format.label()))
                .unwrap();
            assert_eq!(last, 1.0);
            assert_eq!(named.borrow().as_deref(), Some(made.as_path()));
            assert_eq!(made.extension().unwrap(), format.ext(), "{}", made.display());
            let r = AudioReader::open(&made).unwrap_or_else(|e| panic!("{}: {e:#}", made.display()));
            assert_eq!((r.sample_rate, r.channels), (rate, 2), "{}", format.label());
        }
        assert!(dir.join("tone (2).wav").exists(), "the original is never replaced");
        // a cancel leaves nothing
        let before = std::fs::read_dir(&dir).unwrap().count();
        assert_eq!(convert_file(&wav, AudioFormat::Flac, &AudioOptions::default(), &|_| {}, &mut |_| {}, &|| true).unwrap(), None);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), before);
        // AAC is refused, and no file is made for it
        assert!(convert_file(&wav, AudioFormat::M4a, &AudioOptions::default(), &|_| {}, &mut |_| {}, &|| false).is_err());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), before);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
