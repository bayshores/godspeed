//! First-run Onboarding (`intro -> 1 Your teacher -> 2 Add your first space -> You're all set`):
//! animated constellation sky backdrop (dot pop, link draw, dim to `0.12`), `360 ms` rise-in on
//! step transitions, a turning mark while waiting, centered sheet cards, Literata
//! Light titles, and numbered step badges.

mod sky;

use std::rc::Rc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, ElementId, Entity, SharedString, TestSupportExt as _, Window, div, px};

use self::sky::{OB_EASE_OUT, constellation_sky};
use super::agent_card::{draw_agent_card, draw_agent_compact};
use super::field::field;
use super::files_in::{DropSpec, drop_zone};
use super::glass;
use super::keys::{self, Key, KeyKind};
use super::marks;
use super::popup;
use super::sheet::sheet;
use super::title_strip;
use super::words::{Role, Words};
use super::{ctl, reg, reg_fills};
use crate::frame::window::MAC_TITLE_STRIP;
use crate::look::ActiveLook as _;
use crate::look::glass::Glass;
use crate::look::moves::Move;
use crate::motion::Travel;
use crate::motion::moment::Moment;
use crate::pages::onboarding::{OnboardingPage, OnboardingStep, picked_summary};

const PAGE: &str = "onboarding";
const SPACE_HELP_POPUP: &str = "onboarding-space-help";
const OB_STEP_MS: u64 = 360;

#[derive(Clone, Copy)]
struct StepMotion {
	last_step: OnboardingStep,
	changed: Option<Moment>,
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
	// Where the system draws no title bar of its own, keep a drag strip at the window's top, beside
	// the window's own keys where the app draws them, and scroll the content below that line so no
	// control sits under the strip. The strip ends where the keys begin: under it, Windows would
	// take a press on a key for a drag.
	let needs_strip = !crate::frame::window::has_server_titlebar(window);
	let window_keys = crate::look::quiet::window_keys(window, cx);
	let strip_h = match (needs_strip, window_keys.is_some()) {
		(false, _) => px(0.),
		(true, true) => cx.look().tokens.size.bar_h,
		(true, false) => px(MAC_TITLE_STRIP),
	};
	let top_pad = if needs_strip { (px(44.) - strip_h).max(px(0.)) } else { px(24.) };
	let title_line = needs_strip.then(|| {
		h_flex()
			.absolute()
			.top_0()
			.left_0()
			.right_0()
			.h(strip_h)
			.child(div().relative().flex_1().h_full().child(title_strip::strip(strip_h, false)))
			.children(window_keys)
	});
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
		.children(title_line)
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
		// Wide enough for the sentence on one line at any text size.
		.max_w(px(tokens.widen(560.)))
		.items_center()
		.gap(px(20.))
		.child(Words::new("godspeed", Role::Mark { narrow: false }, tokens.text.one).named(PAGE, "wordmark"))
		.child(
			div().w_full().text_center().child(
				Words::new("A quiet workspace where your teacher helps you learn deeply.", Role::Section, tokens.text.two)
					.named(PAGE, "intro-sub")
					.wraps(),
			),
		)
		.child(div().pt(px(8.)).child(start))
		.test_support()
		.into_any_element()
}

fn draw_step_bar(at: u8, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let mark = |num: u8, label: &'static str| {
		let here = at == num;
		let label_fg = if here { tokens.text.one } else { tokens.text.two };
		let badge = div().relative().size(px(28.)).flex().items_center().justify_center().rounded(tokens.radius.block);
		// The step you are on wears the lit glass, as a step's number in a lesson does.
		let badge = if here { badge.child(glass::backdrop(Glass { radius: tokens.radius.block, ..tokens.glass.lit })) } else { badge.bg(tokens.surface.sheet) };
		h_flex()
			.items_center()
			.gap(px(10.))
			.child(badge.child(Words::new(num.to_string(), Role::Count, tokens.text.one).named(PAGE, &format!("step-num-{num}"))))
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
		.max_w(px(tokens.widen(600.)))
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
			"A map of the topics and facts in this space, each fact kept with the chat or file it came from.",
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
			.child(marks::spinner(cx.look().tokens.text.two, px(14.)))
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
		"godspeed teaches through Claude Code, Codex, or Antigravity, on the plan you already have.",
		None,
		vec![card, footer.into_any_element()],
		cx,
	)
}

fn draw_space_step(page: &Entity<OnboardingPage>, waiting: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let (name_input, picked, space_made, busy, error, can_submit) = {
		let s = page.read(cx);
		(s.space_name_input.clone(), s.picked.clone(), s.made_space.is_some(), s.busy, s.error.clone(), s.can_submit_space(cx))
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

	let skip_btn = (!space_made).then(|| {
		let p_skip = page.clone();
		keys::quiet(PAGE, "skip", "Skip", cx)
			.disabled(busy)
			.on_click(move |_, _, cx| p_skip.update(cx, OnboardingPage::skip_space))
	});
	let p_save = page.clone();
	let cont_btn = keys::main(PAGE, "space-continue", if busy { "Adding…" } else { "Continue" }, cx)
		.disabled(!can_submit)
		.on_click(move |_, _, cx| p_save.update(cx, OnboardingPage::submit_space));
	let pulse = waiting.then(|| marks::spinner(cx.look().tokens.text.two, px(14.)));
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
		"Each space gets its own lessons and graph.",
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
	let heading = if ready { "You're all set." } else { "You're almost set." };
	// A learner who skipped the space lands in a new one made to type in, so every learner can.
	let ready_line = ready.then(|| Words::new(format!("Ask {teacher} to teach you anything, or type a topic in godspeed."), Role::Section, tokens.text.two).named(PAGE, "done-sub").wraps());
	let err_el = save_failed.then(|| Words::new("Couldn't save your setup.", Role::Ui, tokens.error_ink()).named(PAGE, "save-error").wraps());

	let p_finish = page.clone();
	let finish_btn = keys::main(PAGE, "finish", if save_failed { "Try again" } else { "Start learning" }, cx)
		.h(tokens.size.big_key)
		.px(px(20.))
		.disabled(busy)
		.on_click(move |_, _, cx| p_finish.update(cx, OnboardingPage::finish));

	let wait_row = waiting.then(|| h_flex().items_center().gap(px(8.)).child(marks::spinner(cx.look().tokens.text.two, px(14.))).child(Words::new("Finishing setup…", Role::Ui, tokens.text.two).named(PAGE, "done-waiting")));
	sheet(cx)
		.id(reg("onboarding:done"))
		.w_full()
		.max_w(px(tokens.widen(540.)))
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
