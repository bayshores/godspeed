//! The full instructions editor of Settings → Teacher, laid over the tab: the way back, the 21
//! texts the teacher reads before every lesson as one grid of picks, and the text being changed
//! with its Save and Reset.

use gpui_kit::assets::IconName;
use gpui_kit::base::Selectable as _;
use gpui_kit::component::input::Textarea;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Focusable as _, TestSupportExt as _, Window, div, px};

use super::corner_room;
use super::settings_teaching::PAGE;
use crate::derive::settings_agent::{instruction_parts, part_display_name};
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::settings::page_title;
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::compose::Room;
use crate::pages::settings_teaching::{InstructionsAsk, SettingsTeachingPage};
use crate::records::settings_agent::PromptSegmentRecord;

/// Columns of picks: four in a wide room, three below it.
const WIDE_AT: f32 = 1000.;

/// Draws the editor in its own scrolling page.
pub(crate) fn draw(page: &Entity<SettingsTeachingPage>, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	let (segs, active_part, input, dirty, ask, busy, error, scroll) = {
		let s = page.read(cx);
		(
			s.segments.ready().cloned().unwrap_or_default(),
			s.active_part.clone(),
			s.instructions_input.clone(),
			s.active_part_dirty(cx),
			s.instructions_ask,
			s.busy,
			s.instructions_error.clone(),
			s.instructions_scroll.clone(),
		)
	};
	let parts = instruction_parts(&segs);
	let has_override = parts.iter().any(|part| part.path == active_part && part.override_text.is_some());
	let focused = input.read(cx).focus_handle(cx).is_focused(window);
	let side = cx.look().tokens.space.page_side.at(room.width);

	let back_page = page.clone();
	let text_two = cx.look().tokens.text.two;
	let back_btn = Key::new(ctl(PAGE, "instructions-back"), KeyKind::Row)
		.aria_label("Back to Teacher")
		.h(cx.look().tokens.size.key)
		.px(px(8.))
		.gap(px(6.))
		.child(Icon::new(IconName::ArrowLeft).size(px(14.)).text_color(text_two))
		.child(Words::new("Teacher", Role::Key, text_two).named(PAGE, "instructions-back-label"))
		.on_click(move |_, _, cx| back_page.update(cx, SettingsTeachingPage::request_close_instructions));

	let picks = draw_picks(page, &parts, &active_part, if f32::from(room.size.width) >= WIDE_AT { 4 } else { 3 }, cx);
	let tokens = &cx.look().tokens;

	let editor = div()
		.id(ctl(PAGE, "instructions-editor"))
		.w_full()
		.h(px(360.))
		.p(px(12.))
		.rounded(tokens.radius.field)
		.border_2()
		.border_color(if focused { tokens.ring.color } else { tokens.surface.well })
		.bg(if focused { tokens.field.focused } else { tokens.surface.well })
		.child(
			Textarea::new(&input)
				.appearance(false)
				.h_full()
				.font_family(tokens.fonts.mono)
				.text_size(tokens.type_.ui.size)
				.line_height(tokens.type_.body.line)
				.text_color(tokens.text.one),
		)
		.test_support();

	let footer = draw_instructions_footer(page, has_override, dirty, ask, busy, cx);
	let err_el = error.map(|msg| Words::new(msg, Role::Ui, tokens.error_ink()).named(PAGE, "instructions-error").wraps());
	let narrow = room.size.width < px(900.);
	let page_max_w = tokens.size.page_max_w;
	let editor_sheet = sheet(cx)
		.id(reg("settings-teaching:instructions-sheet"))
		.flex()
		.flex_col()
		.w_full()
		.px(px(24.))
		.pt(px(20.))
		.pb(px(24.))
		.gap(px(16.))
		.child(Words::new(part_display_name(&active_part).to_owned(), Role::Display, tokens.text.one).named(PAGE, "instructions-part"))
		.child(editor)
		.children(err_el)
		.child(footer)
		.test_support();

	v_flex()
		.id(reg(&format!("scroll:settings-instructions:{}", room.width.name())))
		.flex_1()
		.min_h_0()
		.w_full()
		.overflow_y_scroll()
		.track_scroll(&scroll)
		.px(side)
		.pt(px(40.))
		.pb(px(64.))
		.items_center()
		.child(
			v_flex()
				.w_full()
				.max_w(page_max_w)
				.gap(px(20.))
				.child(h_flex().w_full().items_center().justify_between().child(back_btn))
				.child(page_title(PAGE, "instructions-title", "Full instructions", narrow, cx))
				.child(picks)
				.child(editor_sheet),
		)
		.child(corner_room::foot(cx))
		.test_support()
		.into_any_element()
}

