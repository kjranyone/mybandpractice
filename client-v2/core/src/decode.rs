//! Decode one Ogg Opus chunk to interleaved stereo f32.
//!
//! Pre-skip and the final granule come from the OpusHead / Ogg pages
//! (RFC 7845). Non-last chunks are then trimmed to the nominal length by
//! the song loader, same as the Web Audio engine.

use std::fs::File;
use std::path::Path;

use ogg::reading::PacketReader;
use rusty_opus::OpusDecoder;

use crate::CoreError;

/// Samples in the longest frame Opus has, 120 ms: a packet never decodes to more.
const MAX_PACKET_FRAMES: usize = 5760;

pub struct DecodedAudio {
    pub sample_rate: u32,
    pub channels_in: u16,
    /// Interleaved stereo, after pre-skip and end-granule trim.
    pub stereo: Vec<f32>,
}

impl DecodedAudio {
    pub fn frames(&self) -> usize {
        self.stereo.len() / 2
    }
}

/// An Ogg Opus file read up to its packets. They stay compressed: whole, the mix of a
/// song is a few MB here where its samples would be a hundred.
struct OggOpus {
    channels: u16,
    pre_skip: u16,
    /// The granule of the last page that has one, pre-skip included: the number of samples
    /// the file says it holds.
    promised: Option<u64>,
    packets: Vec<Vec<u8>>,
}

fn read_opus(path: &Path) -> Result<OggOpus, CoreError> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ext != "opus" && ext != "ogg" {
        return Err(CoreError::Message(format!(
            "{}: v2 prototype decodes opus chunks only",
            path.display()
        )));
    }
    let file =
        File::open(path).map_err(|e| CoreError::Message(format!("{}: {e}", path.display())))?;
    let mut reader = PacketReader::new(file);
    let mut head: Option<(u16, u16)> = None;
    let mut packets: Vec<Vec<u8>> = Vec::new();
    let mut last_granule: Option<u64> = None;

    loop {
        let packet = match reader.read_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => break,
            Err(err) => {
                let msg = err.to_string();
                if packets.is_empty() && head.is_none() {
                    return Err(CoreError::Message(format!("ogg {}: {msg}", path.display())));
                }
                break;
            }
        };
        if head.is_none() {
            head = Some(
                parse_opus_head(&packet.data)
                    .map_err(|e| CoreError::Message(format!("{}: {e}", path.display())))?,
            );
            continue;
        }
        if packet.data.starts_with(b"OpusTags") {
            continue;
        }
        // A page granule of -1 is "unknown" and shows up as u64::MAX.
        if packet.absgp_page() != u64::MAX {
            last_granule = Some(packet.absgp_page());
        }
        packets.push(packet.data);
    }

    let (channels, pre_skip) =
        head.ok_or_else(|| CoreError::Message(format!("no OpusHead in {}", path.display())))?;
    if channels == 0 || channels > 2 {
        return Err(CoreError::Message(format!(
            "{}: {channels} channels, prototype supports 1 or 2",
            path.display()
        )));
    }
    Ok(OggOpus {
        channels,
        pre_skip,
        promised: last_granule,
        packets,
    })
}

fn new_decoder(channels: usize, path: &Path) -> Result<OpusDecoder, CoreError> {
    OpusDecoder::new(48_000, channels)
        .map_err(|err| CoreError::Message(format!("opus decoder {}: {err}", path.display())))
}

