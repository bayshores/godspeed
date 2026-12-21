// Modified for godspeed: the letter reveal and its caret (NOTICE-MODIFICATIONS.md).
//! Fades streamed text in: the rendered characters an update adds start
//! transparent and reach full color over [`TextViewMotion::stream_fade`],
//! as one chunk, or word by word (character by character for CJK) when
//! [`TextViewMotion::stream_fade_stagger`] separates them. An update too
//! large to light up within one fade goes back to fading as one chunk -- see
//! [`TextViewMotion::stagger_step`].
//!
//! The tracker compares rendered text, not source, so `**bo` completing into
//! bold `bold` fades the changed glyphs rather than mapping source bytes.

#[cfg(not(target_family = "wasm"))]
use std::time::Instant;
use std::{ops::Range, sync::Arc, time::Duration};
#[cfg(target_family = "wasm")]
use web_time::Instant;

use gpui::{ElementId, SharedString};

use super::{
    document::ParsedDocument,
    letter_reveal::{Caret, LetterPace, Letters, letters},
    node::{BlockNode, InlineNode, Paragraph},
};
use crate::motion::{Easing, Timing};

/// Motion policy of a text view. Base plays it; every duration defaults to
/// zero, so an unstyled view adopts new content at once.
#[derive(Clone, Debug)]
pub struct TextViewMotion {
    stream_fade: Duration,
    stream_fade_stagger: Duration,
    stream_fade_easing: Easing,
    /// Modified for godspeed: the letter reveal's pace, when letters show one after another.
    letter_pace: Option<LetterPace>,
}

impl Default for TextViewMotion {
    fn default() -> Self {
        Self {
            stream_fade: Duration::ZERO,
            stream_fade_stagger: Duration::ZERO,
            stream_fade_easing: Easing::default(),
            letter_pace: None,
        }
    }
}

impl TextViewMotion {
    /// How long the text an update appends takes to reach full color.
    pub fn with_stream_fade(mut self, duration: Duration) -> Self {
        self.stream_fade = duration;
        self
    }

    /// How much later each further word of one update starts fading than
    /// the word before it; zero fades the update as one chunk. A long update
    /// is compressed so its last word starts within one [`Self::stream_fade`].
    pub fn with_stream_fade_stagger(mut self, stagger: Duration) -> Self {
        self.stream_fade_stagger = stagger;
        self
    }

    /// The curve the appended text fades in along.
    pub fn with_stream_fade_easing(mut self, easing: Easing) -> Self {
        self.stream_fade_easing = easing;
        self
    }

    /// Modified for godspeed: the text an update appends shows letter by letter after the letters
    /// before it, `letters_a_second` of them, each fading in over [`Self::stream_fade`]. A formula
    /// or a diagram shows whole in its place, as one letter. When the letters waiting would take
    /// longer than `most_behind` to show, the newest show faster, so the text trails the words
    /// by no more. While the text is being written
    /// ([`TextViewState::set_writing`](super::TextViewState::set_writing)) a caret stands after
    /// the last letter shown, and the last word waits until it is whole, so no word grows past
    /// the end of its line and moves to the next.
    pub fn with_letter_pace(mut self, letters_a_second: f64, most_behind: Duration) -> Self {
        self.letter_pace = Some(LetterPace {
            step: Duration::from_secs_f64(1. / letters_a_second),
            most_behind,
        });
        self
    }

    pub fn stream_fade(&self) -> Duration {
        self.stream_fade
    }

    pub fn stream_fade_stagger(&self) -> Duration {
        self.stream_fade_stagger
    }

    pub fn stream_fade_easing(&self) -> &Easing {
        &self.stream_fade_easing
    }

    /// The start offset between consecutive words of an update `words` long: the stagger as
    /// asked, or nothing.
    ///
    /// Staggering only reads as words arriving one after another while the whole update lights
    /// up well within one [`Self::stream_fade`]. Once the last word would start later than
    /// that, what is left is a sweep drawn across text that appeared at once -- and an update
    /// that large (`stream_fade / stream_fade_stagger` words and up) was not typed anyway.
    /// Squeezing the step to fit only makes the sweep faster, so drop it instead and let the
    /// update fade as one chunk.
    fn stagger_step(&self, words: usize) -> Duration {
        if words < 2 {
            return Duration::ZERO;
        }
        let span = self.stream_fade_stagger.as_nanos() * (words as u128 - 1);
        if span > self.stream_fade.as_nanos() {
            return Duration::ZERO;
        }
        self.stream_fade_stagger
    }
}

