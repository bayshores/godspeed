//! Progress bar and segment meter: square 14 px segments laid end to end, then a centered 6 px quiet
//! track for what is left, gliding width over 420 ms ease-out.

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Hsla, Pixels, Window, div, px, relative};
use gs_core::study::progress::TopicStatus;

use super::pixel;
use crate::look::ActiveLook as _;
use crate::motion::moment::Moment;
use crate::motion::{self, Travel};

/// The space between two segments.
const APART: f32 = 2.;
/// With more segments than this they touch: the spaces between them would take the bar's room.
const MOST_APART: usize = 60;
/// Height of the centered quiet track after the 14 px segments.
const TRACK_H: f32 = 6.;

/// A topic's status on a meter in the ramp's colors, by the status's rate: strong 0.9, shaky 0.7,
/// weak 0.3, and untested in the quietest ink.
pub(crate) fn status_color(status: TopicStatus, cx: &App) -> Hsla {
	let tokens = &cx.look().tokens;
	match status {
		TopicStatus::Strong => tokens.status.ramp[4],
		TopicStatus::Shaky => tokens.status.ramp[3],
		TopicStatus::Weak => tokens.status.ramp[0],
		TopicStatus::Untested => tokens.text.three,
	}
}

/// A topic meter's parts, as `meter` takes them: the tested topics in their status colors, and the
/// share of the bar they fill. Untested topics are left as the dotted track, so a space nobody has
/// tested reads as empty, not full.
pub(crate) fn tested_parts(topics: impl IntoIterator<Item = (TopicStatus, f32)>, cx: &App) -> (Vec<(f32, Hsla)>, f32) {
	let (mut parts, mut total) = (Vec::new(), 0.);
	for (status, weight) in topics {
		total += weight;
		if status != TopicStatus::Untested {
			parts.push((weight, status_color(status, cx)));
		}
	}
	let tested: f32 = parts.iter().map(|(weight, _)| weight).sum();
	(parts, if total > 0. { tested / total } else { 0. })
}

/// A square 14 px meter named `id`, as wide as its parent gives it, with `filled` of it taken by
/// `parts` and a centered 6 px quiet track over the rest.
pub(crate) fn meter(id: &str, parts: &[(f32, Hsla)], filled: f32, height: Option<Pixels>, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (height, dot_color) = (height.unwrap_or(tokens.size.meter), tokens.text.two);
	let moves = cx.look().moves.meter;
	let total: f32 = parts.iter().map(|(weight, _)| weight).sum::<f32>().max(f32::MIN_POSITIVE);
	let key = ElementId::Name(format!("meter:{id}").into());
	let shown = Moment::first_drawn(key.clone(), window, cx);
	let shares: Vec<f32> = window.with_element_namespace(key, |window| {
		parts
			.iter()
			.enumerate()
			.map(|(at, (weight, _))| {
				let share = motion::to(at, weight / total * filled, moves.glide, Travel::Place, window, cx);
				share * shown.at(moves.first, moves.apart * u32::try_from(at).unwrap_or(0), Travel::Place, window, cx)
			})
			.collect()
	});
	let drawn: f32 = shares.iter().sum();
	let segments = shares.iter().zip(parts).map(|(share, (_, color))| {
		// The spaces between the segments come out of the row's own width, so its end tells the share
		// that is filled, however many segments it holds.
		let mut part = div().h_full().flex_1().bg(*color);
		part.style().flex_grow = Some(share / drawn.max(f32::MIN_POSITIVE));
		#[cfg(all(test, target_os = "macos"))]
		let part = super::marks::noted(part, "meter", *color);
		part
	});
	let apart = if parts.is_empty() || parts.len() > MOST_APART { 0. } else { APART };
	let track_top = ((f32::from(height) - TRACK_H) * 0.5).max(0.);
	let track = div().absolute().left(relative(drawn)).ml(px(apart)).right_0().top(px(track_top)).h(px(TRACK_H)).child(pixel::quarter_tone_track(dot_color));
	div()
		.relative()
		.w_full()
		.h(height)
		.overflow_hidden()
		.when(filled < 1., |bar| bar.child(track))
		.child(div().relative().h_full().w(relative(drawn)).flex().gap(px(apart)).children(segments))
		.into_any_element()
}

#[cfg(test)]
mod tests {
	use std::time::Duration;

	use crate::look::quiet;

	#[test]
	#[cfg(target_os = "macos")]
	fn a_topic_meter_fills_only_its_tested_share() {
		use gs_core::study::progress::TopicStatus;

		use super::tested_parts;
		use crate::headless;

		let mut cx = headless::context();
		cx.update(|cx| {
			let (parts, filled) = tested_parts([(TopicStatus::Strong, 2.), (TopicStatus::Weak, 1.), (TopicStatus::Untested, 5.)], cx);
			assert_eq!((parts.len(), filled), (2, 3. / 8.));
			let (parts, filled) = tested_parts([(TopicStatus::Untested, 47.)], cx);
			assert_eq!((parts.len(), filled), (0, 0.), "a space nobody has tested reads as empty");
		});
	}

	#[test]
	fn quiets_meter_fills_and_glides_in_420_ms_with_20_ms_stagger() {
		let moves = quiet::moves().meter;
		assert_eq!((moves.first.length, moves.apart, moves.glide.length), (Duration::from_millis(420), Duration::from_millis(20), Duration::from_millis(420)));
	}
}
