use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::UNIX_EPOCH;

use mbp_core::{decode_audio_file, parse_chunk_manifest, waveform_peaks, CoreError};
use sha2::{Digest, Sha256};

use crate::library::SongEntry;

const PEAK_COUNT: usize = 1024;

/// How many waveforms stay decoded in memory.
const KEPT: usize = 32;

/// Where the waveform of a song comes from, and what tells one version of it from another: a
/// file written anew gets another key.
enum Source {
    Mix { path: PathBuf, key: String },
    Stems { chunks: PathBuf, key: String },
}

impl Source {
    fn key(&self) -> &str {
        match self {
            Source::Mix { key, .. } | Source::Stems { key, .. } => key,
        }
    }
}

/// What the waveform of `song` is taken from, in the order it is tried: the mix of the song,
/// named after it, then any other audio file beside it, then its stems.
fn sources(song: &SongEntry) -> Vec<Source> {
    let directory = song.directory();
    let mut mixes = ["ogg", "opus"]
        .map(|extension| directory.join(format!("{}.{extension}", song.slug)))
        .to_vec();
    let mut other_mixes = fs::read_dir(directory)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| is_mix(path))
        .collect::<Vec<_>>();
    other_mixes.sort();
    other_mixes.retain(|path| !mixes.contains(path));
    mixes.extend(other_mixes);
    let mut sources: Vec<Source> = mixes
        .into_iter()
        .filter(|path| path.is_file())
        .map(|path| Source::Mix {
            key: identity(&path),
            path,
        })
        .collect();
    // The manifest is written by a separation along with the stems, so a new one of them
    // has a new key.
    let manifest = song.chunks.join("chunks.json");
    if manifest.is_file() {
        sources.push(Source::Stems {
            key: identity(&manifest),
            chunks: song.chunks.clone(),
        });
    }
    sources
}

/// The path of a file with its size and the time it was last written.
fn identity(path: &Path) -> String {
    let stamp = fs::metadata(path).map_or_else(
        |_| "?".to_owned(),
        |meta| {
            let modified = meta
                .modified()
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map_or_else(|| "?".to_owned(), |since| since.as_nanos().to_string());
            format!("{}|{modified}", meta.len())
        },
    );
    format!("{}|{stamp}", path.display())
}

/// Decodes the waveform of `song` from the first of its sources that decodes, and comes back
/// with the key it is kept under.
pub fn load(song: &SongEntry, duration: f64, cancel: &AtomicBool) -> Option<(String, Vec<f32>)> {
    let sources = sources(song);
    for source in &sources {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let peaks = match source {
            Source::Mix { path, .. } => waveform_peaks(path, PEAK_COUNT).ok(),
            Source::Stems { chunks, .. } => from_stems(chunks, duration, cancel),
        };
        if let Some(peaks) = peaks {
            return Some((source.key().to_owned(), peaks));
        }
    }
    None
}

fn is_mix(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("ogg") || extension.eq_ignore_ascii_case("opus")
        })
}

fn from_stems(chunks: &Path, duration: f64, cancel: &AtomicBool) -> Option<Vec<f32>> {
    let manifest =
        parse_chunk_manifest(&fs::read_to_string(chunks.join("chunks.json")).ok()?).ok()?;
    let total_frames = (duration * 48_000.0).round() as usize;
    let chunk_frames = (manifest.chunk_seconds * 48_000.0).round() as usize;
    let mut peaks = vec![0.0_f32; PEAK_COUNT];
    let count = manifest.stems.iter().map(|(_, count)| *count).min()?;
    for index in 0..count {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        // A thread per stem at most, and half the cores at most: the audio, the deck and the
        // engine's own decoding of the next song go on meanwhile. Four stems on four threads
        // take a third of the time they take in turn.
        let stems = &manifest.stems;
        let ext = manifest.ext.as_str();
        let workers = thread::available_parallelism()
            .map_or(1, |cores| cores.get() / 2)
            .clamp(1, stems.len());
        let decoded: Vec<Vec<Result<Vec<f32>, CoreError>>> = thread::scope(|scope| {
            let decoders: Vec<_> = stems
                .chunks(workers)
                .map(|group| {
                    scope.spawn(move || {
                        group
                            .iter()
                            .map(|(stem, _)| decode_stem(chunks, stem, index, ext))
                            .collect()
                    })
                })
                .collect();
            decoders
                .into_iter()
                .map(|decoder| {
                    decoder
                        .join()
                        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
                })
                .collect()
        });
        let mut mix = mix_stems(
            decoded
                .into_iter()
                .flatten()
                .collect::<Result<Vec<_>, _>>()
                .ok()?,
        );
        mix.truncate(chunk_frames * 2);
        accumulate_peaks(
            &mut peaks,
            &mix,
            index as usize * chunk_frames,
            total_frames,
        );
    }
    let max_peak = peaks.iter().copied().fold(0.0001_f32, f32::max);
    for peak in &mut peaks {
        *peak = (*peak / max_peak).clamp(0.04, 1.0);
    }
    Some(peaks)
}

