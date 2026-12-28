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
    total: FrameCounts,
    /// Number of the next frame if nothing is dropped or repeated.
    next: u64,
    /// Drops and repeats not yet matched to a fragment, by position in the video. `None` for a
    /// recording, which needs only the total.
    unmatched: Option<VecDeque<(u64, FrameCounts)>>,
    /// Frames in the fragments so far.
    matched: u64,
}

impl FrameTally {
    pub fn new(by_fragment: bool) -> Self {
        Self { unmatched: by_fragment.then(VecDeque::new), ..Self::default() }
    }

    /// Frame `number` is about to be given to FFmpeg.
    pub fn write(&mut self, number: u64) {
        let change = FrameCounts {
            written: 0,
            dropped: number.saturating_sub(self.next),
            repeated: u64::from(number < self.next),
        };
        if change != FrameCounts::default() {
            if let Some(unmatched) = &mut self.unmatched {
                unmatched.push_back((self.total.written, change));
            }
        }
        self.total += change;
        self.total.written += 1;
        self.next = self.next.max(number + 1);
    }

    /// The capture ended with frame `number` next in line, so whatever is missing before it was
    /// dropped during the last write.
    pub fn end_before(&mut self, number: u64) {
        self.total.dropped += number.saturating_sub(self.next);
        self.next = self.next.max(number);
    }

    /// The counts for the next fragment, which holds `frames` frames.
    pub fn next_fragment(&mut self, frames: u64) -> FrameCounts {
        self.matched += frames;
        let mut counts = FrameCounts { written: frames, ..FrameCounts::default() };
        if let Some(unmatched) = &mut self.unmatched {
            while unmatched.front().is_some_and(|(at, _)| *at < self.matched) {
                if let Some((_, change)) = unmatched.pop_front() {
                    counts += change;
                }
            }
        }
        counts
    }

    pub fn total(&self) -> FrameCounts {
        self.total
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counts(written: u64, dropped: u64, repeated: u64) -> FrameCounts {
        FrameCounts { written, dropped, repeated }
    }

    #[test]
    fn gaps_are_drops_and_old_numbers_are_repeats() {
        let mut tally = FrameTally::new(false);
        for number in [0, 1, 4, 5, 5, 6, 6] {
            tally.write(number);
        }
        assert_eq!(tally.total(), counts(7, 2, 2));
        // 7 is still waiting: nothing was lost. Then 7 to 9 were.
        tally.end_before(7);
        assert_eq!(tally.total(), counts(7, 2, 2));
        tally.end_before(10);
        assert_eq!(tally.total(), counts(7, 5, 2));
        assert_eq!(tally.total().to_string(), "7 written, 5 dropped, 2 repeated");
    }

    #[test]
    fn a_frame_that_survives_only_as_its_repeat_is_neither() {
        let mut tally = FrameTally::new(false);
        // 1 was queued twice, and the first of them dropped.
        for number in [0, 1, 2] {
            tally.write(number);
        }
        assert_eq!(tally.total(), counts(3, 0, 0));
    }

    #[test]
    fn each_fragment_gets_what_happened_in_its_own_frames() {
        let mut tally = FrameTally::new(true);
        // Positions 0 to 6. FFmpeg has frames of later fragments before it finishes the first.
        for number in [0, 1, 3, 6, 6, 7, 7] {
            tally.write(number);
        }
        assert_eq!(tally.next_fragment(3), counts(3, 1, 0));
        assert_eq!(tally.next_fragment(3), counts(3, 2, 1));
        assert_eq!(tally.next_fragment(1), counts(1, 0, 1));
        assert_eq!(tally.next_fragment(0), counts(0, 0, 0));
        assert_eq!(tally.total(), counts(7, 3, 2));
    }
}