/// Identifies one run of rendered text across re-parses: the source start of
/// the block that owns it, plus the cell ordinal inside a table.
///
/// Keys order as their leaves appear in the document.
#[derive(Clone, Copy, Debug, Eq, PartialEq, PartialOrd, Ord)]
pub(crate) struct TextLeafKey {
    block_start: usize,
    ordinal: usize,
}

/// The key as an element id, for a leaf that needs element state or an
/// accessibility identity: unique per leaf, and allocation-free, as it is
/// built every frame.
impl From<TextLeafKey> for ElementId {
    fn from(key: TextLeafKey) -> Self {
        let mut bytes = [0; 20];
        bytes[..8].copy_from_slice(&(key.block_start as u64).to_le_bytes());
        bytes[8..16].copy_from_slice(&(key.ordinal as u64).to_le_bytes());
        ElementId::OpaqueId(bytes)
    }
}

impl TextLeafKey {
    pub(crate) fn block(start: usize) -> Self {
        Self {
            block_start: start,
            ordinal: 0,
        }
    }

    pub(crate) fn table_cell(table_start: usize, ordinal: usize) -> Self {
        Self {
            block_start: table_start,
            ordinal: ordinal + 1,
        }
    }

    pub(crate) fn block_start(&self) -> usize {
        self.block_start
    }

    /// The index of the table cell the leaf is, among all the cells of its
    /// table, or `None` when it is not a cell.
    pub(crate) fn cell_ix(&self) -> Option<usize> {
        self.ordinal.checked_sub(1)
    }

    /// The same leaf in its block moved to start at `block_start`.
    pub(crate) fn moved_to(self, block_start: usize) -> Self {
        Self {
            block_start,
            ordinal: self.ordinal,
        }
    }
}

/// Rendered byte ranges with the [`gpui::HighlightStyle::fade_out`] factor
/// each one paints with this frame: `1.0` transparent, `0.0` opaque.
pub(crate) type FadeRanges = Vec<(Range<usize>, f32)>;

/// One frame's fade factors, resolved once per render so node rendering only
/// looks up its leaf.
#[derive(Debug, Default)]
pub(crate) struct StreamFadeFrame {
    leaves: Vec<(TextLeafKey, FadeRanges)>,
    /// Modified for godspeed: the caret, in its leaf.
    caret: Option<(TextLeafKey, Caret)>,
    /// Modified for godspeed: whether a later frame looks different, so one must follow.
    moving: bool,
}

impl StreamFadeFrame {
    pub(crate) fn fades(&self, key: TextLeafKey) -> Option<&[(Range<usize>, f32)]> {
        self.leaves
            .iter()
            .find(|(leaf, _)| *leaf == key)
            .map(|(_, fades)| fades.as_slice())
    }

    /// Modified for godspeed: the caret, when it stands in leaf `key`.
    pub(crate) fn caret(&self, key: TextLeafKey) -> Option<Caret> {
        self.caret
            .filter(|(leaf, _)| *leaf == key)
            .map(|(_, caret)| caret)
    }

    /// Modified for godspeed.
    pub(crate) fn moving(&self) -> bool {
        self.moving
    }

    /// Modified for godspeed: builds a single-leaf fade frame for unit tests.
    #[cfg(test)]
    pub(crate) fn for_test(key: TextLeafKey, fades: Vec<(Range<usize>, f32)>) -> Self {
        Self {
            leaves: vec![(key, fades)],
            caret: None,
            moving: false,
        }
    }
}

struct FadeSegment {
    range: Range<usize>,
    /// Modified for godspeed: `None` while a letter waits for its turn.
    started_at: Option<Instant>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum PendingUpdate {
    #[default]
    None,
    /// Every update since the last parse extended the text, which was
    /// `origin` bytes long before the first of them.
    Extend {
        origin: usize,
    },
    Replace,
}

/// Tracks which rendered text arrived recently and samples its fade.
#[derive(Default)]
pub(super) struct StreamFadeTracker {
    motion: TextViewMotion,
    pending: PendingUpdate,
    segments: Vec<(TextLeafKey, Vec<FadeSegment>)>,
    /// Modified for godspeed.
    letters: Letters,
}

impl StreamFadeTracker {
    pub(super) fn set_motion(&mut self, motion: TextViewMotion) {
        if motion.stream_fade.is_zero() {
            self.segments.clear();
            self.pending = PendingUpdate::None;
        }
        self.motion = motion;
    }

