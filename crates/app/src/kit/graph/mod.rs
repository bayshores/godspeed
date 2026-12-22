//! Native GPUI Knowledge Graph kit: constellation canvas, foot bar, Topic & Fact panels, the All
//! facts sheet, the question before facts are deleted, and the fact's strength mark.

pub(crate) mod all_facts;
pub(crate) mod bar;
pub(crate) mod canvas;
mod canvas_paint;
mod delete_ask;
mod foot_slots;
mod labels;
pub(crate) use labels::LabelCache;
mod panel_cache;
mod panel_links;
pub(crate) mod panels;
pub(crate) mod reveal;
pub(crate) mod space_names;

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, BorderStyle, Bounds, Corners, Edges, Hsla, PathBuilder, Pixels, Point, Window, canvas, div, fill, point, px, quad, size};
use gs_core::study::progress::{TopicStatus, ramp_step};

use crate::derive::graph_layout::StarTone;
use crate::kit::outline_text::fill_path;
use crate::look::ActiveLook as _;
use crate::look::derive_theme::ensure_contrast;
use crate::look::quiet::{MARKS_FLOOR, WORDS_FLOOR};
use crate::look::tokens::TextTiers;
use crate::records::graph::{GraphFactRecord, GraphTopicRecord};
use crate::records::space_study::Outcome;

/// Page prefix for every `ctl:` and `reg:` test id on the Graph page.
pub(crate) const PAGE: &str = "graph";

/// The quiet colors of a topic's status square, each lifted a hair over the marks' floor on the
/// page at its lightest and on a panel, worked out once for all the squares of a frame.
struct TopicInks {
	ramp: [Hsla; 5],
	untested: Hsla,
}

impl TopicInks {
	fn new(cx: &App) -> TopicInks {
		let tokens = &cx.look().tokens;
		let lift = |ink: Hsla| ensure_contrast(ink, &[tokens.page(), tokens.panel()], MARKS_FLOOR + 0.01, tokens.page());
		TopicInks { ramp: tokens.status.ramp.map(lift), untested: lift(tokens.text.three) }
	}

	fn of(&self, status: TopicStatus, rate: Option<f64>) -> Hsla {
		let strength = ramp_step(rate).filter(|_| status != TopicStatus::Untested);
		strength.map_or(self.untested, |step| self.ramp[step.min(4)])
	}
}

/// Quiet color for a star in the far constellation view.
pub(crate) fn star_hsla(tone: StarTone, cx: &App) -> Hsla {
	let tokens = &cx.look().tokens;
	match tone {
		StarTone::Ramp(step) => tokens.status.ramp[step.min(4)],
		StarTone::Studied => tokens.text.three,
		StarTone::NotStudied => tokens.text.four.opacity(0.8),
	}
}

/// The colors of a fact's mark, each lifted a hair over the words' floor on the page at its
/// lightest and on a panel, worked out once for all the marks of a frame.
#[derive(Clone, Copy)]
pub(crate) struct MoonInks {
	right: Hsla,
	hinted: Hsla,
	wrong: Hsla,
	dont_know: Hsla,
	in_lessons: Hsla,
	unstudied: Hsla,
	unlit: Hsla,
	/// The disc's inside, a shade, not a line that must read.
	dark: Hsla,
}

impl MoonInks {
	pub(crate) fn new(cx: &App) -> MoonInks {
		let tokens = &cx.look().tokens;
		MoonInks::on(&tokens.text, &tokens.status.ramp, tokens.page(), tokens.panel())
	}

	/// The inks for the words `text` and the strength colors `ramp`, over `page` and a `panel` on it.
	fn on(text: &TextTiers, ramp: &[Hsla; 5], page: Hsla, panel: Hsla) -> MoonInks {
		let lift = |ink: Hsla| ensure_contrast(ink, &[page, panel], WORDS_FLOOR + 0.01, page);
		MoonInks {
			right: lift(text.one),
			hinted: lift(ramp[2]),
			wrong: lift(ramp[0]),
			dont_know: lift(text.three),
			in_lessons: lift(text.three),
			unstudied: lift(text.four.opacity(0.75)),
			unlit: lift(text.three.opacity(0.65)),
			dark: text.four.opacity(0.18),
		}
	}

	/// The color of a latest answer `outcome`, which the mark is lit in.
	fn lit(&self, outcome: Outcome) -> Hsla {
		match outcome {
			Outcome::Right => self.right,
			Outcome::Hinted => self.hinted,
			Outcome::Wrong => self.wrong,
			Outcome::DontKnow => self.dont_know,
		}
	}
}

