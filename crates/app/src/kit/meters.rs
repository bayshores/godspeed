//! The segment meter: shares laid end to end over a track. On first show each segment fills from
//! empty with the look's meter move, a little after the one before it; later it glides to a new
//! share. A status or a problem gets its colour here, the same in every look.

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Hsla, Window, div, px, relative};
use gs_core::study::progress::TopicStatus;

use crate::look::ActiveLook as _;
use crate::motion::moment::Moment;
use crate::motion::{self, Travel};

/// The space between two segments.
const APART: f32 = 2.;
/// The most a lesson's steps meter takes in a row.
pub(crate) const STEPS_MOST: f32 = 96.;

/// A topic's status on a meter: strong in its space's colour, shaky in it at 60 %, weak in the
/// wrong colour at 70 %, not tested on the track.
pub(crate) fn status_colour(status: TopicStatus, colour: usize, cx: &App) -> Hsla {
	let tokens = &cx.look().tokens;
	let fill = tokens.spaces[colour].fill;
	match status {
		TopicStatus::Strong => fill,
		TopicStatus::Shaky => fill.opacity(0.6),
		TopicStatus::Weak => tokens.status.wrong.opacity(0.7),
		TopicStatus::Untested => tokens.surface.track,
	}
}

/// A problem on a meter: done in its space's colour, not done on the track.
pub(crate) fn problem_colour(done: bool, colour: usize, cx: &App) -> Hsla {
	let tokens = &cx.look().tokens;
	if done { tokens.spaces[colour].fill } else { tokens.surface.track }
}

/// A meter named `id`, as wide as its parent gives it, `filled` of it taken by `parts`, each a
/// weight and a colour, side by side in the share their weights give them.
pub(crate) fn meter(id: &str, parts: &[(f32, Hsla)], filled: f32, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (height, track) = (tokens.size.meter, tokens.surface.track);
	let moves = cx.look().moves.meter;
	let total: f32 = parts.iter().map(|(weight, _)| weight).sum::<f32>().max(f32::MIN_POSITIVE);
	let key = ElementId::Name(format!("meter:{id}").into());
	let shown = *window.use_keyed_state(key.clone(), cx, |_, cx| Moment::now(cx)).read(cx);
	let segments: Vec<AnyElement> = window.with_element_namespace(key, |window| {
		parts
			.iter()
			.enumerate()
			.map(|(at, (weight, colour))| {
				let share = motion::to(at, weight / total * filled, moves.glide, Travel::Place, window, cx);
				let first = shown.at(moves.first, moves.apart * u32::try_from(at).unwrap_or(0), Travel::Place, window, cx);
				div().h_full().flex_none().w(relative(share * first)).bg(*colour).into_any_element()
			})
			.collect()
	});
	div().w_full().h(height).flex().gap(px(APART)).overflow_hidden().rounded(height / 2.).bg(track).children(segments).into_any_element()
}

#[cfg(test)]
mod tests {
	use std::time::Duration;

	use crate::look::LookKind;

	#[test]
	fn quiets_meter_fills_its_segments_20_ms_apart_in_480_ms_and_glides_after() {
		let moves = LookKind::Quiet.moves().meter;
		assert_eq!((moves.first.length, moves.apart, moves.glide.length), (Duration::from_millis(480), Duration::from_millis(20), Duration::from_millis(240)));
	}
}
