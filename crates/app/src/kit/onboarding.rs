//! `v0.6.83` first-run Onboarding (`intro -> 1 Your teacher -> 2 Add your first space -> You're all
//! set`): centered `.lh-sheet` cards with `2 px` bottom lip, Literata Light page titles,
//! DotGothic16 numbered step badges, and crisp `2 px` wells.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, SharedString, TestSupportExt as _, Window, div, px};

use super::agent_card::{draw_agent_card, draw_agent_compact};
use super::field::field;
use super::keys;
use super::sheet::sheet;
use super::words::{Role, Words};
use super::{reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::pages::onboarding::{OnboardingPage, OnboardingStep, picked_summary};

const PAGE: &str = "onboarding";

/// Draws the full-window first-run Onboarding flow.
pub(crate) fn draw(page: &Entity<OnboardingPage>, teacher: &SharedString, window: &mut Window, cx: &mut App) -> AnyElement {
	let (step, scroll, ready) = {
		let s = page.read(cx);
		(s.step, s.scroll.clone(), s.is_agent_ready(cx))
	};
	let body = match step {
		OnboardingStep::Intro => draw_intro(page, cx),
		OnboardingStep::Teacher => draw_teacher_step(page, ready, window, cx),
		OnboardingStep::Space => draw_space_step(page, window, cx),
		OnboardingStep::Done => draw_done_step(page, teacher, ready, window, cx),
	};
	let top_pad = if cfg!(target_os = "macos") { px(44.) } else { px(24.) };
	let page_bg = cx.look().tokens.surface.page;
	let key_page = page.clone();

	v_flex()
		.id(reg_fills("onboarding:root", "fills the window during first-run onboarding"))
		.size_full()
		.bg(page_bg)
		.overflow_y_scroll()
		.track_scroll(&scroll)
		.pt(top_pad)
		.pb(px(36.))
		.px(px(24.))
		.items_center()
		.justify_center()
		.on_key_down(move |event, window, cx| {
			if event.keystroke.key == "enter" && !window.context_stack().iter().any(|c| c.contains("Input")) {
				key_page.update(cx, |p, cx| p.handle_enter(window, cx));
			}
		})
		.child(body)
		.test_support()
		.into_any_element()
}

fn page_heading(text: &'static str, thing: &str, wide: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let role = if wide { tokens.type_.page_title } else { tokens.type_.page_title_narrow };
	div()
		.id(ElementId::Name(format!("txt:{PAGE}:{thing}").into()))
		.font_family(tokens.fonts.display)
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
	let start = keys::main(PAGE, "start", "Get started", cx).h(px(48.)).px(px(20.)).on_click(move |_, _, cx| p.update(cx, OnboardingPage::start_teacher));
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
		let (badge_bg, badge_fg, badge_border) = if here {
			(tokens.text.one, tokens.text.on_main, tokens.text.one)
		} else {
			(tokens.surface.sheet, tokens.text.one, tokens.surface.border)
		};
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
					.border_1()
					.border_color(badge_border)
					.child(Words::new(num.to_string(), Role::Count, badge_fg).named(PAGE, &format!("step-num-{num}"))),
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

fn step_sheet(at: u8, title: &'static str, sub: &'static str, body: Vec<AnyElement>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	v_flex()
		.w_full()
		.max_w(px(600.))
		.items_center()
		.gap(px(28.))
		.child(draw_step_bar(at, cx))
		.child(
			sheet(None, cx)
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
						.child(Words::new(sub, Role::Section, tokens.text.two).named(PAGE, &format!("sub-{at}")).wraps()),
				)
				.children(body)
				.test_support(),
		)
		.into_any_element()
}

fn draw_teacher_step(page: &Entity<OnboardingPage>, ready: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let setup = page.read(cx).agent_setup.clone();
	let card = draw_agent_card(&setup, None, window, cx);
	let next_page = page.clone();
	let footer = if ready {
		h_flex()
			.w_full()
			.justify_end()
			.pt(px(6.))
			.child(keys::main(PAGE, "agent-continue", "Continue", cx).on_click(move |_, window, cx| next_page.update(cx, |p, cx| p.next_to_space(window, cx))))
	} else {
		h_flex()
			.w_full()
			.justify_between()
			.pt(px(6.))
			.child(keys::quiet(PAGE, "later", "I'll do this later", cx).on_click(move |_, window, cx| next_page.update(cx, |p, cx| p.next_to_space(window, cx))))
	};
	step_sheet(
		1,
		"Your teacher",
		"godspeed teaches through Claude Code or Codex, on the plan you already have.",
		vec![card, footer.into_any_element()],
		cx,
	)
}

fn draw_space_step(page: &Entity<OnboardingPage>, window: &mut Window, cx: &mut App) -> AnyElement {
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
	let mut folder_btn = keys::plain(PAGE, "pick-folder", "Choose folder", cx);
	let mut files_btn = keys::plain(PAGE, "pick-files", "Choose files", cx);
	if busy {
		folder_btn = folder_btn.opacity(0.5);
		files_btn = files_btn.opacity(0.5);
	} else {
		folder_btn = folder_btn.on_click(move |_, _, cx| p_folder.update(cx, OnboardingPage::pick_folder));
		files_btn = files_btn.on_click(move |_, _, cx| p_files.update(cx, OnboardingPage::pick_files));
	}
	let clear_btn = summary.is_some().then(|| {
		let mut btn = keys::quiet(PAGE, "clear-picked", "Clear", cx);
		if busy {
			btn = btn.opacity(0.5);
		} else {
			btn = btn.on_click(move |_, _, cx| p_clear.update(cx, OnboardingPage::clear_picked));
		}
		btn
	});
	let hint_text = summary.unwrap_or_else(|| "A linked folder keeps adding new notes by itself.".to_owned());
	let notes_well = v_flex()
		.w_full()
		.gap(px(6.))
		.child(Words::new("Notes and slides (optional)", Role::Ui, tokens.text.two).named(PAGE, "notes-lbl"))
		.child(
			v_flex()
				.id(reg("onboarding:notes-well"))
				.w_full()
				.p(px(16.))
				.gap(px(10.))
				.rounded(tokens.radius.field)
				.bg(tokens.surface.page)
				.border_1()
				.border_color(tokens.surface.border)
				.child(Words::new(hint_text, Role::Ui, tokens.text.two).named(PAGE, "notes-hint").wraps())
				.child(h_flex().flex_wrap().items_center().gap(px(8.)).child(folder_btn).child(files_btn).children(clear_btn))
				.test_support(),
		);

	let err_el = error.map(|msg| Words::new(msg, Role::Ui, tokens.status.wrong).named(PAGE, "space-error").wraps().into_any_element());

	let skip_btn = made_id.is_none().then(|| {
		let p_skip = page.clone();
		let mut btn = keys::quiet(PAGE, "skip", "Skip", cx);
		if busy {
			btn = btn.opacity(0.5);
		} else {
			btn = btn.on_click(move |_, _, cx| p_skip.update(cx, OnboardingPage::skip_space));
		}
		btn
	});
	let p_save = page.clone();
	let mut cont_btn = keys::main(PAGE, "space-continue", if busy { "Adding…" } else { "Continue" }, cx);
	if !can_submit {
		cont_btn = cont_btn.opacity(0.45);
	} else {
		cont_btn = cont_btn.on_click(move |_, _, cx| p_save.update(cx, OnboardingPage::submit_space));
	}
	let footer = h_flex()
		.w_full()
		.items_center()
		.justify_between()
		.pt(px(6.))
		.child(h_flex().children(skip_btn))
		.child(cont_btn);

	let mut body = vec![name_block.into_any_element(), notes_well.into_any_element()];
	if let Some(el) = err_el {
		body.push(el);
	}
	body.push(footer.into_any_element());
	step_sheet(
		2,
		"Add your first space",
		"Each space gets its own lessons and knowledge graph. You can add more later.",
		body,
		cx,
	)
}

fn draw_done_step(page: &Entity<OnboardingPage>, teacher: &SharedString, ready: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let (setup, busy, save_failed) = {
		let s = page.read(cx);
		(s.agent_setup.clone(), s.busy, s.save_failed)
	};
	let compact = (!ready).then(|| draw_agent_compact(&setup, window, cx)).flatten();
	let tokens = &cx.look().tokens;
	let heading = if ready { "You’re all set." } else { "You’re almost set." };
	let ready_line = ready.then(|| {
		Words::new(format!("Ask {teacher} to teach you anything, or type a topic in godspeed."), Role::Section, tokens.text.two)
			.named(PAGE, "done-sub")
			.wraps()
	});
	let err_el = save_failed.then(|| Words::new("Couldn't save your setup.", Role::Ui, tokens.status.wrong).named(PAGE, "save-error").wraps());

	let p_finish = page.clone();
	let mut finish_btn = keys::main(PAGE, "finish", if save_failed { "Try again" } else { "Start learning" }, cx).h(px(48.)).px(px(20.));
	if busy {
		finish_btn = finish_btn.opacity(0.5);
	} else {
		finish_btn = finish_btn.on_click(move |_, _, cx| p_finish.update(cx, OnboardingPage::finish));
	}

	sheet(None, cx)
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
		.children(err_el)
		.child(finish_btn)
		.test_support()
		.into_any_element()
}
