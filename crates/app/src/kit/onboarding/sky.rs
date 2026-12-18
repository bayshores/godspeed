//! Animated constellation sky backdrop and breathing waiting dot for first-run Onboarding.

use std::time::Duration;

use gpui_kit::prelude::*;
use gpui_kit::{Animation, AnimationExt as _, AnyElement, App, Bounds, PathBuilder, Window, canvas, div, fill, point, px, size};

use crate::look::ActiveLook as _;
use crate::look::moves::Curve;
use crate::motion;
use crate::pages::onboarding::OnboardingStep;

pub(super) const OB_EASE_OUT: Curve = Curve::Bezier(0.2, 0., 0., 1.);
const OB_FIRST_DOT_MS: u64 = 600;
const OB_DOT_POP_MS: f32 = 250.;
const OB_LINK_DRAW_MS: f32 = 350.;
const OB_DIM_START_MS: f32 = 2000.;
const OB_DIM_DUR_MS: f32 = 500.;
const OB_INTRO_END_MS: f32 = OB_DIM_START_MS + OB_DIM_DUR_MS;
const OB_PULSE_MS: u64 = 1600;

/// 20 topic star coordinates `(x, y, side)` in the `1440×900` onboarding sky.
const OB_DOTS: [(f32, f32, f32); 20] = [
	(150., 820., 8.),
	(260., 700., 5.5),
	(200., 600., 5.5),
	(380., 640., 8.),
	(330., 520., 5.5),
	(470., 560., 5.5),
	(520., 440., 8.),
	(420., 400., 5.5),
	(620., 470., 5.5),
	(600., 330., 8.),
	(760., 380., 5.5),
	(700., 250., 5.5),
	(880., 300., 8.),
	(820., 520., 5.5),
	(960., 420., 5.5),
	(1080., 300., 8.),
	(1020., 560., 5.5),
	(1200., 400., 5.5),
	(1160., 220., 8.),
	(1300., 520., 5.5),
];

/// 26 connecting edges between `OB_DOTS`.
const OB_LINKS: [(usize, usize); 26] = [
	(0, 1), (2, 1), (1, 3), (2, 4), (4, 3), (3, 5), (4, 7), (5, 6), (7, 6),
	(6, 8), (7, 9), (8, 10), (9, 10), (9, 11), (10, 12), (11, 12), (8, 13),
	(13, 14), (12, 14), (14, 15), (14, 16), (15, 17), (15, 18), (17, 19),
	(16, 19), (18, 17),
];

/// When a dot pops up in ms: left to right up to `x=740`, then faster outward.
fn ob_dot_delay_ms(x: f32) -> u64 {
	if x <= 740. {
		(600. + 700. * ((x - 130.) / (740. - 130.)).max(0.)).round() as u64
	} else {
		(1300. + 400. * ((x - 740.) / (1300. - 740.)).min(1.)).round() as u64
	}
}

/// When a link starts drawing in ms (`150 ms` after its later endpoint dot).
fn ob_link_delay_ms(ax: f32, bx: f32) -> u64 {
	ob_dot_delay_ms(ax).max(ob_dot_delay_ms(bx)) + 150
}

/// Overall constellation sky opacity: fades from `1.0 -> 0.12` after `2.0 s` on `Intro`, stays at
/// `0.12` on `Teacher`/`Space`, and brightens to `0.20` on `Done` (instant under reduced motion).
fn ob_sky_opacity(step: OnboardingStep, elapsed_ms: f32, reduced: bool) -> f32 {
	match step {
		OnboardingStep::Intro => {
			if reduced || elapsed_ms >= OB_INTRO_END_MS {
				return 0.12;
			}
			if elapsed_ms <= OB_DIM_START_MS {
				return 1.0;
			}
			let t = motion::easing(OB_EASE_OUT).sample(((elapsed_ms - OB_DIM_START_MS) / OB_DIM_DUR_MS).clamp(0., 1.));
			1.0 - 0.88 * t
		}
		OnboardingStep::Teacher | OnboardingStep::Space => 0.12,
		OnboardingStep::Done => 0.20,
	}
}

/// Pop scale & opacity (`0..=1`) for one dot at `elapsed_ms`.
fn ob_dot_pop(step: OnboardingStep, elapsed_ms: f32, delay_ms: u64, reduced: bool) -> f32 {
	if reduced || step != OnboardingStep::Intro {
		return 1.0;
	}
	let active = elapsed_ms - delay_ms as f32;
	if active <= 0. {
		return 0.0;
	}
	if active >= OB_DOT_POP_MS {
		return 1.0;
	}
	motion::easing(OB_EASE_OUT).sample((active / OB_DOT_POP_MS).clamp(0., 1.))
}