pub fn decode_audio_file(path: &Path) -> Result<DecodedAudio, CoreError> {
    let ogg = read_opus(path)?;
    let channels = usize::from(ogg.channels);
    let mut decoder = new_decoder(channels, path)?;
    let mut frame = vec![0.0f32; MAX_PACKET_FRAMES * channels];
    // The last page's granule position says how many samples the trims below leave. Reserving
    // them keeps the buffer from growing by doubles to a third more than its length, which a
    // cached chunk would keep for as long as it is held.
    let expected = ogg
        .promised
        .map_or(0, |granule| granule.saturating_sub(u64::from(ogg.pre_skip)))
        .min(ogg.packets.len() as u64 * MAX_PACKET_FRAMES as u64);
    let mut decoded: Vec<f32> = Vec::with_capacity(expected as usize * channels);
    for packet in &ogg.packets {
        let n = decoder
            .decode(packet, MAX_PACKET_FRAMES, &mut frame)
            .map_err(|err| CoreError::Message(format!("opus {}: {err}", path.display())))?;
        let samples = n * channels;
        if samples > frame.len() {
            return Err(CoreError::Message(format!(
                "opus {} returned {n} samples into a {} buffer",
                path.display(),
                frame.len()
            )));
        }
        decoded.extend_from_slice(&frame[..samples]);
    }

    let skip = usize::from(ogg.pre_skip) * channels;
    if decoded.len() < skip {
        return Err(CoreError::Message(format!(
            "{} shorter than its pre-skip",
            path.display()
        )));
    }
    decoded.drain(..skip);
    if let Some(granule) = ogg.promised {
        let keep_frames = granule.saturating_sub(u64::from(ogg.pre_skip)) as usize;
        let keep = keep_frames * channels;
        if keep < decoded.len() {
            decoded.truncate(keep);
        }
    }
    decoded.shrink_to_fit();

    let frames = decoded.len() / channels;
    let mut stereo = Vec::with_capacity(frames * 2);
    if channels == 1 {
        for s in decoded {
            stereo.push(s);
            stereo.push(s);
        }
    } else {
        stereo = decoded;
    }
    if stereo.is_empty() {
        return Err(CoreError::Message(format!(
            "empty decode {}",
            path.display()
        )));
    }
    Ok(DecodedAudio {
        sample_rate: 48_000,
        channels_in: ogg.channels,
        stereo,
    })
}

/// Peak envelope of a main mix, normalized as `clamp(p / peak, 0.04, 1)`.
///
/// The mix is decoded a packet at a time and folded into the bars as it comes: whole, the
/// samples of a song are a hundred MB or more, for a few KB of bars. The bars are laid out
/// over the length the last page promises, which is the length the file has unless it was
/// cut short. Then they are laid out over what the packets add up to, which takes a
/// second pass.
pub fn waveform_peaks(path: &Path, bars: usize) -> Result<Vec<f32>, CoreError> {
    let ogg = read_opus(path)?;
    let bars = bars.clamp(1, 8_192);
    let promised = ogg
        .promised
        .map(|granule| granule.saturating_sub(u64::from(ogg.pre_skip)));
    // With no page saying how long the song is, the first pass only counts the frames.
    let (frames, mut peaks) = fold_peaks(
        &ogg,
        promised.map_or(1, |_| bars),
        promised.unwrap_or(u64::MAX),
        path,
    )?;
    if frames == 0 {
        return Err(CoreError::Message(format!(
            "empty decode {}",
            path.display()
        )));
    }
    // Cut short, or with no page saying how long it is: the bars go over what there is.
    if promised != Some(frames) {
        peaks = fold_peaks(&ogg, bars, frames, path)?.1;
    }
    let peak = peaks.iter().copied().fold(0.0001f32, f32::max);
    for sample in &mut peaks {
        *sample = (*sample / peak).clamp(0.04, 1.0);
    }
    Ok(peaks)
}

