//! Progress bar and segment meter: square 14 px segments laid end to end over a centered 6 px
//! quarter-tone dotted track, gliding width over 420 ms ease-out.

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Hsla, Window, div, px, relative};
use gs_core::study::progress::TopicStatus;

use super::pixel;
use crate::look::ActiveLook as _;
use crate::motion::moment::Moment;
use crate::motion::{self, Travel};

/// The space between two segments.
const APART: f32 = 2.;
/// Height of the centered quarter-tone dotted track behind the 14 px bar.
const TRACK_H: f32 = 6.;

/// A topic's status on a meter: strong in its space's color, shaky at 60%, weak in the wrong
/// color at 70%, and untested left clear so the dotted track shows through.
pub(crate) fn status_color(status: TopicStatus, color_index: usize, cx: &App) -> Hsla {
	let tokens = &cx.look().tokens;
	let fill = tokens.spaces[color_index].fill;
	match status {
		TopicStatus::Strong => fill,
		TopicStatus::Shaky => fill.opacity(0.6),
		TopicStatus::Weak => tokens.status.wrong.opacity(0.7),
		TopicStatus::Untested => tokens.surface.track.opacity(0.),
	}
}

/// A problem on a meter: done in its space's color, not done clear over the dotted track.
pub(crate) fn problem_color(done: bool, color_index: usize, cx: &App) -> Hsla {
	let tokens = &cx.look().tokens;
	if done { tokens.spaces[color_index].fill } else { tokens.surface.track.opacity(0.) }
}

/// A square 14 px meter named `id`, as wide as its parent gives it, with `filled` of it taken by
/// `parts` over a centered 6 px quarter-tone dotted track.
pub(crate) fn meter(id: &str, parts: &[(f32, Hsla)], filled: f32, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (height, dot_color) = (tokens.size.meter, tokens.text.two);
	let moves = cx.look().moves.meter;
	let total: f32 = parts.iter().map(|(weight, _)| weight).sum::<f32>().max(f32::MIN_POSITIVE);
	let key = ElementId::Name(format!("meter:{id}").into());
	let shown = *window.use_keyed_state(key.clone(), cx, |_, cx| Moment::now(cx)).read(cx);
	let segments: Vec<AnyElement> = window.with_element_namespace(key, |window| {
		parts
			.iter()
			.enumerate()
			.map(|(at, (weight, color))| {
				let share = motion::to(at, weight / total * filled, moves.glide, Travel::Place, window, cx);
				let first = shown.at(moves.first, moves.apart * u32::try_from(at).unwrap_or(0), Travel::Place, window, cx);
				div().h_full().flex_none().w(relative(share * first)).bg(*color).into_any_element()
			})
			.collect()
	});
	let track_top = ((f32::from(height) - TRACK_H) * 0.5).max(0.);
	let track = div().absolute().left_0().right_0().top(px(track_top)).h(px(TRACK_H)).child(pixel::quarter_tone_track(dot_color));
	div()
		.relative()
		.w_full()
		.h(height)
		.overflow_hidden()
		.child(track)
		.child(div().relative().size_full().flex().gap(px(APART)).children(segments))
		.into_any_element()
}

#[cfg(test)]
mod tests {
	use std::time::Duration;

	use crate::look::quiet;

	#[test]
	fn quiets_meter_fills_and_glides_in_420_ms_with_20_ms_stagger() {
		let moves = quiet::moves().meter;
		assert_eq!((moves.first.length, moves.apart, moves.glide.length), (Duration::from_millis(420), Duration::from_millis(20), Duration::from_millis(420)));
	}
}