/// Line draw fraction (`0..=1`) for one link at `elapsed_ms`.
fn ob_link_draw(step: OnboardingStep, elapsed_ms: f32, delay_ms: u64, reduced: bool) -> f32 {
	if reduced || step != OnboardingStep::Intro {
		return 1.0;
	}
	let active = elapsed_ms - delay_ms as f32;
	if active <= 0. {
		return 0.0;
	}
	if active >= OB_LINK_DRAW_MS {
		return 1.0;
	}
	motion::easing(OB_EASE_OUT).sample((active / OB_LINK_DRAW_MS).clamp(0., 1.))
}

/// Breathing opacity (`1.0 <-> 0.35`, `1.6 s`) for the waiting status dot.
fn ob_pulse_opacity(phase: f32, reduced: bool) -> f32 {
	if reduced {
		return 1.0;
	}
	let wave = (1. + (std::f32::consts::TAU * phase).cos()) * 0.5;
	0.35 + 0.65 * wave
}

#[derive(Clone, Copy)]
struct SkyClock {
	began: std::time::Instant,
	ticking: bool,
}

/// Paints the full-bleed `1440×900` constellation sky behind Onboarding.
pub(super) fn constellation_sky(step: OnboardingStep, window: &mut Window, cx: &mut App) -> AnyElement {
	let now = cx.background_executor().now();
	let reduced = cx.reduce_motion();
	let clock = window.use_keyed_state("onboarding:sky-began", cx, |_, _| SkyClock { began: now, ticking: false });
	let SkyClock { began, ticking } = *clock.read(cx);
	let elapsed_ms = now.saturating_duration_since(began).as_secs_f32() * 1000.;
	if step == OnboardingStep::Intro && !reduced && elapsed_ms < OB_INTRO_END_MS && !ticking {
		clock.update(cx, |c, _| c.ticking = true);
		let wait_ms = if elapsed_ms < OB_FIRST_DOT_MS as f32 {
			(OB_FIRST_DOT_MS as f32 - elapsed_ms).ceil() as u64
		} else {
			16
		};
		let clock_done = clock.clone();
		window
			.spawn(cx, async move |cx| {
				cx.background_executor().timer(Duration::from_millis(wait_ms.max(1))).await;
				let _ = cx.update(|window, cx| {
					clock_done.update(cx, |c, _| c.ticking = false);
					window.refresh();
				});
			})
			.detach();
	}
	let tokens = &cx.look().tokens;
	let dot_color = tokens.text.two;
	let link_color = tokens.text.max;
	let sky_alpha = ob_sky_opacity(step, elapsed_ms, reduced);
	canvas(
		|_, _, _| {},
		move |bounds, (), window, _| {
			let w = f32::from(bounds.size.width);
			let h = f32::from(bounds.size.height);
			if w <= 0. || h <= 0. || sky_alpha <= 0.005 {
				return;
			}
			let scale = (w / 1440.).max(h / 900.);
			let ox = (w - 1440. * scale) * 0.5;
			let oy = (h - 900. * scale) * 0.5;
			let map = |x: f32, y: f32| bounds.origin + point(px(ox + x * scale), px(oy + y * scale));

			for &(a, b) in &OB_LINKS {
				let (ax, ay, _) = OB_DOTS[a];
				let (bx, by, _) = OB_DOTS[b];
				let draw = ob_link_draw(step, elapsed_ms, ob_link_delay_ms(ax, bx), reduced);
				if draw <= 0.005 {
					continue;
				}
				let p0 = map(ax, ay);
				let p1 = map(ax + (bx - ax) * draw, ay + (by - ay) * draw);
				let mut path = PathBuilder::stroke(px(1.2));
				path.move_to(p0);
				path.line_to(p1);
				if let Ok(built) = path.build() {
					window.paint_path(built, link_color.opacity(0.35 * sky_alpha));
				}
			}

			for &(x, y, side) in &OB_DOTS {
				let pop = ob_dot_pop(step, elapsed_ms, ob_dot_delay_ms(x), reduced);
				if pop <= 0.005 {
					continue;
				}
				let s = (side * scale * pop).max(1.);
				let c = map(x, y);
				let rect = Bounds::new(c - point(px(s * 0.5), px(s * 0.5)), size(px(s), px(s)));
				window.paint_quad(fill(rect, dot_color.opacity(pop * sky_alpha)));
			}
		},
	)
	.absolute()
	.inset_0()
	.into_any_element()
}