/// Paints `fact`'s strength mark, a disc `diameter` across at `center`: each of its last four
/// answers that was right lights a quarter of it from the right, in the color of its latest
/// answer. A fact never asked is a ring, with a dot in it once its lessons hold it; one asked but
/// never right is a ring in its latest answer's color.
pub(crate) fn paint_moon(fact: &GraphFactRecord, center: Point<Pixels>, diameter: f32, alpha: f32, inks: &MoonInks, window: &mut Window) {
	let r = diameter / 2.;
	let disc = Bounds::new(center - point(px(r), px(r)), size(px(diameter), px(diameter)));
	let ring = (diameter / 24.).max(1.);
	let asked = fact.latest.is_some();
	let lit = fact.latest.map_or(inks.unlit, |o| inks.lit(o)).opacity(alpha);
	let rim = match (asked, fact.moon_phase) {
		(false, _) if fact.in_lessons => inks.in_lessons,
		(false, _) => inks.unstudied,
		(true, 0) => lit,
		(true, _) => inks.unlit,
	}
	.opacity(alpha);
	window.paint_quad(quad(disc, Corners::all(px(r)), inks.dark.opacity(alpha), Edges::all(px(ring)), rim, BorderStyle::Solid));
	#[cfg(all(test, target_os = "macos"))]
	if alpha >= 1. {
		crate::kit::marks::note("fact", disc, rim, window);
	}
	match (asked, fact.moon_phase.min(4)) {
		(false, _) if fact.in_lessons => {
			let dot = diameter / 9.;
			window.paint_quad(fill(Bounds::new(center - point(px(dot / 2.), px(dot / 2.)), size(px(dot), px(dot))), rim).corner_radii(Corners::all(px(dot / 2.))));
		}
		(false, _) | (true, 0) => {}
		(true, 4) => window.paint_quad(fill(disc, lit).corner_radii(Corners::all(px(r)))),
		(true, phase) => {
			// The right half's arc, then back up the terminator: a half ellipse as wide as the
			// unlit share leaves, bulging right under half lit and left past it.
			let bulge = r * (1. - f32::from(phase) / 2.);
			let (top, bottom) = (center - point(px(0.), px(r)), center + point(px(0.), px(r)));
			let mut path = PathBuilder::fill();
			path.move_to(top);
			path.arc_to(point(px(r), px(r)), px(0.), false, true, bottom);
			if bulge.abs() < 0.01 {
				path.line_to(top);
			} else {
				path.arc_to(point(px(bulge.abs()), px(r)), px(0.), false, bulge < 0., top);
			}
			path.close();
			fill_path(window, path, lit, "graph moon");
		}
	}
}

/// A fact's strength mark as an element `diameter` points across, in `inks` worked out once for
/// every mark its view draws.
pub(crate) fn moon_element(fact: &GraphFactRecord, diameter: f32, inks: MoonInks) -> AnyElement {
	let fact = fact.clone();
	div()
		.flex_none()
		.size(px(diameter))
		.child(
			canvas(
				|_, _, _| {},
				move |bounds, (), window, _| {
					let center = point(bounds.origin.x + bounds.size.width / 2., bounds.origin.y + bounds.size.height / 2.);
					paint_moon(&fact, center, diameter, 1.0, &inks, window);
				},
			)
			.size_full(),
		)
		.into_any_element()
}

/// Small colored topic status square used in topic link chips and tabs.
fn topic_mark(topic: &GraphTopicRecord, inks: &TopicInks, cx: &App) -> AnyElement {
	crate::kit::marks::color_square(inks.of(topic.status, topic.rate), cx).into_any_element()
}

#[cfg(test)]
mod tests {
	use gs_core::records::settings_look::DARKNESS_LEAST;

	use super::MoonInks;
	use crate::look::derive_theme::contrast_ratio;
	use crate::look::ground::{Backdrop, Ground, panel};
	use crate::look::quiet::{WORDS_FLOOR, tokens, words_on};
	use crate::look::tint::{seen, space_color};

	/// Every line of a fact's mark keeps the words' floor on the fog at its lightest (the least
	/// darkness) in each space's color, on the page and on a panel.
	#[test]
	fn the_marks_lines_keep_the_floor_on_the_lightest_fog() {
		let rgb = |color: gpui_kit::Hsla| {
			let c = color.to_rgb();
			[f64::from(c.r), f64::from(c.g), f64::from(c.b)]
		};
		let ramp = tokens().status.ramp;
		for index in 0..8 {
			let color = space_color(Some(index));
			let page = Ground::of(&Backdrop::Fog(color), DARKNESS_LEAST as f32).page();
			let inks = MoonInks::on(&words_on(color, page), &ramp, page, panel(page));
			let lines = [inks.right, inks.hinted, inks.wrong, inks.dont_know, inks.in_lessons, inks.unstudied, inks.unlit];
			for under in [page, panel(page)] {
				for (at, ink) in lines.iter().enumerate() {
					let ratio = contrast_ratio(rgb(seen(*ink, under)), rgb(under));
					assert!(ratio >= WORDS_FLOOR, "space color {index}, line {at}: {ratio:.2} under {WORDS_FLOOR}");
				}
			}
		}
	}