/// Decodes the packets and keeps the loudest sample of each of `bars` equal stretches of
/// the first `limit` frames after the pre-skip, the way the bars of a waveform are laid
/// over a song. A remainder that does not fill a whole stretch is left out. Comes back
/// with how many frames there are up to that limit.
fn fold_peaks(
    ogg: &OggOpus,
    bars: usize,
    limit: u64,
    path: &Path,
) -> Result<(u64, Vec<f32>), CoreError> {
    let channels = usize::from(ogg.channels);
    let block = (limit / bars as u64).max(1);
    let covered = block * bars as u64;
    let mut peaks = vec![0.0f32; bars];
    let mut decoder = new_decoder(channels, path)?;
    let mut frame = vec![0.0f32; MAX_PACKET_FRAMES * channels];
    let mut skip = usize::from(ogg.pre_skip);
    let mut decoded = 0usize;
    let mut count = 0u64;
    'packets: for packet in &ogg.packets {
        if count == limit {
            break 'packets;
        }
        let n = decoder
            .decode(packet, MAX_PACKET_FRAMES, &mut frame)
            .map_err(|err| CoreError::Message(format!("opus {}: {err}", path.display())))?;
        let samples = n * channels;
        if samples > frame.len() {
            return Err(CoreError::Message(format!(
                "opus {} returned {n} samples into a {} buffer",
                path.display(),
                frame.len()
            )));
        }
        let mut at = 0;
        if skip > 0 {
            at = skip.min(n);
            skip -= at;
        }
        decoded += n;
        for f in at..n {
            if count == limit {
                break 'packets;
            }
            if count < covered {
                let base = f * channels;
                let v = frame[base].abs();
                let v = if channels == 1 {
                    v
                } else {
                    v.max(frame[base + 1].abs())
                };
                let peak = &mut peaks[(count / block) as usize];
                if v > *peak {
                    *peak = v;
                }
            }
            count += 1;
        }
    }
    if decoded < usize::from(ogg.pre_skip) {
        return Err(CoreError::Message(format!(
            "{} shorter than its pre-skip",
            path.display()
        )));
    }
    Ok((count, peaks))
}

