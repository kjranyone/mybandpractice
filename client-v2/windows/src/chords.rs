use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use serde::Deserialize;

/// The bars on one row of the chart.
pub const CHORD_BARS: usize = 2;

/// How tall a row of the chart is drawn, in pixels.
pub const CHORD_ROW: f32 = 78.0;

/// How long a chart that was scrolled by hand stays where it was scrolled to before it
/// follows the playhead again.
const FOLLOW_HOLD: Duration = Duration::from_millis(3500);

#[derive(Deserialize)]
pub struct ChordChart {
    pub key: Option<String>,
    pub bpm: Option<f64>,
    pub time_signature: Option<String>,
    #[serde(default)]
    pub bars: Vec<Bar>,
    #[serde(default)]
    chords: Vec<Chord>,
}

#[derive(Deserialize)]
pub struct Bar {
    pub bar_number: Option<usize>,
    pub start: f64,
    pub end: f64,
    #[serde(default)]
    pub chords: Vec<Chord>,
}

#[derive(Clone, Deserialize)]
pub struct Chord {
    pub chord: String,
    pub start: f64,
    pub end: f64,
}

impl ChordChart {
    pub fn load(directory: &Path) -> Option<Self> {
        let data = fs::read(directory.join("chords.json")).ok()?;
        Self::parse(&data)
    }

    fn parse(data: &[u8]) -> Option<Self> {
        let mut chart: Self = serde_json::from_slice(data).ok()?;
        chart
            .bars
            .retain(|bar| bar.start >= 0.0 && bar.end > bar.start);
        chart.bars.sort_by(|a, b| a.start.total_cmp(&b.start));
        for bar in &mut chart.bars {
            bar.chords.retain(Chord::valid);
        }
        if chart.bars.is_empty() {
            chart.chords.retain(Chord::valid);
            chart.chords.sort_by(|a, b| a.start.total_cmp(&b.start));
            let last_end = chart
                .chords
                .iter()
                .map(|chord| chord.end)
                .reduce(f64::max)?;
            let bpm = chart
                .bpm
                .filter(|bpm| (20.0..=400.0).contains(bpm))
                .unwrap_or(120.0);
            let bar_length = 240.0 / bpm;
            for index in 0..((last_end / bar_length).ceil() as usize).min(10_000) {
                let start = index as f64 * bar_length;
                let end = (start + bar_length).min(last_end);
                let first = chart
                    .chords
                    .iter()
                    .position(|chord| chord.end > start)
                    .unwrap_or(chart.chords.len());
                let chords = chart.chords[first..]
                    .iter()
                    .take_while(|chord| chord.start < end)
                    .filter(|chord| chord.end > start)
                    .map(|chord| Chord {
                        start: chord.start.max(start),
                        end: chord.end.min(end),
                        chord: chord.chord.clone(),
                    })
                    .collect();
                chart.bars.push(Bar {
                    bar_number: Some(index + 1),
                    start,
                    end,
                    chords,
                });
            }
        }
        (!chart.bars.is_empty()).then_some(chart)
    }

    /// The rows of the chart, [CHORD_BARS] bars on each.
    pub fn rows(&self) -> usize {
        self.bars.len().div_ceil(CHORD_BARS)
    }

    /// The row of the bar that is being played at `position`.
    pub fn row_at(&self, position: f64) -> Option<usize> {
        self.bars
            .iter()
            .position(|bar| position >= bar.start && position < bar.end)
            .map(|bar| bar / CHORD_BARS)
    }
}

/// Keeps the row of the bar being played first in the chart, without pulling the chart away
/// from the hand that scrolled it elsewhere to read.
#[derive(Default)]
pub struct ChordFollow {
    row: Option<usize>,
    /// The row this follow asked to see first last.
    requested: Option<usize>,
    /// Where the chart was scrolled at the last look: its scroll offset, 0 at its top and
    /// negative as far as it is scrolled down.
    offset: Option<f32>,
    /// When the chart was last scrolled by hand.
    touched: Option<Instant>,
}

