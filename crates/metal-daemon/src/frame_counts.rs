use std::collections::VecDeque;
use std::fmt;
use std::ops::AddAssign;

/// What happened to the video frames of a clip or recording.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FrameCounts {
    /// Frames given to FFmpeg, repeats included.
    pub written: u64,
    /// Captured frames that FFmpeg never got, because it was too slow to take them.
    pub dropped: u64,
    /// Frames given to FFmpeg a second time, to make up for dropped ones.
    pub repeated: u64,
}

impl AddAssign for FrameCounts {
    fn add_assign(&mut self, other: Self) {
        self.written += other.written;
        self.dropped += other.dropped;
        self.repeated += other.repeated;
    }
}

/// Part of the log's format, which benchmarks read.
impl fmt::Display for FrameCounts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { written, dropped, repeated } = self;
        write!(f, "{written} written, {dropped} dropped, {repeated} repeated")
    }
}

/// Counts frames as they are given to FFmpeg. Captured frames are numbered from 0 and a repeat has
/// the number of its original, so a gap in the numbers is a drop.
#[derive(Debug, Default)]
pub struct FrameTally {
    /// Frames given to FFmpeg so far.
    written: u64,
    /// Number of the next frame if nothing is dropped or repeated.
    next: u64,
    /// Drops and repeats not yet matched to a fragment, by position in the video.
    unmatched: VecDeque<(u64, FrameCounts)>,
    /// Frames in the fragments so far.
    matched: u64,
}

impl FrameTally {
    /// Frame `number` is about to be given to FFmpeg.
    pub fn write(&mut self, number: u64) {
        let change = FrameCounts {
            written: 0,
            dropped: number.saturating_sub(self.next),
            repeated: u64::from(number < self.next),
        };
        if change != FrameCounts::default() {
            self.unmatched.push_back((self.written, change));
        }
        self.written += 1;
        self.next = self.next.max(number + 1);
    }

    /// The capture ended with frame `number` next in line, so whatever is missing before it was
    /// dropped during the last write. It counts with the last frame.
    pub fn end_before(&mut self, number: u64) {
        let dropped = number.saturating_sub(self.next);
        if dropped > 0 {
            let change = FrameCounts { dropped, ..FrameCounts::default() };
            self.unmatched.push_back((self.written.saturating_sub(1), change));
        }
    }

    /// The counts for the next fragment, which holds `frames` frames.
    pub fn next_fragment(&mut self, frames: u64) -> FrameCounts {
        self.matched += frames;
        let mut counts = FrameCounts { written: frames, ..FrameCounts::default() };
        while self.unmatched.front().is_some_and(|(at, _)| *at < self.matched) {
            if let Some((_, change)) = self.unmatched.pop_front() {
                counts += change;
            }
        }
        counts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counts(written: u64, dropped: u64, repeated: u64) -> FrameCounts {
        FrameCounts { written, dropped, repeated }
    }

    fn tally(numbers: &[u64]) -> FrameTally {
        let mut tally = FrameTally::default();
        numbers.iter().for_each(|&number| tally.write(number));
        tally
    }

    #[test]
    fn gaps_are_drops_and_old_numbers_are_repeats() {
        let numbers = [0, 1, 4, 5, 5, 6, 6];
        assert_eq!(tally(&numbers).next_fragment(7), counts(7, 2, 2));
        // 7 is still waiting: nothing was lost.
        let mut waiting = tally(&numbers);
        waiting.end_before(7);
        assert_eq!(waiting.next_fragment(7), counts(7, 2, 2));
        // 7 to 9 were lost during the last write.
        let mut lost = tally(&numbers);
        lost.end_before(10);
        assert_eq!(lost.next_fragment(6), counts(6, 2, 1));
        let last = lost.next_fragment(1);
        assert_eq!(last, counts(1, 3, 1));
        assert_eq!(last.to_string(), "1 written, 3 dropped, 1 repeated");
    }

    #[test]
    fn a_frame_that_survives_only_as_its_repeat_is_neither() {
        // 1 was queued twice, and the first of them dropped.
        assert_eq!(tally(&[0, 1, 2]).next_fragment(3), counts(3, 0, 0));
    }

    #[test]
    fn each_fragment_gets_what_happened_in_its_own_frames() {
        // Positions 0 to 6. FFmpeg has frames of later fragments before it finishes the first.
        let mut tally = tally(&[0, 1, 3, 6, 6, 7, 7]);
        assert_eq!(tally.next_fragment(3), counts(3, 1, 0));
        assert_eq!(tally.next_fragment(3), counts(3, 2, 1));
        assert_eq!(tally.next_fragment(1), counts(1, 0, 1));
        assert_eq!(tally.next_fragment(0), counts(0, 0, 0));
    }
}