/// Every text as a row to pick, `cols` to a line, the open one lit. A changed text carries a star.
fn draw_picks(page: &Entity<SettingsTeachingPage>, parts: &[&PromptSegmentRecord], active_part: &str, cols: usize, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let keys: Vec<AnyElement> = parts
		.iter()
		.enumerate()
		.map(|(i, part)| {
			let picked = part.path == active_part;
			let name = part_display_name(&part.path);
			let label = if part.override_text.is_some() { format!("{name} *") } else { name.to_owned() };
			let words = Words::new(label, Role::Ui, if picked { tokens.text.max } else { tokens.text.one }).upright().named(PAGE, &format!("part-label-{i}"));
			let path = part.path.clone();
			let switch_page = page.clone();
			let key = Key::new(ctl(PAGE, &format!("part-{i}")), KeyKind::Row)
				.selected(picked)
				.w_full()
				.h(tokens.size.key)
				.px(px(12.))
				.child(div().flex_1().min_w_0().flex().child(if picked { words.medium() } else { words }.cut()))
				.on_click(move |_, window, cx| switch_page.update(cx, |p, cx| p.switch_part(path.clone(), window, cx)));
			div().flex_1().min_w_0().child(key).into_any_element()
		})
		.collect();
	let mut lines = v_flex().w_full();
	let mut keys = keys.into_iter().peekable();
	while keys.peek().is_some() {
		let line: Vec<AnyElement> = keys.by_ref().take(cols).collect();
		let blanks = cols - line.len();
		lines = lines.child(h_flex().w_full().children(line).children((0..blanks).map(|_| div().flex_1().min_w_0())));
	}
	sheet(cx).id(reg("settings-teaching:parts")).w_full().p(px(8.)).child(lines).test_support().into_any_element()
}

fn draw_instructions_footer(page: &Entity<SettingsTeachingPage>, has_override: bool, dirty: bool, ask: Option<InstructionsAsk>, busy: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	if let Some(kind) = ask {
		let cancel_page = page.clone();
		let confirm_page = page.clone();
		let (question, confirm_label) = match kind {
			InstructionsAsk::Reset => ("Reset this part to godspeed's original text?", "Reset"),
			InstructionsAsk::Discard => ("Discard your unsaved changes?", "Discard"),
		};
		let cancel = keys::quiet(PAGE, "instructions-ask-cancel", "Keep editing", cx).on_click(move |_, _, cx| {
			cancel_page.update(cx, |p, cx| {
				p.instructions_ask = None;
				cx.notify();
			});
		});
		let confirm = keys::danger(PAGE, "instructions-ask-confirm", confirm_label, cx).on_click(move |_, window, cx| match kind {
			InstructionsAsk::Reset => confirm_page.update(cx, |p, cx| p.reset_active_part(window, cx)),
			InstructionsAsk::Discard => confirm_page.update(cx, SettingsTeachingPage::close_instructions_now),
		});
		return h_flex()
			.w_full()
			.items_center()
			.justify_between()
			.gap(px(12.))
			.child(Words::new(question, Role::Body, tokens.text.one).named(PAGE, "instructions-ask-question").wraps())
			.child(h_flex().flex_none().gap(px(8.)).child(cancel).child(confirm))
			.into_any_element();
	}

	let status_text = if dirty {
		"Unsaved changes"
	} else if has_override {
		"Using your version"
	} else {
		"Using original"
	};
	let reset_btn = has_override.then(|| {
		let p = page.clone();
		keys::quiet(PAGE, "instructions-reset", "Reset to original", cx).on_click(move |_, _, cx| {
			p.update(cx, |page, cx| {
				page.instructions_ask = Some(InstructionsAsk::Reset);
				cx.notify();
			});
		})
	});
	let save_page = page.clone();
	let mut save_btn = keys::main(PAGE, "instructions-save", if busy { "Saving..." } else { "Save" }, cx);
	if busy || !dirty {
		save_btn = save_btn.disabled(true);
	} else {
		save_btn = save_btn.on_click(move |_, _, cx| save_page.update(cx, SettingsTeachingPage::save_active_part));
	}
	h_flex()
		.w_full()
		.items_center()
		.justify_between()
		.gap(px(12.))
		.child(Words::new(status_text, Role::Ui, tokens.text.three).named(PAGE, "instructions-status"))
		.child(h_flex().flex_none().items_center().gap(px(8.)).children(reset_btn).child(save_btn))
		.into_any_element()
}