    pub(super) fn is_enabled(&self) -> bool {
        !self.motion.stream_fade.is_zero()
    }

    /// Modified for godspeed: whether letters show one after another, as fast as the screen draws.
    pub(super) fn is_paced(&self) -> bool {
        self.motion.letter_pace.is_some()
    }

    /// Modified for godspeed: the text starts or stops being written at `now`. Once written, its
    /// last word shows.
    pub(super) fn set_writing(&mut self, writing: bool, now: Instant) {
        if writing == self.letters.writing {
            return;
        }
        self.letters.set_writing(writing, now);
        self.schedule(now);
    }

    /// Modified for godspeed: gives each letter that may start its time, in reading order.
    fn schedule(&mut self, now: Instant) {
        let Some(pace) = self.motion.letter_pace else {
            return;
        };
        self.segments.sort_by_key(|(key, _)| *key);
        let leaves = self.segments.iter_mut().flat_map(|(key, segments)| {
            segments
                .iter_mut()
                .map(|segment| (*key, &mut segment.started_at, &segment.range))
        });
        self.letters.schedule(pace, now, leaves);
    }

    /// Modified for godspeed: something came after the text, so the letters still waiting start
    /// within `within` of `now`, in reading order. Gives, if any waited, when all have begun.
    pub(super) fn hurry(&mut self, within: Duration, now: Instant) -> Option<Instant> {
        let pace = self.motion.letter_pace?;
        self.segments.sort_by_key(|(key, _)| *key);
        let leaves = self.segments.iter_mut().flat_map(|(key, segments)| {
            segments
                .iter_mut()
                .map(|segment| (*key, &mut segment.started_at, &segment.range))
        });
        self.letters.hurry(pace, within, now, leaves)
    }

    /// The next update extends the current text, which is `len` bytes long.
    pub(super) fn note_extend(&mut self, len: usize) {
        if !self.is_enabled() {
            return;
        }
        self.pending = match self.pending {
            PendingUpdate::None => PendingUpdate::Extend { origin: len },
            PendingUpdate::Extend { origin } => PendingUpdate::Extend {
                origin: origin.min(len),
            },
            PendingUpdate::Replace => PendingUpdate::Replace,
        };
    }

    /// The next update replaces the current text.
    pub(super) fn note_replace(&mut self) {
        if self.is_enabled() {
            self.pending = PendingUpdate::Replace;
        }
    }

    /// Forgets the noted update after its parse failed.
    pub(super) fn discard_pending(&mut self) {
        self.pending = PendingUpdate::None;
    }

