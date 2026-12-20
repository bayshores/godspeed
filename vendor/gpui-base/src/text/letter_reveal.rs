// Modified for godspeed: a file godspeed added, for the letter reveal (NOTICE-MODIFICATIONS.md).
//! Letters shown one after another at a steady pace behind the words that arrived, and a caret
//! after the last letter shown. [`super::stream_fade::StreamFadeTracker`] keeps each letter as a
//! fade segment of its own; this file decides when each starts and where the caret stands.
//!
//! Every letter is laid out when its word arrives, unseen until its turn, so a word never moves
//! to the next line as it grows. A formula, a source mark or a diagram shows whole, as one letter
//! in its place in the text.

#[cfg(not(target_family = "wasm"))]
use std::time::Instant;
use std::{ops::Range, time::Duration};
#[cfg(target_family = "wasm")]
use web_time::Instant;

use gpui::{Bounds, Pixels, Point, TextStyle, Window, fill, point, px, size};

use super::stream_fade::{TextLeaf, TextLeafKey, is_cjk};

/// How fast letters show.
#[derive(Clone, Copy, Debug)]
pub(super) struct LetterPace {
    /// From one letter's start to the next one's.
    pub(super) step: Duration,
    /// The most the letters waiting may take to show; past it the newest show faster.
    pub(super) most_behind: Duration,
}

impl LetterPace {
    /// The step for `count` letters that start from `first` on, at `now`: the pace, or less when
    /// the last of them would start more than `most_behind` after `now`.
    fn step(&self, count: usize, first: Instant, now: Instant) -> Duration {
        let Ok(count) = u32::try_from(count) else {
            return Duration::ZERO;
        };
        if count == 0 {
            return self.step;
        }
        let room = (now + self.most_behind).saturating_duration_since(first);
        self.step.min(room / count)
    }
}

/// The letters' state between updates.
#[derive(Debug, Default)]
pub(super) struct Letters {
    /// When the next letter in line may start.
    next: Option<Instant>,
    /// Whether the text is still being written: its caret shows, and its last word waits until
    /// it is whole.
    pub(super) writing: bool,
    /// The leaf the text ends in, and where the word still being written in it starts.
    tail: Option<(TextLeafKey, usize)>,
    /// The leaf the text ends in, and its length: where the caret stands once every letter shows.
    end: Option<(TextLeafKey, usize)>,
    caret: Option<CaretLife>,
}

impl Letters {
    /// The text now ends in `leaf`, keyed `key`. When `source_complete` is true, the markdown
    /// source ended in whitespace or a CJK character that CommonMark stripped from the leaf, so
    /// the final word is already whole.
    pub(super) fn ends_in(&mut self, key: TextLeafKey, leaf: &TextLeaf, source_complete: bool) {
        let len = leaf.len();
        self.end = Some((key, len));
        self.tail = Some((key, if source_complete { len } else { unfinished_word(leaf) }));
    }

    /// Marks the current trailing leaf's final word as complete (e.g. when only trailing
    /// whitespace was appended after the last parsed block).
    pub(super) fn finish_tail(&mut self) {
        if let Some(end) = self.end {
            self.tail = Some(end);
        }
    }

    /// Whether the letter at `range` of leaf `key` waits because its word may still grow.
    fn holds(&self, key: TextLeafKey, range: &Range<usize>) -> bool {
        self.writing
            && self
                .tail
                .is_some_and(|(tail, from)| tail == key && range.start >= from)
    }

    /// The text starts or stops being written at `now`.
    pub(super) fn set_writing(&mut self, writing: bool, now: Instant) {
        self.writing = writing;
        if writing {
            self.caret = Some(CaretLife {
                came: now,
                going: None,
            });
        }
    }

    /// The queue is gone: what waited shows at once.
    pub(super) fn forget_queue(&mut self) {
        self.next = None;
    }