fn parse_opus_head(data: &[u8]) -> Result<(u16, u16), String> {
    if data.len() < 19 || &data[..8] != b"OpusHead" {
        return Err("first packet is not OpusHead".into());
    }
    if data[8] != 1 {
        return Err(format!("unsupported OpusHead version {}", data[8]));
    }
    let channels = data[9] as u16;
    let pre_skip = u16::from_le_bytes([data[10], data[11]]);
    Ok((channels, pre_skip))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ogg::writing::{PacketWriteEndInfo, PacketWriter};
    use rusty_opus::{Application, OpusEncoder};
    use std::path::PathBuf;

    const RATE: usize = 48_000;
    /// The length of the packets the tests write: 20 ms.
    const PACKET: usize = 960;
    const SERIAL: u32 = 0x4d42_5056;

    /// An Ogg Opus file of a tone whose loudness changes from packet to packet, in the
    /// temporary folder. Its last page promises `extra` samples more than there are; with
    /// `extra` None no page says how long the file is.
    fn write_opus(
        name: &str,
        channels: usize,
        packets: usize,
        pre_skip: u16,
        extra: Option<u64>,
    ) -> PathBuf {
        let path = std::env::temp_dir().join(format!("mbp-opus-{name}-{}.opus", std::process::id()));
        let mut encoder = OpusEncoder::new(RATE as i32, channels, Application::Audio).unwrap();
        encoder.bitrate_bps = 48_000;

        let mut head = Vec::new();
        head.extend_from_slice(b"OpusHead");
        head.push(1);
        head.push(channels as u8);
        head.extend_from_slice(&pre_skip.to_le_bytes());
        head.extend_from_slice(&(RATE as u32).to_le_bytes());
        head.extend_from_slice(&0i16.to_le_bytes());
        head.push(0);
        let mut tags = Vec::new();
        tags.extend_from_slice(b"OpusTags");
        tags.extend_from_slice(&0u32.to_le_bytes());
        tags.extend_from_slice(&0u32.to_le_bytes());

        let mut writer = PacketWriter::new(Vec::new());
        writer
            .write_packet(head.into_boxed_slice(), SERIAL, PacketWriteEndInfo::EndPage, 0)
            .unwrap();
        writer
            .write_packet(tags.into_boxed_slice(), SERIAL, PacketWriteEndInfo::EndPage, 0)
            .unwrap();
        let mut out = vec![0u8; 4000];
        // Every page says how many samples came out of the decoder so far, the pre-skip
        // ones included.
        let mut granule = 0u64;
        for i in 0..packets {
            let loudness = 0.05 + 0.45 * ((i * 7) % 13) as f64 / 12.0;
            let mut input = Vec::with_capacity(PACKET * channels);
            for f in 0..PACKET {
                let phase = std::f64::consts::TAU * 440.0 * (i * PACKET + f) as f64 / RATE as f64;
                for c in 0..channels {
                    input.push((loudness * (phase + c as f64).sin()) as f32);
                }
            }
            let n = encoder.encode(&input, PACKET, &mut out).expect("encode");
            granule += PACKET as u64;
            let last = i + 1 == packets;
            let (end, absgp) = match (last, extra) {
                (true, Some(extra)) => (PacketWriteEndInfo::EndStream, granule + extra),
                (true, None) => (PacketWriteEndInfo::EndStream, u64::MAX),
                (false, None) => (PacketWriteEndInfo::EndPage, u64::MAX),
                (false, Some(_)) => (PacketWriteEndInfo::EndPage, granule),
            };
            writer
                .write_packet(out[..n].to_vec().into_boxed_slice(), SERIAL, end, absgp)
                .unwrap();
        }
        std::fs::write(&path, writer.into_inner()).unwrap();
        path
    }

    /// The bars taken from the whole decoded mix, as `waveform_peaks` did before it
    /// decoded a packet at a time.
    fn whole_file_peaks(path: &Path, bars: usize) -> Vec<f32> {
        let decoded = decode_audio_file(path).unwrap();
        let frames = decoded.frames().max(1);
        let bars = bars.clamp(1, 8_192);
        let mut peaks = vec![0.0f32; bars];
        let block = (frames / bars).max(1);
        for (i, peak) in peaks.iter_mut().enumerate() {
            let start = i * block;
            if start >= frames {
                break;
            }
            let end = (start + block).min(frames);
            let mut max = 0.0f32;
            for frame in start..end {
                let base = frame * 2;
                let v = decoded.stereo[base]
                    .abs()
                    .max(decoded.stereo[base + 1].abs());
                if v > max {
                    max = v;
                }
            }
            *peak = max;
        }
        let peak = peaks.iter().copied().fold(0.0001f32, f32::max);
        for sample in &mut peaks {
            *sample = (*sample / peak).clamp(0.04, 1.0);
        }
        peaks
    }

    fn assert_same_bars(path: &Path, bars: impl IntoIterator<Item = usize>) {
        for bars in bars {
            let streamed = waveform_peaks(path, bars).unwrap();
            assert_eq!(streamed.len(), bars.clamp(1, 8_192));
            let whole = whole_file_peaks(path, bars);
            let differing = streamed.iter().zip(&whole).filter(|(a, b)| a != b).count();
            assert_eq!(streamed, whole, "{bars} bars, {differing} of which differ");
        }
    }

    #[test]
    fn streamed_peaks_are_the_peaks_of_the_whole_mix() {
        for (name, channels) in [("stereo", 2), ("mono", 1)] {
            let path = write_opus(name, channels, 200, 312, Some(0));
            assert_same_bars(&path, [140, 1024, 8192, 100_000]);
            // The bars are scaled to the loudest one, with a floor under the quiet ones, so
            // raw peaks would not pass as the same.
            let fine = waveform_peaks(&path, 8192).unwrap();
            assert_eq!(fine.iter().copied().fold(0.0f32, f32::max), 1.0);
            assert!(fine.iter().any(|p| *p < 0.2));
            std::fs::remove_file(&path).unwrap();
        }
    }

    #[test]
    fn a_mix_cut_short_gets_its_bars_over_what_it_has() {
        // The last page promises 30,000 frames more than the packets hold.
        let path = write_opus("cut", 2, 120, 312, Some(30_000));
        assert_same_bars(&path, [64, 1024]);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn a_mix_of_unknown_length_gets_its_bars_over_what_it_has() {
        let path = write_opus("unweighed", 2, 120, 312, None);
        assert_same_bars(&path, [64, 1024]);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn fewer_frames_than_bars_leaves_the_other_bars_empty() {
        let path = write_opus("short", 2, 3, 0, Some(0));
        assert_same_bars(&path, [8192]);
        let peaks = waveform_peaks(&path, 8192).unwrap();
        assert!(peaks[2880..].iter().all(|p| *p == 0.04));
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn a_mix_without_audio_is_an_error() {
        let path = write_opus("empty", 2, 0, 0, Some(0));
        let err = match waveform_peaks(&path, 64) {
            Err(CoreError::Message(msg)) => msg,
            other => panic!("expected an error, got {:?}", other.map(|p| p.len())),
        };
        assert!(err.starts_with("empty decode "), "{err}");
        std::fs::remove_file(&path).unwrap();
    }
}