    /// Records what `new` renders that `old` did not, for the updates noted
    /// since the last call, as segments that start fading at `now`.
    ///
    /// Only blocks the extension reaches are compared, walking both documents
    /// from the tail, so a chunk landing at the end of a long document costs
    /// one paragraph, not the document.
    pub(super) fn record(&mut self, old: &ParsedDocument, new: &ParsedDocument, now: Instant) {
        let pending = std::mem::take(&mut self.pending);
        if !self.is_enabled() {
            self.segments.clear();
            return;
        }
        let origin = match pending {
            PendingUpdate::None => return,
            PendingUpdate::Replace => {
                self.segments.clear();
                // Modified for godspeed.
                self.letters.forget_queue();
                return;
            }
            PendingUpdate::Extend { origin } => origin,
        };

        // Modified for godspeed: CommonMark strips trailing spaces and paragraph/heading breaks
        // from parsed leaf text, so check the raw source to see whether the final word is whole.
        let source_complete = new
            .source
            .chars()
            .last()
            .is_some_and(|c| c.is_whitespace() || is_cjk(c));

        // Modified for godspeed: with letters, a formula or a diagram block waits its turn too.
        let objects = self.is_paced();
        let mut affected = Vec::new();
        for block in new.blocks.iter().rev() {
            if block.span().is_some_and(|span| span.end <= origin) {
                break;
            }
            leaves(block, objects, &mut affected);
        }
        let Some(first_start) = affected.iter().map(|(key, _)| key.block_start).min() else {
            if source_complete {
                self.letters.finish_tail();
                self.schedule(now);
            }
            return;
        };

        let mut previous = Vec::new();
        for block in old.blocks.iter().rev() {
            if block.span().is_some_and(|span| span.end < first_start) {
                break;
            }
            leaves(block, objects, &mut previous);
        }
        // Modified for godspeed: the text ends in the last leaf the update reaches.
        if let Some((key, leaf)) = affected.iter().max_by_key(|(key, _)| *key) {
            self.letters.ends_in(*key, leaf, source_complete);
        }

        for (key, leaf) in affected {
            let len = leaf.len();
            let old = previous
                .iter()
                .find(|(previous_key, _)| *previous_key == key);
            let prefix = old.map_or(0, |(_, old_leaf)| leaf.common_prefix_len(old_leaf));
            let segments = match self.segments.iter().position(|(k, _)| *k == key) {
                Some(ix) => &mut self.segments[ix].1,
                None => {
                    self.segments.push((key, Vec::new()));
                    &mut self.segments.last_mut().expect("just pushed").1
                }
            };
            // Modified for godspeed: as far as the old text showed, the text that replaces it
            // shows at once.
            let shown = segments
                .iter()
                .find(|segment| segment.started_at.is_none_or(|start| start > now))
                .map_or_else(
                    || old.map_or(0, |(_, old_leaf)| old_leaf.len()),
                    |segment| segment.range.start,
                );
            // Text past the divergence is repainted, so its earlier fade no
            // longer describes what is on screen.
            segments.retain_mut(|segment| {
                segment.range.end = segment.range.end.min(prefix);
                segment.range.start < segment.range.end
            });
            if prefix >= len {
                continue;
            }
            // Modified for godspeed: each new letter waits for its turn.
            if self.motion.letter_pace.is_some() {
                let from = floor_char_boundary(leaf.chunks(), shown.clamp(prefix, len));
                segments.extend(
                    letters(&leaf, from, len)
                        .into_iter()
                        .map(|range| FadeSegment {
                            range,
                            started_at: None,
                        }),
                );
                continue;
            }
            if self.motion.stream_fade_stagger.is_zero() {
                segments.push(FadeSegment {
                    range: prefix..len,
                    started_at: Some(now),
                });
                continue;
            }
            let words = fade_units(leaf.chunks(), prefix, len);
            let step = self.motion.stagger_step(words.len());
            for (ix, range) in words.into_iter().enumerate() {
                segments.push(FadeSegment {
                    range,
                    started_at: Some(now + step * ix as u32),
                });
            }
        }
        self.segments.retain(|(_, segments)| !segments.is_empty());
        // Modified for godspeed.
        self.schedule(now);
    }