    /// Gives every letter that may start a time, in the order of `leaves`, at the pace after the
    /// letters already given one. `started` reads and sets a letter's start.
    pub(super) fn schedule<'a>(
        &mut self,
        pace: LetterPace,
        now: Instant,
        leaves: impl Iterator<Item = (TextLeafKey, &'a mut Option<Instant>, &'a Range<usize>)>,
    ) {
        let waiting: Vec<_> = leaves
            .filter(|(key, started, range)| started.is_none() && !self.holds(*key, range))
            .map(|(_, started, _)| started)
            .collect();
        let first = self.next.map_or(now, |next| next.max(now));
        let step = pace.step(waiting.len(), first, now);
        let mut at = first;
        for started in waiting {
            *started = Some(at);
            at += step;
        }
        self.next = Some(at);
    }

    /// Something came after the text: every letter that waits for its start gets a new one, in
    /// order, so the last starts within `within` of `now`. Gives, if any waited, when the letter
    /// after them would start: by then every one of them has begun to show.
    pub(super) fn hurry<'a>(
        &mut self,
        pace: LetterPace,
        within: Duration,
        now: Instant,
        leaves: impl Iterator<Item = (TextLeafKey, &'a mut Option<Instant>, &'a Range<usize>)>,
    ) -> Option<Instant> {
        let mut waited = false;
        let leaves: Vec<_> = leaves
            .map(|(key, started, range)| {
                if started.is_some_and(|at| at > now) {
                    *started = None;
                    waited = true;
                }
                (key, started, range)
            })
            .collect();
        if !waited {
            return None;
        }
        self.next = None;
        let most_behind = within.min(pace.most_behind);
        self.schedule(
            LetterPace {
                most_behind,
                ..pace
            },
            now,
            leaves.into_iter(),
        );
        self.next
    }

    /// The caret this frame, before the letter at `first_unseen` or at the text's end, while the
    /// text is written or its letters still show, then fading out. `settled` says no letter is
    /// left to show. `moving` turns true while the caret fades.
    pub(super) fn caret(
        &mut self,
        now: Instant,
        fade: Duration,
        reduced: bool,
        first_unseen: Option<(TextLeafKey, usize)>,
        settled: bool,
        moving: &mut bool,
    ) -> Option<(TextLeafKey, Caret)> {
        let life = self.caret.as_mut()?;
        if !self.writing && settled && life.going.is_none() {
            life.going = Some(now);
        }
        let Some(opacity) = life.opacity(now, fade, reduced) else {
            self.caret = None;
            return None;
        };
        *moving |= !reduced && life.moving(now, fade);
        let (key, offset) = first_unseen.or(self.end)?;
        Some((key, Caret { offset, opacity }))
    }
}

/// When the caret came, and when it began to go.
#[derive(Clone, Copy, Debug)]
struct CaretLife {
    came: Instant,
    going: Option<Instant>,
}

impl CaretLife {
    /// The caret's opacity at `now`, fading in and out over `fade`, or `None` once it has gone.
    fn opacity(&self, now: Instant, fade: Duration, reduced: bool) -> Option<f32> {
        if reduced {
            return self.going.is_none().then_some(1.);
        }
        let share = |since: Instant| {
            (now.saturating_duration_since(since).as_secs_f32() / fade.as_secs_f32()).min(1.)
        };
        match self.going {
            None => Some(share(self.came)),
            Some(going) => {
                let left = 1. - share(going);
                (left > 0.).then(|| left.min(share(self.came)))
            }
        }
    }

    fn moving(&self, now: Instant, fade: Duration) -> bool {
        self.came + fade > now || self.going.is_some_and(|going| going + fade > now)
    }
}

/// The caret in a piece of text: before its byte `offset`, at `opacity`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Caret {
    offset: usize,
    opacity: f32,
}

impl Caret {
    pub(crate) fn offset(&self) -> usize {
        self.offset
    }

    /// Paints the caret before the place whose top left is `at`: 2 wide and an em tall, centered
    /// on its line, in the words' color.
    pub(crate) fn paint(
        &self,
        at: Point<Pixels>,
        line_height: Pixels,
        style: &TextStyle,
        window: &mut Window,
    ) {
        let em = style.font_size.to_pixels(window.rem_size());
        let top = at.y + (line_height - em) / 2.;
        let bounds = Bounds::new(point(at.x + px(1.), top), size(px(2.), em));
        window.paint_quad(fill(bounds, style.color.opacity(self.opacity)));
    }
}

/// Takes the caret out of `caret` for the piece of text `start..end` of the bytes it counts in,
/// rebased to `start`, when it stands there. Pieces are taken in order, so a caret at the seam of
/// two goes to the first, and one before a piece, beside an object that holds no caret, to the
/// next.
pub(crate) fn take_caret(caret: &mut Option<Caret>, start: usize, end: usize) -> Option<Caret> {
    caret
        .take_if(|caret| caret.offset <= end)
        .map(|caret| Caret {
            offset: caret.offset.saturating_sub(start),
            ..caret
        })
}

