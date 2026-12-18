//! First-run Onboarding (`intro -> 1 Your teacher -> 2 Add your first space -> You're all set`):
//! animated constellation sky backdrop (dot pop, link draw, dim to `0.12`), `360 ms` rise-in on
//! step transitions, `1.6 s` breathing status dot while waiting, centered sheet cards, Literata
//! Light titles, and numbered step badges.

use std::rc::Rc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, Animation, AnimationExt as _, AnyElement, App, Bounds, ElementId, Entity, PathBuilder, SharedString, TestSupportExt as _, Window, canvas, div, fill, point, px, size};

use super::agent_card::{draw_agent_card, draw_agent_compact};
use super::field::field;
use super::files_in::{DropSpec, drop_zone};
use super::keys::{self, Key, KeyKind};
use super::popup;
use super::sheet::sheet;
use super::title_strip;
use super::words::{Role, Words};
use super::{ctl, reg, reg_fills};
use crate::frame::window::MAC_TITLE_STRIP;
use crate::look::ActiveLook as _;
use crate::look::moves::{Curve, Move};
use crate::motion::{self, Travel};
use crate::motion::moment::Moment;
use crate::pages::onboarding::{OnboardingPage, OnboardingStep, picked_summary};

const PAGE: &str = "onboarding";
const SPACE_HELP_POPUP: &str = "onboarding-space-help";
const OB_EASE_OUT: Curve = Curve::Bezier(0.2, 0., 0., 1.);
/// Constellation sky intro timing milestones.
const OB_FIRST_DOT_MS: u64 = 600;
const OB_DOT_POP_MS: f32 = 250.;
const OB_LINK_DRAW_MS: f32 = 350.;
const OB_DIM_START_MS: f32 = 2000.;
const OB_DIM_DUR_MS: f32 = 500.;
const OB_INTRO_END_MS: f32 = OB_DIM_START_MS + OB_DIM_DUR_MS;
const OB_STEP_MS: u64 = 360;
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
pub(crate) fn ob_dot_delay_ms(x: f32) -> u64 {
	if x <= 740. {
		(600. + 700. * ((x - 130.) / (740. - 130.)).max(0.)).round() as u64
	} else {
		(1300. + 400. * ((x - 740.) / (1300. - 740.)).min(1.)).round() as u64
	}
}

/// When a link starts drawing in ms (`150 ms` after its later endpoint dot).
pub(crate) fn ob_link_delay_ms(ax: f32, bx: f32) -> u64 {
	ob_dot_delay_ms(ax).max(ob_dot_delay_ms(bx)) + 150
}