    /// Samples every unfinished segment at `now`, dropping the finished ones.
    /// `None` means nothing is fading, so no frame needs to follow.
    pub(super) fn frame(
        &mut self,
        now: Instant,
        reduce_motion: bool,
    ) -> Option<Arc<StreamFadeFrame>> {
        // Modified for godspeed: a frame also carries the caret, and under reduced motion letters
        // show at once but a word still being written stays unseen.
        if !self.is_enabled() {
            self.segments.clear();
            return None;
        }
        if reduce_motion {
            for (_, segments) in &mut self.segments {
                segments.retain(|segment| segment.started_at.is_none());
            }
            self.letters.forget_queue();
        }
        let timing =
            Timing::new(self.motion.stream_fade).ease(self.motion.stream_fade_easing.clone());
        let paced = self.is_paced();
        let mut moving = false;
        let mut first_unseen = None;
        let mut leaves = Vec::with_capacity(self.segments.len());
        self.segments.retain_mut(|(key, segments)| {
            let mut fades: FadeRanges = Vec::with_capacity(segments.len());
            segments.retain(|segment| {
                let fade_out = match segment.started_at {
                    Some(started_at) => {
                        let sample = timing.sample(now.saturating_duration_since(started_at));
                        if sample.finished {
                            return false;
                        }
                        moving = true;
                        (1.0 - sample.directed_progress).clamp(0.0, 1.0)
                    }
                    None => 1.0,
                };
                if fade_out >= 1.0 && first_unseen.is_none() {
                    first_unseen = Some((*key, segment.range.start));
                }
                // Neighboring letters at the same fade are one range.
                match fades.last_mut() {
                    Some((range, last))
                        if paced && *last == fade_out && range.end == segment.range.start =>
                    {
                        range.end = segment.range.end;
                    }
                    _ => fades.push((segment.range.clone(), fade_out)),
                }
                true
            });
            if fades.is_empty() {
                return false;
            }
            leaves.push((*key, fades));
            true
        });
        let settled = !moving;
        let caret = self.letters.caret(
            now,
            self.motion.stream_fade,
            reduce_motion,
            first_unseen,
            settled,
            &mut moving,
        );
        (!leaves.is_empty() || caret.is_some()).then(|| {
            Arc::new(StreamFadeFrame {
                leaves,
                caret,
                moving,
            })
        })
    }
}

/// A block's rendered text, in the byte space its highlights use.
pub(super) enum TextLeaf<'a> {
    Paragraph(&'a Paragraph),
    Code(SharedString),
    /// Modified for godspeed: a formula or a diagram block, which shows whole, as one letter.
    Object,
}

/// Modified for godspeed: the text an object block stands for.
const OBJECT: &str = "\u{FFFC}";

enum Chunks<'a> {
    Paragraph(std::slice::Iter<'a, InlineNode>),
    Code(Option<&'a str>),
}

impl<'a> Iterator for Chunks<'a> {
    type Item = &'a str;

    fn next(&mut self) -> Option<&'a str> {
        match self {
            Self::Paragraph(nodes) => nodes.next().map(|node| node.text.as_ref()),
            Self::Code(code) => code.take(),
        }
    }
}

impl TextLeaf<'_> {
    fn chunks(&self) -> Chunks<'_> {
        match self {
            Self::Paragraph(paragraph) => Chunks::Paragraph(paragraph.children.iter()),
            Self::Code(code) => Chunks::Code(Some(code.as_ref())),
            Self::Object => Chunks::Code(Some(OBJECT)),
        }
    }

    /// Modified for godspeed: the leaf's text in pieces, each with whether it shows whole: an
    /// object (a formula, a source mark, a diagram), not letters.
    pub(super) fn pieces(&self) -> impl Iterator<Item = (&str, bool)> {
        let paragraph = match self {
            Self::Paragraph(paragraph) => paragraph.children.as_slice(),
            _ => &[],
        };
        let other = match self {
            Self::Paragraph(_) => None,
            Self::Code(code) => Some((code.as_ref(), false)),
            Self::Object => Some((OBJECT, true)),
        };
        paragraph
            .iter()
            .map(|node| (node.text.as_ref(), node.custom.is_some()))
            .chain(other)
    }

    /// Modified for godspeed: visible to the letter reveal.
    pub(super) fn len(&self) -> usize {
        self.chunks().map(str::len).sum()
    }

    /// The length of the rendered text `self` shares with `old`, on a char
    /// boundary of `self`.
    pub(super) fn common_prefix_len(&self, old: &Self) -> usize {
        let prefix = common_prefix_len(self.chunks(), old.chunks());
        floor_char_boundary(self.chunks(), prefix)
    }
}

pub(super) fn text_leaves<'a>(block: &'a BlockNode, out: &mut Vec<(TextLeafKey, TextLeaf<'a>)>) {
    leaves(block, false, out);
}

/// Modified for godspeed: first non-empty leaf key inside `children`, reusing
/// [`leaves`] so block surfaces track the exact leaf that reveals first
/// (including custom math/diagram blocks and skipping empty table cells).
pub(super) fn first_leaf_key(children: &[BlockNode]) -> Option<TextLeafKey> {
    let mut out = Vec::new();
    for child in children {
        if BlockNode::draws_nothing(child) {
            continue;
        }
        leaves(child, true, &mut out);
        if let Some((key, _)) = out.drain(..).find(|(_, leaf)| leaf.len() > 0) {
            return Some(key);
        }
    }
    None
}