/// `1.6 s` breathing waiting dot (static under reduced motion).
pub(super) fn breathing_dot(cx: &App) -> AnyElement {
	let color = cx.look().tokens.text.one;
	let dot = div().size(px(8.)).flex_none().bg(color);
	if cx.reduce_motion() {
		return dot.into_any_element();
	}
	dot.with_animation("onboarding:pulse", Animation::new(Duration::from_millis(OB_PULSE_MS)).repeat_synced(), move |el, delta| {
		el.opacity(ob_pulse_opacity(delta, false))
	})
	.into_any_element()
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn onboarding_constellation_timings_and_reduced_motion_behave_as_specified() {
		// Leftmost dots pop near 600 ms, rightmost near 1700 ms; links trail by 150 ms.
		let first = ob_dot_delay_ms(OB_DOTS[0].0);
		let last = ob_dot_delay_ms(OB_DOTS[19].0);
		assert!((600..650).contains(&first), "first dot delay was {first}");
		assert_eq!(last, 1700);
		assert_eq!(ob_link_delay_ms(OB_DOTS[0].0, OB_DOTS[1].0), ob_dot_delay_ms(OB_DOTS[1].0) + 150);

		// Sky dims from 1.0 to 0.12 between 2.0 s and 2.5 s on Intro, 0.20 on Done.
		assert_eq!(ob_sky_opacity(OnboardingStep::Intro, 500., false), 1.0);
		assert_eq!(ob_sky_opacity(OnboardingStep::Intro, 2000., false), 1.0);
		let mid_dim = ob_sky_opacity(OnboardingStep::Intro, 2250., false);
		assert!(mid_dim > 0.12 && mid_dim < 0.7, "expected mid-dim opacity, got {mid_dim}");
		assert!((ob_sky_opacity(OnboardingStep::Intro, 2500., false) - 0.12).abs() < 1e-4);
		assert_eq!(ob_sky_opacity(OnboardingStep::Teacher, 0., false), 0.12);
		assert_eq!(ob_sky_opacity(OnboardingStep::Done, 0., false), 0.20);

		// Breathing dot oscillates between 0.35 and 1.0, and holds steady at 1.0 under reduced motion.
		assert!((ob_pulse_opacity(0.0, false) - 1.0).abs() < 1e-4);
		assert!((ob_pulse_opacity(0.5, false) - 0.35).abs() < 1e-4);
		assert_eq!(ob_pulse_opacity(0.5, true), 1.0);

		// Reduced motion shows settled final state immediately at 0 ms.
		assert_eq!(ob_sky_opacity(OnboardingStep::Intro, 0., true), 0.12);
		assert_eq!(ob_dot_pop(OnboardingStep::Intro, 0., last, true), 1.0);
		assert_eq!(ob_link_draw(OnboardingStep::Intro, 0., 1850, true), 1.0);
	}

	#[cfg(target_os = "macos")]
	#[test]
	fn onboarding_constellation_sky_renders_in_headless_window_and_respects_reduced_motion() {
		use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
		use gpui_kit::{AppContext as _, size};

		use crate::frame::Frame;
		use crate::headless;
		use crate::kit::reg;
		use crate::pages::Place;
		use crate::records::feed::Snapshot;

		let mut cx = headless::context();
		let now = cx.background_executor.now();
		let (window, frame) = headless::open(&mut cx, size(px(1500.), px(900.)), |window, cx| {
			cx.new(|cx| {
				let mut frame = Frame::fixed(Snapshot::waiting(now), window, cx);
				frame.open_at(Place::NewSpace, cx);
				frame
			})
		});
		cx.update_window(window, |_, window, cx| frame.update(cx, |f, cx| f.open_onboarding_fixture(window, cx))).unwrap();
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		// Advance into the bright constellation peak (1.8 s, before the 2.0 s ob-dim settle).
		cx.background_executor.advance_clock(Duration::from_millis(1800));
		cx.run_until_parked();
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		let intro_id = reg("onboarding:intro");
		let has_intro = cx.update_window(window, |_, window, _| window.elements().into_iter().any(|el| el.path().last() == Some(&intro_id))).unwrap();
		assert!(has_intro, "Onboarding intro card should mount over the constellation sky");
		let pic = headless::picture(&mut cx, window, "p4-onboarding-constellation-1500");
		// Constellation arcs from bottom-left (150, 820) to top-right (1160, 220).
		let sky_ink = headless::ink_in(&pic, Bounds::new(point(px(100.), px(500.)), size(px(340.), px(360.))));
		assert!(sky_ink > 20, "Onboarding constellation sky should paint stars and links (got {sky_ink} ink pixels)");
		// Under reduced motion, the sky renders settled immediately without extra animation frames.
		cx.update(|cx| cx.set_reduce_motion(true));
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		let still_has_intro = cx.update_window(window, |_, window, _| window.elements().into_iter().any(|el| el.path().last() == Some(&intro_id))).unwrap();
		assert!(still_has_intro);
	}
}