impl ChordFollow {
    /// Looks at the playhead and at where the chart is scrolled to, and comes back with the
    /// row to scroll to the top of the chart, if any: the one the playhead just reached,
    /// unless the chart was scrolled by hand since `FOLLOW_HOLD`. `top_of` says where the
    /// chart is scrolled to when a row is its first.
    pub fn row_to_front(
        &mut self,
        chart: &ChordChart,
        position: f64,
        offset: f32,
        top_of: impl Fn(usize) -> f32,
        now: Instant,
    ) -> Option<usize> {
        // The chart moved since the last look, and not to where this follow put a row: a
        // hand scrolled it.
        let moved = self.offset.is_some_and(|seen| seen != offset);
        let own = self.requested.is_some_and(|row| top_of(row) == offset);
        if moved && !own {
            self.touched = Some(now);
        }
        self.offset = Some(offset);
        let row = chart.row_at(position);
        if row == self.row {
            return None;
        }
        self.row = row;
        if self
            .touched
            .is_some_and(|touched| now.duration_since(touched) < FOLLOW_HOLD)
        {
            return None;
        }
        self.requested = row;
        row
    }
}

impl Chord {
    fn valid(&self) -> bool {
        !self.chord.trim().is_empty() && self.start >= 0.0 && self.end > self.start
    }
}