/// Modified for godspeed: [`text_leaves`], with each formula or diagram block too when `objects`.
fn leaves<'a>(block: &'a BlockNode, objects: bool, out: &mut Vec<(TextLeafKey, TextLeaf<'a>)>) {
    match block {
        BlockNode::Paragraph(paragraph) => {
            if let Some(span) = paragraph.span {
                out.push((
                    TextLeafKey::block(span.start),
                    TextLeaf::Paragraph(paragraph),
                ));
            }
        }
        BlockNode::Heading {
            children,
            span: Some(span),
            ..
        } => out.push((
            TextLeafKey::block(span.start),
            TextLeaf::Paragraph(children),
        )),
        BlockNode::CodeBlock(code_block) => {
            if let Some(span) = code_block.span {
                out.push((
                    TextLeafKey::block(span.start),
                    TextLeaf::Code(code_block.code()),
                ));
            }
        }
        BlockNode::Table(table) => {
            if let Some(span) = table.span {
                let cells = table.children.iter().flat_map(|row| row.children.iter());
                for (ordinal, cell) in cells.enumerate() {
                    out.push((
                        TextLeafKey::table_cell(span.start, ordinal),
                        TextLeaf::Paragraph(&cell.children),
                    ));
                }
            }
        }
        BlockNode::Root { children, .. }
        | BlockNode::Blockquote { children, .. }
        | BlockNode::Surface { children, .. }
        | BlockNode::List { children, .. }
        | BlockNode::ListItem { children, .. } => {
            for child in children {
                leaves(child, objects, out);
            }
        }
        BlockNode::Custom { node, .. } if objects => {
            if let Some(span) = node.span {
                out.push((TextLeafKey::block(span.start), TextLeaf::Object));
            }
        }
        _ => {}
    }
}

/// Compares chunk by chunk with slice equality, descending to bytes only at
/// the first chunk pair that differs.
fn common_prefix_len<'a>(
    mut a: impl Iterator<Item = &'a str>,
    mut b: impl Iterator<Item = &'a str>,
) -> usize {
    let (mut a_rest, mut b_rest): (&[u8], &[u8]) = (&[], &[]);
    let mut len = 0;
    loop {
        if a_rest.is_empty() {
            match a.next() {
                Some(chunk) => a_rest = chunk.as_bytes(),
                None => return len,
            }
            continue;
        }
        if b_rest.is_empty() {
            match b.next() {
                Some(chunk) => b_rest = chunk.as_bytes(),
                None => return len,
            }
            continue;
        }
        let step = a_rest.len().min(b_rest.len());
        if a_rest[..step] != b_rest[..step] {
            return len
                + a_rest
                    .iter()
                    .zip(b_rest)
                    .take_while(|(x, y)| x == y)
                    .count();
        }
        len += step;
        a_rest = &a_rest[step..];
        b_rest = &b_rest[step..];
    }
}

/// Splits `start..end` of the rendered text into the units that fade one
/// after another: a word together with the whitespace after it, or one CJK
/// character, since CJK text has no spaces to reveal it by.
fn fade_units<'a>(
    chunks: impl Iterator<Item = &'a str>,
    start: usize,
    end: usize,
) -> Vec<Range<usize>> {
    let mut units = Vec::new();
    let mut unit_start = start;
    let mut unit_has_glyph = false;
    let mut previous: Option<char> = None;
    let mut offset = 0;
    for chunk in chunks {
        if offset + chunk.len() <= start {
            offset += chunk.len();
            previous = chunk.chars().next_back();
            continue;
        }
        for (ix, c) in chunk.char_indices() {
            let position = offset + ix;
            if position >= end {
                break;
            }
            if position >= start {
                let starts_unit = unit_has_glyph
                    && !c.is_whitespace()
                    && (is_cjk(c) || previous.is_some_and(|p| p.is_whitespace() || is_cjk(p)));
                if starts_unit && position > unit_start {
                    units.push(unit_start..position);
                    unit_start = position;
                    unit_has_glyph = false;
                }
                unit_has_glyph |= !c.is_whitespace();
            }
            previous = Some(c);
        }
        offset += chunk.len();
        if offset >= end {
            break;
        }
    }
    if unit_start < end {
        units.push(unit_start..end);
    }
    units
}