/// How far an object at byte `at` has faded in: its letter's fade, or none when it is shown.
pub(crate) fn object_fade(fades: &[(Range<usize>, f32)], at: usize) -> f32 {
    fades
        .iter()
        .find(|(range, _)| range.contains(&at))
        .map_or(0., |(_, fade_out)| *fade_out)
}

/// The letters of `leaf` in `start..end`: each character, but an object (a formula, a source mark,
/// a diagram) as one.
pub(super) fn letters(leaf: &TextLeaf, start: usize, end: usize) -> Vec<Range<usize>> {
    let mut letters = Vec::new();
    let mut offset = 0;
    for (text, whole) in leaf.pieces() {
        let piece = offset..offset + text.len();
        offset = piece.end;
        if piece.end <= start || piece.start >= end {
            continue;
        }
        if whole {
            letters.push(piece.start.max(start)..piece.end.min(end));
            continue;
        }
        for (ix, c) in text.char_indices() {
            let at = piece.start + ix;
            if (start..end).contains(&at) {
                letters.push(at..at + c.len_utf8());
            }
        }
    }
    letters
}

/// Where the word that `leaf` ends in starts while it may still grow: after its last space, CJK
/// character or object, or the leaf's end when it ends in one.
fn unfinished_word(leaf: &TextLeaf) -> usize {
    let (mut from, mut offset) = (0, 0);
    for (text, whole) in leaf.pieces() {
        if whole {
            from = offset + text.len();
        } else {
            for (ix, c) in text.char_indices() {
                if c.is_whitespace() || is_cjk(c) {
                    from = offset + ix + c.len_utf8();
                }
            }
        }
        offset += text.len();
    }
    from
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEP: Duration = Duration::from_millis(10);
    const PACE: LetterPace = LetterPace {
        step: STEP,
        most_behind: Duration::from_millis(100),
    };

    fn plain(text: &str) -> TextLeaf<'static> {
        TextLeaf::Code(text.to_owned().into())
    }

    /// Schedules the waiting letters of `leaf` keyed by block 0, and gives each letter's start
    /// after `now`, or `None` for one that waits.
    fn schedule(letters: &mut Letters, leaf: &TextLeaf, now: Instant) -> Vec<Option<Duration>> {
        let key = TextLeafKey::block(0);
        let ranges = super::letters(leaf, 0, leaf.len());
        let mut starts = vec![None; ranges.len()];
        letters.ends_in(key, leaf, false);
        letters.schedule(
            PACE,
            now,
            starts
                .iter_mut()
                .zip(&ranges)
                .map(|(started, range)| (key, started, range)),
        );
        starts
            .into_iter()
            .map(|started| started.map(|at| at.saturating_duration_since(now)))
            .collect()
    }

    #[test]
    fn letters_start_one_after_another_and_wait_for_the_word_being_written() {
        let now = Instant::now();
        let mut letters = Letters::default();
        letters.set_writing(true, now);
        let starts = schedule(&mut letters, &plain("ab cd"), now);
        // "cd" may still grow, so it waits.
        assert_eq!(
            starts,
            vec![Some(Duration::ZERO), Some(STEP), Some(STEP * 2), None, None]
        );
        // Once written, it follows the letters before it.
        letters.set_writing(false, now);
        let mut tail = [None, None];
        let ranges = [3..4, 4..5];
        letters.schedule(
            PACE,
            now,
            tail.iter_mut()
                .zip(&ranges)
                .map(|(started, range)| (TextLeafKey::block(0), started, range)),
        );
        assert_eq!(tail, [Some(now + STEP * 3), Some(now + STEP * 4)]);
    }

    #[test]
    fn letters_far_behind_show_faster() {
        let now = Instant::now();
        let mut letters = Letters::default();
        // 20 letters at the pace would take 200 ms; they may take 100.
        let starts = schedule(&mut letters, &plain(&"a".repeat(20)), now);
        assert_eq!(starts[1], Some(Duration::from_millis(5)));
        assert_eq!(starts[19], Some(Duration::from_millis(95)));
    }

    /// The letters at `ranges` of block 0, with their starts in `starts`.
    fn leaves<'a>(
        starts: &'a mut [Option<Instant>],
        ranges: &'a [Range<usize>],
    ) -> impl Iterator<Item = (TextLeafKey, &'a mut Option<Instant>, &'a Range<usize>)> {
        starts
            .iter_mut()
            .zip(ranges)
            .map(|(started, range)| (TextLeafKey::block(0), started, range))
    }

    #[test]
    fn letters_hurry_when_something_comes_after_them() {
        let now = Instant::now();
        let mut letters = Letters::default();
        let ranges: Vec<_> = (0..6).map(|at| at..at + 1).collect();
        let mut starts = vec![None; 6];
        letters.schedule(PACE, now, leaves(&mut starts, &ranges));
        // At 25 ms three letters have started; the three left start within 6 ms, in order.
        let later = now + Duration::from_millis(25);
        let within = Duration::from_millis(6);
        let begun = letters.hurry(PACE, within, later, leaves(&mut starts, &ranges));
        let after: Vec<_> = starts
            .iter()
            .map(|at| at.unwrap().saturating_duration_since(now))
            .collect();
        assert_eq!(after[..3], [Duration::ZERO, STEP, STEP * 2]);
        let millis = Duration::from_millis;
        assert_eq!(after[3..], [millis(25), millis(27), millis(29)]);
        assert_eq!(begun.map(|at| at - now), Some(millis(31)));
        // With every letter started, nothing waits.
        let done = now + STEP * 10;
        assert_eq!(
            letters.hurry(PACE, within, done, leaves(&mut starts, &ranges)),
            None
        );
    }

    #[test]
    fn the_caret_fades_in_and_out_around_the_writing() {
        let fade = Duration::from_millis(100);
        let now = Instant::now();
        let mut letters = Letters::default();
        letters.ends_in(TextLeafKey::block(0), &plain("ab"), false);
        letters.set_writing(true, now);
        let mut moving = false;
        let caret = letters.caret(now + fade / 2, fade, false, None, true, &mut moving);
        assert_eq!(
            caret.map(|(_, caret)| (caret.offset, caret.opacity)),
            Some((2, 0.5))
        );
        assert!(moving);

        letters.set_writing(false, now + fade);
        let mut moving = false;
        let caret = letters.caret(now + fade, fade, false, None, true, &mut moving);
        assert_eq!(caret.map(|(_, caret)| caret.opacity), Some(1.));
        let gone = letters.caret(now + fade * 2, fade, false, None, true, &mut moving);
        assert_eq!(gone, None);
    }

    #[test]
    fn a_caret_at_a_seam_goes_to_the_first_piece() {
        let mut caret = Some(Caret {
            offset: 4,
            opacity: 1.,
        });
        assert_eq!(take_caret(&mut caret, 0, 2), None);
        assert_eq!(
            take_caret(&mut caret, 2, 4).map(|caret| caret.offset),
            Some(2)
        );
        assert_eq!(caret, None);
    }

    #[test]
    fn a_word_still_being_written_starts_after_the_last_space() {
        assert_eq!(unfinished_word(&plain("ab cd")), 3);
        assert_eq!(unfinished_word(&plain("ab ")), 3);
        assert_eq!(unfinished_word(&plain("你好")), 6);
        assert_eq!(letters(&plain("a\u{2019}s"), 0, 5), vec![0..1, 1..4, 4..5]);
    }

    #[test]
    fn trailing_whitespace_in_source_releases_the_last_word() {
        let now = Instant::now();
        let mut letters = Letters::default();
        letters.set_writing(true, now);
        let key = TextLeafKey::block(0);
        let leaf = plain("paragraph.");
        let ranges = super::letters(&leaf, 0, leaf.len());
        let mut starts = vec![None; ranges.len()];
        letters.ends_in(key, &leaf, true);
        letters.schedule(
            PACE,
            now,
            starts
                .iter_mut()
                .zip(&ranges)
                .map(|(started, range)| (key, started, range)),
        );
        assert!(starts.iter().all(Option::is_some), "source ending in whitespace releases final word");

        let mut letters = Letters::default();
        letters.set_writing(true, now);
        let mut starts = vec![None; ranges.len()];
        letters.ends_in(key, &leaf, false);
        letters.schedule(
            PACE,
            now,
            starts
                .iter_mut()
                .zip(&ranges)
                .map(|(started, range)| (key, started, range)),
        );
        assert!(starts.iter().all(Option::is_none), "word without trailing whitespace stays held");
        letters.finish_tail();
        letters.schedule(
            PACE,
            now,
            starts
                .iter_mut()
                .zip(&ranges)
                .map(|(started, range)| (key, started, range)),
        );
        assert!(starts.iter().all(Option::is_some), "finish_tail releases held word when trailing space arrives");
    }
}