/// Overall constellation sky opacity: fades from `1.0 -> 0.12` after `2.0 s` on `Intro`, stays at
/// `0.12` on `Teacher`/`Space`, and brightens to `0.20` on `Done` (instant under reduced motion).
pub(crate) fn ob_sky_opacity(step: OnboardingStep, elapsed_ms: f32, reduced: bool) -> f32 {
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
pub(crate) fn ob_dot_pop(step: OnboardingStep, elapsed_ms: f32, delay_ms: u64, reduced: bool) -> f32 {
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
pub(crate) fn ob_link_draw(step: OnboardingStep, elapsed_ms: f32, delay_ms: u64, reduced: bool) -> f32 {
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
pub(crate) fn ob_pulse_opacity(phase: f32, reduced: bool) -> f32 {
	if reduced {
		return 1.0;
	}
	let wave = (1. + (std::f32::consts::TAU * phase).cos()) * 0.5;
	0.35 + 0.65 * wave
}

#[derive(Clone, Copy)]
struct StepMotion {
	last_step: OnboardingStep,
	changed: Option<Moment>,
}

#[derive(Clone, Copy)]
struct SkyClock {
	began: std::time::Instant,
	ticking: bool,
}

/// Paints the full-bleed `1440×900` constellation sky behind Onboarding.
fn constellation_sky(step: OnboardingStep, window: &mut Window, cx: &mut App) -> AnyElement {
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
fn breathing_dot(cx: &App) -> AnyElement {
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

/// Draws the full-window first-run Onboarding flow.
pub(crate) fn draw(page: &Entity<OnboardingPage>, teacher: &SharedString, window: &mut Window, cx: &mut App) -> AnyElement {
	let (step, scroll, ready, waiting) = {
		let s = page.read(cx);
		let checking = s.agent_setup.read(cx).health.as_ref().is_some_and(|h| h.checking);
		(s.step, s.scroll.clone(), s.is_agent_ready(cx), s.busy || checking)
	};
	let step_state = window.use_keyed_state("onboarding:step-motion", cx, |_, _| StepMotion { last_step: step, changed: None });
	if step_state.read(cx).last_step != step {
		let now_moment = Moment::now(cx);
		step_state.update(cx, |st, _| {
			st.last_step = step;
			st.changed = Some(now_moment);
		});
	}
	let (step_opacity, step_offset_y) = match step_state.read(cx).changed {
		Some(moment) => {
			let mv = Move::ms(OB_STEP_MS, OB_EASE_OUT);
			let op = moment.at(mv, Duration::ZERO, Travel::Tone, window, cx);
			let pl = moment.at(mv, Duration::ZERO, Travel::Place, window, cx);
			(op, px(12. * (1. - pl)))
		}
		None => (1., px(0.)),
	};

	let body = match step {
		OnboardingStep::Intro => draw_intro(page, cx),
		OnboardingStep::Teacher => draw_teacher_step(page, ready, waiting, window, cx),
		OnboardingStep::Space => draw_space_step(page, waiting, window, cx),
		OnboardingStep::Done => draw_done_step(page, teacher, ready, waiting, window, cx),
	};
	let animated_body = div().w_full().flex().justify_center().relative().top(step_offset_y).opacity(step_opacity).child(body);
	let sky = constellation_sky(step, window, cx);
	// Where the system draws no title bar of its own, keep a drag strip at the window's top and
	// scroll the content below it so no control sits under the strip.
	let needs_strip = !crate::frame::window::has_server_titlebar(window);
	let strip_h = if needs_strip { px(MAC_TITLE_STRIP) } else { px(0.) };
	let top_pad = if needs_strip { px(44. - MAC_TITLE_STRIP) } else { px(24.) };
	let title_strip = needs_strip.then(|| title_strip::strip(strip_h, false));
	let page_bg = cx.look().tokens.surface.page;
	let key_page = page.clone();

	div()
		.id(reg_fills("onboarding:root", "fills the window during first-run onboarding"))
		.relative()
		.size_full()
		.bg(page_bg)
		.overflow_hidden()
		.on_key_down(move |event, window, cx| {
			if event.keystroke.key == "enter" && !window.context_stack().iter().any(|c| c.contains("Input")) {
				key_page.update(cx, |p, cx| p.handle_enter(window, cx));
			}
		})
		.child(sky)
		.child(
			v_flex()
				.id(reg_fills("onboarding:scroll", "scrolls onboarding content over the constellation sky"))
				.absolute()
				.top(strip_h)
				.left_0()
				.right_0()
				.bottom_0()
				.overflow_y_scroll()
				.track_scroll(&scroll)
				.pt(top_pad)
				.pb(px(36.))
				.px(px(24.))
				.items_center()
				.justify_center()
				.child(animated_body)
				.test_support(),
		)
		.children(title_strip)
		.test_support()
		.into_any_element()
}

fn page_heading(text: &'static str, thing: &str, wide: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let role = if wide { tokens.type_.page_title } else { tokens.type_.page_title_narrow };
	div()
		.id(ElementId::Name(format!("txt:{PAGE}:{thing}").into()))
		.font_family(tokens.fonts.ui)
		.text_size(role.size)
		.line_height(role.line)
		.font_weight(role.weight)
		.text_color(tokens.text.one)
		.whitespace_normal()
		.child(text)
		.test_support()
		.into_any_element()
}

fn draw_intro(page: &Entity<OnboardingPage>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let p = page.clone();
	let start = keys::main(PAGE, "start", "Get started", cx).h(tokens.size.big_key).px(px(20.)).on_click(move |_, _, cx| p.update(cx, OnboardingPage::start_teacher));
	v_flex()
		.id(reg("onboarding:intro"))
		.w_full()
		.max_w(px(480.))
		.items_center()
		.gap(px(20.))
		.child(Words::new("godspeed", Role::Mark { narrow: false }, tokens.text.one).named(PAGE, "wordmark"))
		.child(
			Words::new("A quiet workspace where your teacher helps you learn deeply.", Role::Section, tokens.text.two)
				.named(PAGE, "intro-sub")
				.wraps(),
		)
		.child(div().pt(px(8.)).child(start))
		.test_support()
		.into_any_element()
}

fn draw_step_bar(at: u8, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let mark = |num: u8, label: &'static str| {
		let here = at == num;
		let badge_bg = if here { tokens.glass.lit.fill } else { tokens.surface.sheet };
		let label_fg = if here { tokens.text.one } else { tokens.text.two };
		h_flex()
			.items_center()
			.gap(px(10.))
			.child(
				div()
					.size(px(28.))
					.flex()
					.items_center()
					.justify_center()
					.rounded(tokens.radius.block)
					.bg(badge_bg)
					.child(Words::new(num.to_string(), Role::Count, tokens.text.one).named(PAGE, &format!("step-num-{num}"))),
			)
			.child(Words::new(label, Role::Ui, label_fg).named(PAGE, &format!("step-lbl-{num}")))
	};

	h_flex()
		.id(reg("onboarding:steps"))
		.items_center()
		.gap(px(14.))
		.child(mark(1, "Teacher"))
		.child(div().w(px(64.)).h(px(2.)).bg(tokens.surface.edge))
		.child(mark(2, "Space"))
		.test_support()
		.into_any_element()
}

fn step_sheet(at: u8, title: &'static str, sub: &'static str, sub_end: Option<AnyElement>, body: Vec<AnyElement>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let sub_words = Words::new(sub, Role::Section, tokens.text.two).named(PAGE, &format!("sub-{at}")).wraps();
	let sub_row = match sub_end {
		Some(end) => h_flex()
			.w_full()
			.items_start()
			.gap(px(12.))
			.child(div().flex_1().min_w_0().child(sub_words))
			.child(div().flex_none().child(end))
			.into_any_element(),
		None => sub_words.into_any_element(),
	};
	v_flex()
		.w_full()
		.max_w(px(600.))
		.items_center()
		.gap(px(28.))
		.child(draw_step_bar(at, cx))
		.child(
			sheet(cx)
				.id(reg(&format!("onboarding:sheet-{at}")))
				.w_full()
				.flex()
				.flex_col()
				.px(px(32.))
				.pt(px(28.))
				.pb(px(24.))
				.gap(px(16.))
				.child(
					v_flex()
						.w_full()
						.gap(px(6.))
						.child(page_heading(title, &format!("title-{at}"), false, cx))
						.child(sub_row),
				)
				.children(body)
				.test_support(),
		)
		.into_any_element()
}

fn draw_space_help(window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let open = popup::is_shown(SPACE_HELP_POPUP, cx);
	let trigger = Key::new(ctl(PAGE, "space-help"), KeyKind::Tile)
		.size(tokens.size.key)
		.justify_center()
		.aria_label("What are lessons and the graph?")
		.aria_expanded(open)
		.tip("What are lessons and the graph?")
		.child(Icon::new(IconName::CircleQuestionMark).size(px(18.)).text_color(tokens.text.two));
	popup::card(
		SPACE_HELP_POPUP,
		trigger,
		Anchor::TopRight,
		|_, _, cx| space_help_body(cx),
		window,
		cx,
	)
}

fn space_help_body(cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let item = |heading: &'static str, body: &'static str, thing: &'static str| {
		v_flex()
			.w_full()
			.gap(px(4.))
			.child(Words::new(heading, Role::Section, tokens.bar.ink).named(PAGE, &format!("help-{thing}-title")))
			.child(Words::new(body, Role::Ui, tokens.bar.muted).named(PAGE, &format!("help-{thing}-body")).wraps())
	};
	v_flex()
		.w_full()
		.gap(px(14.))
		.child(item(
			"Lessons",
			"Guided chats where your teacher works through your topic one step at a time, checks your understanding with questions, and brings old questions back when they are due.",
			"lessons",
		))
		.child(item(
			"Graph",
			"A visual map of the topics and facts you have studied in this space, tracking what you know and where you got stuck so every new lesson picks up where you left off.",
			"graph",
		))
		.into_any_element()
}

fn draw_teacher_step(page: &Entity<OnboardingPage>, ready: bool, waiting: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let setup = page.read(cx).agent_setup.clone();
	let card = draw_agent_card(&setup, window, cx);
	let next_page = page.clone();
	let pulse = waiting.then(|| {
		h_flex()
			.items_center()
			.gap(px(8.))
			.child(breathing_dot(cx))
			.child(Words::new("Checking…", Role::Ui, cx.look().tokens.text.two).named(PAGE, "teacher-waiting"))
	});
	let footer = if ready {
		h_flex()
			.w_full()
			.items_center()
			.justify_end()
			.gap(px(12.))
			.pt(px(6.))
			.children(pulse)
			.child(keys::main(PAGE, "agent-continue", "Continue", cx).on_click(move |_, window, cx| next_page.update(cx, |p, cx| p.next_to_space(window, cx))))
	} else {
		h_flex()
			.w_full()
			.items_center()
			.justify_between()
			.gap(px(12.))
			.pt(px(6.))
			.child(keys::quiet(PAGE, "later", "I'll do this later", cx).on_click(move |_, window, cx| next_page.update(cx, |p, cx| p.next_to_space(window, cx))))
			.children(pulse)
	};
	step_sheet(
		1,
		"Your teacher",
		"godspeed teaches through Claude Code or Codex, on the plan you already have.",
		None,
		vec![card, footer.into_any_element()],
		cx,
	)
}

fn draw_space_step(page: &Entity<OnboardingPage>, waiting: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let (name_input, picked, made_id, busy, error, can_submit) = {
		let s = page.read(cx);
		(s.space_name_input.clone(), s.picked.clone(), s.made_space_id.clone(), s.busy, s.error.clone(), s.can_submit_space(cx))
	};
	let summary = picked_summary(picked.as_ref());
	let name_field = field(PAGE, "space-name", &name_input, None, window, cx);
	let tokens = &cx.look().tokens;

	let name_block = v_flex()
		.w_full()
		.gap(px(6.))
		.child(Words::new("Space name", Role::Ui, tokens.text.two).named(PAGE, "space-name-lbl"))
		.child(name_field);

	let p_folder = page.clone();
	let p_files = page.clone();
	let p_clear = page.clone();
	let folder_btn = keys::plain(PAGE, "pick-folder", "Choose folder", cx)
		.disabled(busy)
		.on_click(move |_, _, cx| p_folder.update(cx, OnboardingPage::pick_folder));
	let files_btn = keys::plain(PAGE, "pick-files", "Choose files", cx)
		.disabled(busy)
		.on_click(move |_, _, cx| p_files.update(cx, OnboardingPage::pick_files));
	let clear_btn = summary.is_some().then(|| {
		keys::quiet(PAGE, "clear-picked", "Clear", cx)
			.disabled(busy)
			.on_click(move |_, _, cx| p_clear.update(cx, OnboardingPage::clear_picked))
	});
	let hint_text = summary.unwrap_or_else(|| "Add files or link a folder, or start from a goal with no files.".to_owned());
	let p_drop = page.clone();
	let notes_well = v_flex()
		.w_full()
		.gap(px(6.))
		.child(Words::new("Files or folder (optional)", Role::Ui, tokens.text.two).named(PAGE, "notes-lbl"))
		.child(drop_zone(
			DropSpec { id: reg("onboarding:notes-drop"), page: PAGE, thing: "notes".into(), label: "Drop files or a folder here".into() },
			v_flex()
				.id(reg("onboarding:notes-well"))
				.w_full()
				.p(px(16.))
				.gap(px(10.))
				.rounded(tokens.radius.field)
				.bg(tokens.surface.well)
				.child(Words::new(hint_text, Role::Ui, tokens.text.two).named(PAGE, "notes-hint").wraps())
				.child(h_flex().flex_wrap().items_center().gap(px(8.)).child(folder_btn).child(files_btn).children(clear_btn))
				.test_support(),
			Rc::new(move |paths, cx| p_drop.update(cx, |page, cx| page.drop_notes(paths, cx))),
			cx,
		));

	let err_el = error.map(|msg| Words::new(msg, Role::Ui, tokens.error_ink()).named(PAGE, "space-error").wraps().into_any_element());

	let skip_btn = made_id.is_none().then(|| {
		let p_skip = page.clone();
		keys::quiet(PAGE, "skip", "Skip", cx)
			.disabled(busy)
			.on_click(move |_, _, cx| p_skip.update(cx, OnboardingPage::skip_space))
	});
	let p_save = page.clone();
	let cont_btn = keys::main(PAGE, "space-continue", if busy { "Adding…" } else { "Continue" }, cx)
		.disabled(!can_submit)
		.on_click(move |_, _, cx| p_save.update(cx, OnboardingPage::submit_space));
	let pulse = waiting.then(|| breathing_dot(cx));
	let footer = h_flex()
		.w_full()
		.items_center()
		.justify_between()
		.pt(px(6.))
		.child(h_flex().items_center().gap(px(8.)).children(skip_btn).children(pulse))
		.child(cont_btn);

	let mut body = vec![name_block.into_any_element(), notes_well.into_any_element()];
	if let Some(el) = err_el {
		body.push(el);
	}
	body.push(footer.into_any_element());
	let help = draw_space_help(window, cx);
	step_sheet(
		2,
		"Add your first space",
		"Each space gets its own lessons and graph. Add files now or start from a goal.",
		Some(help),
		body,
		cx,
	)
}

fn draw_done_step(page: &Entity<OnboardingPage>, teacher: &SharedString, ready: bool, waiting: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let (setup, busy, save_failed) = {
		let s = page.read(cx);
		(s.agent_setup.clone(), s.busy, s.save_failed)
	};
	let compact = (!ready).then(|| draw_agent_compact(&setup, window, cx)).flatten();
	let tokens = &cx.look().tokens;
	let heading = if ready { "You’re all set." } else { "You’re almost set." };
	// A learner who skipped the space lands in a new one made to type in, so every learner can.
	let ready_line = ready.then(|| Words::new(format!("Ask {teacher} to teach you anything, or type a topic in godspeed."), Role::Section, tokens.text.two).named(PAGE, "done-sub").wraps());
	let err_el = save_failed.then(|| Words::new("Couldn't save your setup.", Role::Ui, tokens.error_ink()).named(PAGE, "save-error").wraps());

	let p_finish = page.clone();
	let finish_btn = keys::main(PAGE, "finish", if save_failed { "Try again" } else { "Start learning" }, cx)
		.h(tokens.size.big_key)
		.px(px(20.))
		.disabled(busy)
		.on_click(move |_, _, cx| p_finish.update(cx, OnboardingPage::finish));

	let wait_row = waiting.then(|| h_flex().items_center().gap(px(8.)).child(breathing_dot(cx)).child(Words::new("Finishing setup…", Role::Ui, tokens.text.two).named(PAGE, "done-waiting")));
	sheet(cx)
		.id(reg("onboarding:done"))
		.w_full()
		.max_w(px(540.))
		.flex()
		.flex_col()
		.p(px(32.))
		.gap(px(20.))
		.items_center()
		.child(
			div()
				.size(px(48.))
				.flex()
				.items_center()
				.justify_center()
				.rounded(tokens.radius.block)
				.bg(tokens.status.right)
				.child(Icon::new(IconName::Check).size(px(22.)).text_color(tokens.text.on_space)),
		)
		.child(page_heading(heading, "done-title", false, cx))
		.children(ready_line)
		.children(compact)
		.children(wait_row)
		.children(err_el)
		.child(finish_btn)
		.test_support()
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