/// Modified for godspeed: visible to the letter reveal.
pub(super) fn is_cjk(c: char) -> bool {
    matches!(
        u32::from(c),
        0x3040..=0x30FF // Hiragana, Katakana
            | 0x3400..=0x4DBF // CJK Unified Ideographs Extension A
            | 0x4E00..=0x9FFF // CJK Unified Ideographs
            | 0xAC00..=0xD7AF // Hangul syllables
            | 0xF900..=0xFAFF // CJK Compatibility Ideographs
            | 0x20000..=0x2FA1F // CJK Unified Ideographs Extensions B and later
    )
}

fn floor_char_boundary<'a>(chunks: impl Iterator<Item = &'a str>, offset: usize) -> usize {
    let mut start = 0;
    for chunk in chunks {
        let end = start + chunk.len();
        if offset < end {
            let mut local = offset - start;
            while !chunk.is_char_boundary(local) {
                local -= 1;
            }
            return start + local;
        }
        start = end;
    }
    offset
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_prefix_spans_chunk_boundaries() {
        assert_eq!(
            common_prefix_len(["ab", "cd"].into_iter(), ["abc", "d"].into_iter()),
            4
        );
        assert_eq!(
            common_prefix_len(["ab", "cd"].into_iter(), ["abc", "x"].into_iter()),
            3
        );
        assert_eq!(
            common_prefix_len(["", "ab"].into_iter(), ["a", "", "b", "c"].into_iter()),
            2
        );
        assert_eq!(common_prefix_len(["ab"].into_iter(), [].into_iter()), 0);
    }

    #[test]
    fn fade_units_are_words_with_their_trailing_space() {
        let text = ["hello", " one two", "  three"];
        assert_eq!(
            fade_units(text.into_iter(), 5, 20),
            vec![5..10, 10..15, 15..20]
        );
        // A unit that is only whitespace joins the word after it.
        assert_eq!(fade_units(["a  b"].into_iter(), 1, 4), vec![1..4]);
        assert_eq!(
            fade_units(["abc"].into_iter(), 3, 3),
            Vec::<Range<usize>>::new()
        );
    }

    #[test]
    fn fade_units_split_cjk_by_character() {
        assert_eq!(
            fade_units(["你好，世界 ok"].into_iter(), 0, 18),
            vec![0..3, 3..6, 6..9, 9..12, 12..16, 16..18]
        );
        // Latin before CJK starts a unit at the script change.
        assert_eq!(fade_units(["ab中"].into_iter(), 0, 5), vec![0..2, 2..5]);
    }

    #[test]
    fn stagger_holds_while_the_update_lights_up_within_one_fade() {
        let motion = TextViewMotion::default()
            .with_stream_fade(Duration::from_millis(600))
            .with_stream_fade_stagger(Duration::from_millis(100));
        assert_eq!(motion.stagger_step(1), Duration::ZERO);
        assert_eq!(motion.stagger_step(3), Duration::from_millis(100));
        // The 7th word starts at 600 ms, exactly one fade in -- still the stagger as asked.
        assert_eq!(motion.stagger_step(7), Duration::from_millis(100));
    }

    #[test]
    fn an_update_too_large_to_light_up_in_one_fade_fades_as_one_chunk() {
        let motion = TextViewMotion::default()
            .with_stream_fade(Duration::from_millis(600))
            .with_stream_fade_stagger(Duration::from_millis(100));
        // An 8th word would start past the fade: that is a sweep, not typing.
        assert_eq!(motion.stagger_step(8), Duration::ZERO);
        assert_eq!(motion.stagger_step(200), Duration::ZERO);
        // Without a stagger nothing changes -- every update was already one chunk.
        let plain = TextViewMotion::default().with_stream_fade(Duration::from_millis(600));
        assert_eq!(plain.stagger_step(200), Duration::ZERO);
    }

    #[test]
    fn prefix_never_splits_a_character() {
        // "中" and "串" share their first UTF-8 byte.
        let new = "a中";
        let old = "a串";
        let prefix = common_prefix_len([new].into_iter(), [old].into_iter());
        assert!(prefix > 1 && !new.is_char_boundary(prefix));
        assert_eq!(floor_char_boundary([new].into_iter(), prefix), 1);
        assert_eq!(floor_char_boundary(["a", "中"].into_iter(), 4), 4);
    }
}