	/// Five marks in a row on black, phases 0 to 4, each latest answer right, 80 points across
	/// with their middles 100 points apart from (60, 60).
	#[cfg(target_os = "macos")]
	struct Phases;

	#[cfg(target_os = "macos")]
	impl gpui_kit::Render for Phases {
		fn render(&mut self, _: &mut gpui_kit::Window, cx: &mut gpui_kit::Context<Self>) -> impl gpui_kit::IntoElement {
			use gpui_kit::prelude::*;
			let inks = MoonInks::new(cx);
			let fact = |phase: u8| crate::records::graph::GraphFactRecord {
				id: format!("f_{phase}").into(),
				name: "Fact".into(),
				statement: "Holds.".into(),
				topic_id: None,
				born: None,
				in_lessons: true,
				answers: Vec::new(),
				right: usize::from(phase),
				hinted: 0,
				partial: 0,
				answered: 4,
				rate: None,
				latest: Some(crate::records::space_study::Outcome::Right),
				moon_phase: phase,
			};
			gpui_kit::div()
				.size_full()
				.bg(gpui_kit::black())
				.p(gpui_kit::px(20.))
				.flex()
				.gap(gpui_kit::px(20.))
				.children((0..=4).map(|phase| super::moon_element(&fact(phase), 80., inks)))
		}
	}

	/// Each right answer of the last four lights a quarter of the mark, from the right.
	#[cfg(target_os = "macos")]
	#[test]
	fn each_right_answer_lights_a_quarter_from_the_right() {
		use gpui_kit::AppContext as _;
		use gpui_kit::test::TestWindowExt as _;
		let rgb = |color: gpui_kit::Hsla| {
			let c = color.to_rgb();
			[c.r * 255., c.g * 255., c.b * 255.]
		};
		let mut cx = crate::headless::context();
		let (window, _) = crate::headless::open(&mut cx, gpui_kit::size(gpui_kit::px(520.), gpui_kit::px(120.)), |_, cx| cx.new(|_| Phases));
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		let inks = cx.update(|cx| MoonInks::new(cx));
		let picture = crate::headless::picture(&mut cx, window, "moon-phases");
		// The colors as drawn: the disc's shade on black, and the light and the rim over it.
		let black = gpui_kit::black();
		let shade = seen(inks.dark, black);
		let lit = rgb(seen(inks.lit(crate::records::space_study::Outcome::Right), shade));
		let others = [rgb(black), rgb(shade), rgb(seen(inks.unlit, shade)), rgb(seen(inks.unlit, black))];
		let is_lit = |pixel: [u8; 4]| {
			let away = |c: [f32; 3]| (0..3).map(|i| (f32::from(pixel[i]) - c[i]).powi(2)).sum::<f32>();
			others.iter().all(|other| away(lit) < away(*other))
		};
		let scale = picture.scale;
		for phase in 0..=4u8 {
			let (mid_x, mid_y) = ((60. + 100. * f32::from(phase)) * scale, 60. * scale);
			// With no right answer the rim takes the answer's color, so that mark is counted inside
			// its rim; the others up to their soft outer edge.
			let reach = if phase == 0 { (40. - 80. / 24. - 1.) * scale } else { 40. * scale - 1.5 };
			let (mut inside, mut right, mut lit_all, mut lit_right) = (0_u32, 0_u32, 0_u32, 0_u32);
			for y in (mid_y - reach) as u32..=(mid_y + reach) as u32 {
				for x in (mid_x - reach) as u32..=(mid_x + reach) as u32 {
					let (dx, dy) = (x as f32 + 0.5 - mid_x, y as f32 + 0.5 - mid_y);
					if dx.hypot(dy) > reach {
						continue;
					}
					inside += 1;
					right += u32::from(dx > 0.);
					if is_lit(picture.image.get_pixel(x, y).0) {
						lit_all += 1;
						lit_right += u32::from(dx > 0.);
					}
				}
			}
			let share = lit_all as f32 / inside as f32;
			assert!((share - f32::from(phase) / 4.).abs() < 0.03, "phase {phase} lights {share:.3} of the mark");
			// Up to half lit, all the light is on the right; past half, the right is all lit.
			let (part, of) = if phase <= 2 { (lit_right, lit_all) } else { (lit_right, right) };
			if phase > 0 {
				assert!(part as f32 / of as f32 > 0.97, "phase {phase} is not lit from the right: {part} of {of}");
			}
		}
	}
}