pub fn transpose(symbol: &str, semitones: i32) -> String {
    const NOTES: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    fn transpose_root(part: &str, semitones: i32) -> String {
        let mut characters = part.char_indices();
        let Some((_, root)) = characters.next() else {
            return String::new();
        };
        let note = match root {
            'C' => 0,
            'D' => 2,
            'E' => 4,
            'F' => 5,
            'G' => 7,
            'A' => 9,
            'B' => 11,
            _ => return part.to_owned(),
        };
        let (accidental, prefix) = match characters.next() {
            Some((index, modifier @ ('#' | '♯'))) => (1, index + modifier.len_utf8()),
            Some((index, modifier @ ('b' | '♭'))) => (-1, index + modifier.len_utf8()),
            _ => (0, root.len_utf8()),
        };
        format!(
            "{}{}",
            NOTES[(note + accidental + semitones).rem_euclid(12) as usize],
            &part[prefix..]
        )
    }

    if semitones == 0 {
        symbol.to_owned()
    } else {
        symbol
            .split('/')
            .map(|part| transpose_root(part, semitones))
            .collect::<Vec<_>>()
            .join("/")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_explicit_bars_and_supports_legacy_timed_chords() {
        let explicit = ChordChart::parse(br#"{"key":"F#","bpm":150,"bars":[{"bar_number":3,"start":2.0,"end":4.0,"chords":[{"chord":"D#m","start":2.0,"end":4.0}]}]}"#).unwrap();
        assert_eq!(explicit.bars[0].bar_number, Some(3));
        let legacy =
            ChordChart::parse(br#"{"bpm":120,"chords":[{"chord":"Am","start":1.0,"end":3.0}]}"#)
                .unwrap();
        assert_eq!(legacy.bars[0].chords[0].end, 2.0);
        assert_eq!(legacy.bars[1].chords[0].start, 2.0);
        assert_eq!(transpose("Bbmaj7/F", 2), "Cmaj7/G");
        assert_eq!(transpose("N.C.", -2), "N.C.");
    }

    /// A chart of `bars` bars of two seconds, as a song at 120 BPM in 4/4 has.
    fn chart(bars: usize) -> ChordChart {
        ChordChart::parse(
            format!(r#"{{"bpm":120,"chords":[{{"chord":"Am","start":0.0,"end":{}}}]}}"#, bars * 2)
                .as_bytes(),
        )
        .unwrap()
    }

    /// Where the chart is scrolled to when `row` is its first.
    fn top_of(row: usize) -> f32 {
        -CHORD_ROW * row as f32
    }

    #[test]
    fn the_chart_follows_the_playhead_row_by_row() {
        let chart = chart(6);
        assert_eq!(
            (chart.rows(), chart.row_at(0.5), chart.row_at(4.5)),
            (3, Some(0), Some(1))
        );
        let mut follow = ChordFollow::default();
        let now = Instant::now();
        assert_eq!(follow.row_to_front(&chart, 0.5, 0.0, top_of, now), Some(0));
        // The same row: nothing moves.
        assert_eq!(follow.row_to_front(&chart, 2.5, 0.0, top_of, now), None);
        assert_eq!(follow.row_to_front(&chart, 4.5, 0.0, top_of, now), Some(1));
        // The chart showing up where the follow put the row is not a hand's scroll: the next
        // row is followed too.
        assert_eq!(follow.row_to_front(&chart, 4.6, top_of(1), top_of, now), None);
        assert_eq!(follow.row_to_front(&chart, 8.5, top_of(1), top_of, now), Some(2));
    }

    #[test]
    fn a_playhead_that_jumped_on_before_the_chart_moved_is_followed() {
        let chart = chart(8);
        let mut follow = ChordFollow::default();
        let now = Instant::now();
        assert_eq!(follow.row_to_front(&chart, 4.5, 0.0, top_of, now), Some(1));
        // The chart has only just shown the row that was asked for, and the playhead is two
        // rows on from there: the next row is followed too.
        assert_eq!(follow.row_to_front(&chart, 8.5, top_of(1), top_of, now), Some(2));
    }

    #[test]
    fn a_hand_scroll_right_after_a_move_of_the_follow_is_seen() {
        let chart = chart(12);
        let mut follow = ChordFollow::default();
        let now = Instant::now();
        assert_eq!(follow.row_to_front(&chart, 4.5, 0.0, top_of, now), Some(1));
        // Before the follow looked again, a hand scrolled on from where it had put the row.
        assert_eq!(follow.row_to_front(&chart, 8.5, -300.0, top_of, now), None);
        assert_eq!(follow.row_to_front(&chart, 12.5, -300.0, top_of, now), None);
        assert_eq!(follow.row_to_front(&chart, 16.5, -300.0, top_of, now), None);
        // The hold is over: the next row the playhead reaches is followed again.
        assert_eq!(
            follow.row_to_front(&chart, 22.5, -300.0, top_of, now + Duration::from_secs(4)),
            Some(5)
        );
    }

    #[test]
    fn a_chart_scrolled_by_hand_is_left_where_it_is_for_a_while() {
        let chart = chart(8);
        let mut follow = ChordFollow::default();
        let now = Instant::now();
        assert_eq!(follow.row_to_front(&chart, 0.5, 0.0, top_of, now), Some(0));
        assert_eq!(follow.row_to_front(&chart, 0.6, 0.0, top_of, now), None);
        // A hand scrolls the chart three rows down and reads there while the song goes on.
        assert_eq!(follow.row_to_front(&chart, 1.0, top_of(3), top_of, now), None);
        assert_eq!(follow.row_to_front(&chart, 4.5, top_of(3), top_of, now), None);
        assert_eq!(
            follow.row_to_front(&chart, 8.5, top_of(3), top_of, now + Duration::from_secs(2)),
            None
        );
        // The hold is over: the next row the playhead reaches is followed again.
        assert_eq!(
            follow.row_to_front(&chart, 12.5, top_of(3), top_of, now + Duration::from_secs(4)),
            Some(3)
        );
    }

    #[test]
    fn a_playhead_outside_the_chart_leaves_the_chart_alone() {
        let chart = chart(2);
        let mut follow = ChordFollow::default();
        let now = Instant::now();
        assert_eq!(follow.row_to_front(&chart, 9.0, 0.0, top_of, now), None);
        assert_eq!(follow.row_to_front(&chart, 0.5, 0.0, top_of, now), Some(0));
    }
}