fn decode_stem(chunks: &Path, stem: &str, index: u32, ext: &str) -> Result<Vec<f32>, CoreError> {
    let path = chunks.join(stem).join(format!("{index:05}.{ext}"));
    decode_audio_file(&path).map(|audio| audio.stereo)
}

/// The stems of a chunk, summed in the order given whichever thread decoded each. A stem
/// shorter than the others ends them all, and a stem that is missing ends the waveform.
fn mix_stems(stems: impl IntoIterator<Item = Vec<f32>>) -> Vec<f32> {
    let mut mix = Vec::new();
    for stem in stems {
        if mix.is_empty() {
            mix = stem;
        } else {
            mix.truncate(mix.len().min(stem.len()));
            for (sample, other) in mix.iter_mut().zip(stem) {
                *sample += other;
            }
        }
    }
    mix
}

fn accumulate_peaks(peaks: &mut [f32], stereo: &[f32], start: usize, total: usize) {
    let count = peaks.len() as u64;
    for (i, samples) in stereo
        .chunks_exact(2)
        .take(total.saturating_sub(start))
        .enumerate()
    {
        let bin = (((start + i) as u64 * count) / total as u64) as usize;
        peaks[bin] = peaks[bin].max(samples[0].abs()).max(samples[1].abs());
    }
}

/// The waveforms decoded so far. Those of earlier runs of the app are in a folder of the
/// user's local data, a few KB each: decoding the stems of a song takes seconds, and the
/// seek bar of a song it has shown before should not wait for that again.
pub struct Store {
    folder: Option<PathBuf>,
    /// The least recently used first.
    decoded: VecDeque<(String, Arc<[f32]>)>,
}

impl Default for Store {
    fn default() -> Self {
        Self {
            folder: std::env::var_os("LOCALAPPDATA")
                .map(|dir| PathBuf::from(dir).join("MyBandPractice").join("waveforms")),
            decoded: VecDeque::new(),
        }
    }
}

impl Store {
    /// The waveform of `song` from this run or from an earlier one, or none. A file is read
    /// here and now: it is a few KB, and the waveform is wanted for the frame being built.
    pub fn get(&mut self, song: &SongEntry) -> Option<Arc<[f32]>> {
        for source in sources(song) {
            let key = source.key();
            if let Some(index) = self.decoded.iter().position(|(kept, _)| kept == key) {
                let (_, peaks) = self.decoded.remove(index)?;
                self.decoded.push_back((key.to_owned(), peaks.clone()));
                return Some(peaks);
            }
            if let Some(peaks) = self.folder.as_deref().and_then(|folder| read(folder, key)) {
                self.keep(key.to_owned(), peaks.clone());
                return Some(peaks);
            }
        }
        None
    }

    /// Whether `song` has a waveform already, so that none is decoded for it.
    pub fn is_known(&self, song: &SongEntry) -> bool {
        sources(song).iter().any(|source| {
            let key = source.key();
            self.decoded.iter().any(|(kept, _)| kept == key)
                || self
                    .folder
                    .as_deref()
                    .is_some_and(|folder| folder.join(file_name(key)).is_file())
        })
    }

    pub fn put(&mut self, key: String, peaks: Arc<[f32]>) {
        if let Some(folder) = &self.folder {
            write(folder, &key, &peaks);
        }
        self.keep(key, peaks);
    }

    fn keep(&mut self, key: String, peaks: Arc<[f32]>) {
        if let Some(index) = self.decoded.iter().position(|(kept, _)| *kept == key) {
            self.decoded.remove(index);
        }
        self.decoded.push_back((key, peaks));
        while self.decoded.len() > KEPT {
            self.decoded.pop_front();
        }
    }
}

/// The waveform files are the ones the Android client writes: `MBPW`, then the version, the
/// key, the count of bars and the bars, every number of four bytes, big-endian.
const MAGIC: [u8; 4] = *b"MBPW";
const VERSION: i32 = 1;
const EXTENSION: &str = "wave";

