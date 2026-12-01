//! Progress bar and segment meter: square 14 px segments laid end to end over a centered 6 px
//! quarter-tone dotted track, gliding width over 420 ms ease-out.

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Hsla, Pixels, Window, div, px, relative};
use gs_core::study::progress::TopicStatus;

use super::pixel;
use crate::look::ActiveLook as _;
use crate::motion::moment::Moment;
use crate::motion::{self, Travel};

/// The space between two segments.
const APART: f32 = 2.;
/// Height of the centered quarter-tone dotted track behind the 14 px bar.
const TRACK_H: f32 = 6.;

/// A topic's status on a meter in the ramp's colors, as `rampColor` gives them for the status's rate
/// (`STATUS_LEGEND`): strong 0.9, shaky 0.7, weak 0.3, and untested in the quietest ink.
pub(crate) fn status_color(status: TopicStatus, cx: &App) -> Hsla {
	let tokens = &cx.look().tokens;
	match status {
		TopicStatus::Strong => tokens.status.ramp[4],
		TopicStatus::Shaky => tokens.status.ramp[3],
		TopicStatus::Weak => tokens.status.ramp[0],
		TopicStatus::Untested => tokens.text.three,
	}
}

/// A problem on a meter: done in its space's color, not done clear over the dotted track.
pub(crate) fn problem_color(done: bool, color_index: usize, cx: &App) -> Hsla {
	let tokens = &cx.look().tokens;
	if done { tokens.spaces[color_index].fill } else { tokens.surface.track.opacity(0.) }
}

/// A square 14 px meter named `id`, as wide as its parent gives it, with `filled` of it taken by
/// `parts` over a centered 6 px quarter-tone dotted track.
pub(crate) fn meter(id: &str, parts: &[(f32, Hsla)], filled: f32, height: Option<Pixels>, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (height, dot_color) = (height.unwrap_or(tokens.size.meter), tokens.text.two);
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
		.when(filled < 1., |bar| bar.child(track))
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