/// The name of the file of a waveform: a hash of its key, as a key has slashes and colons.
fn file_name(key: &str) -> String {
    let digest = Sha256::digest(key.as_bytes());
    let name: String = digest[..16]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("{name}.{EXTENSION}")
}

/// A file holds the key of its waveform around it, so that a clash of two hashed file names
/// cannot pass one song's waveform off as another's.
fn encode(key: &str, peaks: &[f32]) -> Vec<u8> {
    let key = key.as_bytes();
    let mut bytes = Vec::with_capacity(16 + key.len() + peaks.len() * 4);
    bytes.extend_from_slice(&MAGIC);
    bytes.extend_from_slice(&VERSION.to_be_bytes());
    bytes.extend_from_slice(&(key.len() as i32).to_be_bytes());
    bytes.extend_from_slice(key);
    bytes.extend_from_slice(&(peaks.len() as i32).to_be_bytes());
    for peak in peaks {
        bytes.extend_from_slice(&peak.to_be_bytes());
    }
    bytes
}

fn decode(key: &str, bytes: &[u8]) -> Option<Vec<f32>> {
    fn take<'a>(bytes: &mut &'a [u8], len: usize) -> Option<&'a [u8]> {
        let (head, tail) = bytes.split_at_checked(len)?;
        *bytes = tail;
        Some(head)
    }
    fn integer(bytes: &mut &[u8]) -> Option<usize> {
        usize::try_from(i32::from_be_bytes(take(bytes, 4)?.try_into().ok()?)).ok()
    }

    let mut bytes = bytes;
    if take(&mut bytes, 4)? != MAGIC || integer(&mut bytes)? != VERSION as usize {
        return None;
    }
    let length = integer(&mut bytes)?.min(4096);
    if take(&mut bytes, length)? != key.as_bytes() {
        return None;
    }
    let count = integer(&mut bytes)?.min(8192);
    if count == 0 {
        return None;
    }
    let mut peaks = Vec::with_capacity(count);
    for _ in 0..count {
        peaks.push(f32::from_be_bytes(take(&mut bytes, 4)?.try_into().ok()?));
    }
    Some(peaks)
}

fn read(folder: &Path, key: &str) -> Option<Arc<[f32]>> {
    let bytes = fs::read(folder.join(file_name(key))).ok()?;
    decode(key, &bytes).map(|peaks| peaks.into())
}

/// Written beside the others and renamed over, so that a file is either whole or not there.
fn write(folder: &Path, key: &str, peaks: &[f32]) {
    let name = file_name(key);
    let _ = fs::create_dir_all(folder);
    let temporary = folder.join(format!("{name}.{}.tmp", std::process::id()));
    if fs::write(&temporary, encode(key, peaks)).is_ok()
        && fs::rename(&temporary, folder.join(name)).is_err()
    {
        let _ = fs::remove_file(&temporary);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::SongEntry;

    /// `MBPW`, version 1, a key of one byte, three bars: 0.25, 0.5, 1.
    const VECTOR: [u8; 29] = [
        0x4d, 0x42, 0x50, 0x57, 0, 0, 0, 1, 0, 0, 0, 1, b'a', 0, 0, 0, 3, 0x3e, 0x80, 0, 0,
        0x3f, 0, 0, 0, 0x3f, 0x80, 0, 0,
    ];

    /// A song folder with the given files beside its lyrics. With `stems`, the chunks a
    /// separation leaves in `stems/chunks/`.
    fn a_song(root: &Path, slug: &str, files: &[&str], stems: bool) -> SongEntry {
        let directory = root.join(slug);
        fs::create_dir_all(&directory).unwrap();
        for file in files {
            fs::write(directory.join(file), "x").unwrap();
        }
        fs::write(directory.join("lyrics.md"), "").unwrap();
        let chunks = directory.join("stems").join("chunks");
        if stems {
            fs::create_dir_all(&chunks).unwrap();
            fs::write(chunks.join("chunks.json"), "{}").unwrap();
        }
        SongEntry::from_chunks(chunks)
    }

    fn store_in(folder: &Path) -> Store {
        Store {
            folder: Some(folder.to_owned()),
            decoded: VecDeque::new(),
        }
    }

    #[test]
    fn a_file_holds_its_key_and_its_bars_as_the_android_client_writes_them() {
        let bytes = encode("a", &[0.25, 0.5, 1.0]);
        assert_eq!(bytes, VECTOR);
        assert_eq!(decode("a", &bytes), Some(vec![0.25, 0.5, 1.0]));
        assert_eq!(file_name("a"), "ca978112ca1bbdcafac231b39a23dc4d.wave");

        // Another key, an older layout, a file cut short: none of them is a waveform.
        assert_eq!(decode("b", &bytes), None);
        assert_eq!(decode("a", &bytes[..19]), None);
        let mut other = bytes.clone();
        other[7] = 2;
        assert_eq!(decode("a", &other), None);
        assert_eq!(decode("a", &[0; 25]), None);
    }

    #[test]
    fn a_waveform_outlives_the_run() {
        let root = tempfile::tempdir().unwrap();
        let song = a_song(root.path(), "demo", &["demo.ogg"], false);
        let key = sources(&song)[0].key().to_owned();
        let folder = root.path().join("waveforms");
        store_in(&folder).put(key.clone(), vec![0.25, 0.5].into());

        // The next run: nothing in memory, the waveform in the file.
        let mut store = store_in(&folder);
        assert!(store.is_known(&song));
        assert_eq!(store.get(&song).as_deref(), Some([0.25, 0.5].as_slice()));
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1, "no temporary file is left");
        assert_eq!(store.get(&song).as_deref(), Some([0.25, 0.5].as_slice()));
    }

    #[test]
    fn a_waveform_of_another_version_of_the_song_is_not_its_own() {
        let root = tempfile::tempdir().unwrap();
        let song = a_song(root.path(), "demo", &["demo.ogg"], false);
        let key = sources(&song)[0].key().to_owned();
        let folder = root.path().join("waveforms");
        let mut store = store_in(&folder);
        store.put(key, vec![0.5].into());

        // The mix is decoded again: its size and its time are others, and so is its key.
        fs::write(root.path().join("demo/demo.ogg"), "xx").unwrap();
        assert!(!store.is_known(&song));
        assert_eq!(store.get(&song), None);
    }

    #[test]
    fn the_mix_of_the_song_is_tried_first_and_the_stems_last() {
        let root = tempfile::tempdir().unwrap();
        let song = a_song(
            root.path(),
            "demo",
            &["demo.opus", "demo.ogg", "zz.opus", "aa.ogg", "demo.mp3", "notes.txt"],
            true,
        );
        let paths: Vec<String> = sources(&song)
            .iter()
            .map(|source| match source {
                Source::Mix { path, .. } => path.file_name().unwrap().to_str().unwrap().into(),
                Source::Stems { .. } => "stems".into(),
            })
            .collect();
        assert_eq!(paths, ["demo.ogg", "demo.opus", "aa.ogg", "zz.opus", "stems"]);

        // Without a mix and without stems there is nothing to decode.
        let bare = a_song(root.path(), "bare", &["bare.mp3"], false);
        assert!(sources(&bare).is_empty());
        assert_eq!(load(&bare, 0.0, &AtomicBool::new(false)), None);
    }

    #[test]
    fn the_least_recently_used_waveform_is_the_one_forgotten() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("waveforms");
        let mut store = store_in(&folder);
        let mut keys: Vec<String> = Vec::new();
        for index in 0..=KEPT {
            let key = format!("k{index}");
            store.put(key.clone(), vec![index as f32].into());
            keys.push(key);
        }
        // The first one went when the one over the count came; it is read back from its file.
        assert!(!store.decoded.iter().any(|(kept, _)| kept == "k0"));
        assert!(store.decoded.iter().any(|(kept, _)| kept == "k1"));
        for (index, key) in keys.iter().enumerate() {
            assert_eq!(decode(key, &fs::read(folder.join(file_name(key))).unwrap()), Some(vec![index as f32]));
        }
    }

    #[test]
    fn stem_peaks_keep_chunk_offsets_and_ignore_final_padding() {
        let mut peaks = [0.0; 4];
        accumulate_peaks(&mut peaks, &[0.25, -0.1, 0.2, -0.5], 0, 5);
        accumulate_peaks(
            &mut peaks,
            &[0.0, -0.75, -0.1, 0.4, 0.9, 0.1, 2.0, 2.0],
            2,
            5,
        );
        assert_eq!(peaks, [0.5, 0.75, 0.4, 0.9]);
    }

    #[test]
    fn the_stems_of_a_chunk_are_summed_whatever_thread_decoded_them() {
        assert_eq!(mix_stems([vec![0.25, 0.5, 0.75], vec![0.5, -0.5]]), [0.75, 0.0]);
        assert_eq!(
            mix_stems([vec![], vec![0.25, 0.75], vec![0.25, 0.25], vec![0.5, 0.0]]),
            [1.0, 1.0]
        );
        assert_eq!(mix_stems(Vec::<Vec<f32>>::new()), Vec::<f32>::new());
    }
}
