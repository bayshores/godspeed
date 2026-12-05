//! Sub-panels for Settings → Teaching: Tavily 2-card WebSearch panel, Remembered notes list with
//! inline delete confirmation, and the full-page Instructions editor (`← Teaching`).

use gpui_kit::assets::IconName;
use gpui_kit::component::input::Textarea;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Focusable as _, TestSupportExt as _, Window, div, px};

use super::corner_room;
use crate::derive::settings_agent::{area_parts, comma_number, part_display_name, saved_day_label, tavily_usage_line, teaching_areas};
use crate::kit::field::field;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::settings::{page_title, tab_key_bare, tab_row_sliding};
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::compose::Room;
use crate::pages::settings_teaching::{InstructionsAsk, SettingsTeachingPage};
use crate::records::Read;

use super::settings_teaching::PAGE;
const TAVILY_SIGNUP_URL: &str = "https://app.tavily.com/home";

/// Draws the 2-card Tavily WebSearch widget under `Facts and research` when Web search is on.
pub(crate) fn draw_web_search(page: &Entity<SettingsTeachingPage>, window: &mut Window, cx: &mut App) -> AnyElement {
	let (search, tavily_input, changing, busy, error) = {
		let s = page.read(cx);
		(s.web_search.clone(), s.tavily_input.clone(), s.changing_tavily, s.busy, s.tavily_error.clone())
	};
	let tokens = &cx.look().tokens;
	let record = match search {
		Read::Ready(r) => r,
		Read::Waiting { .. } => return Words::new("Checking web search...", Role::Ui, tokens.text.three).named(PAGE, "tavily-loading").into_any_element(),
		Read::Failed(msg) => return Words::new(msg, Role::Ui, tokens.status.wrong).named(PAGE, "tavily-failed").wraps().into_any_element(),
	};
	let key_card = draw_tavily_key_card(page, &record, &tavily_input, (changing, busy), error, window, cx);
	let usage_card = draw_tavily_usage_card(&record, cx);
	h_flex().w_full().items_stretch().gap(px(10.)).child(key_card).child(usage_card).into_any_element()
}

fn draw_tavily_key_card(
	page: &Entity<SettingsTeachingPage>,
	record: &crate::records::settings_agent::WebSearchRecord,
	tavily_input: &Entity<gpui_kit::component::input::InputState>,
	(changing, busy): (bool, bool),
	error: Option<gpui_kit::SharedString>,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	if let Some(end) = &record.key_end
		&& !changing
	{
		let change_page = page.clone();
		let rm_page = page.clone();
		let change_btn = keys::quiet(PAGE, "tavily-change", "Change", cx).on_click(move |_, _, cx| {
			change_page.update(cx, |p, cx| {
				p.changing_tavily = true;
				p.tavily_error = None;
				cx.notify();
			});
		});
		let mut rm_btn = keys::quiet(PAGE, "tavily-remove", "Remove", cx);
		if busy {
			rm_btn = rm_btn.opacity(0.5);
		} else {
			rm_btn = rm_btn.on_click(move |_, _, cx| rm_page.update(cx, SettingsTeachingPage::remove_tavily));
		}
		let tokens = &cx.look().tokens;
		return v_flex()
			.flex_1()
			.min_w_0()
			.p(px(14.))
			.gap(px(8.))
			.rounded(tokens.radius.row)
			.border_1()
			.border_color(tokens.surface.border)
			.bg(tokens.surface.page)
			.child(Words::new("Tavily key", Role::Ui, tokens.text.three).named(PAGE, "tavily-key-title"))
			.child(Words::new(format!("tvly-...{end}"), Role::Code, tokens.text.one).named(PAGE, "tavily-key-end"))
			.child(h_flex().gap(px(8.)).child(change_btn).child(rm_btn))
			.into_any_element();
	}
	let input_el = field(PAGE, "tavily-input", tavily_input, error, window, cx);
	let save_page = page.clone();
	let mut save_btn = keys::main(PAGE, "tavily-save", "Save key", cx);
	if busy {
		save_btn = save_btn.opacity(0.5);
	} else {
		save_btn = save_btn.on_click(move |_, window, cx| save_page.update(cx, |p, cx| p.save_tavily(window, cx)));
	}
	let cancel_btn = changing.then(|| {
		let cancel_page = page.clone();
		keys::quiet(PAGE, "tavily-cancel", "Cancel", cx).on_click(move |_, _, cx| {
			cancel_page.update(cx, |p, cx| {
				p.changing_tavily = false;
				p.tavily_error = None;
				cx.notify();
			});
		})
	});
	let signup_page = page.clone();
	let get_btn = keys::quiet(PAGE, "tavily-get-key", "Get free key", cx)
		.on_click(move |_, _, cx| signup_page.update(cx, |p, cx| p.open_tavily_signup(TAVILY_SIGNUP_URL, cx)));
	let tokens = &cx.look().tokens;
	v_flex()
		.flex_1()
		.min_w_0()
		.p(px(14.))
		.gap(px(8.))
		.rounded(tokens.radius.row)
		.border_1()
		.border_color(tokens.surface.border)
		.bg(tokens.surface.page)
		.child(
			h_flex()
				.items_center()
				.gap(px(6.))
				.child(PixelIcon::new(PixelGlyph::Key).size(px(10.)).color(tokens.text.one))
				.child(Words::new("Tavily API key", Role::Ui, tokens.text.two).named(PAGE, "tavily-key-title")),
		)
		.child(input_el)
		.child(h_flex().items_center().gap(px(8.)).child(save_btn).children(cancel_btn).child(get_btn))
		.into_any_element()
}

fn draw_tavily_usage_card(record: &crate::records::settings_agent::WebSearchRecord, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	if let Some(used) = record.used {
		return v_flex()
			.flex_1()
			.min_w_0()
			.p(px(14.))
			.gap(px(4.))
			.rounded(tokens.radius.row)
			.border_1()
			.border_color(tokens.surface.border)
			.bg(tokens.surface.page)
			.child(Words::new("Monthly usage", Role::Ui, tokens.text.three).named(PAGE, "tavily-usage-title"))
			.child(Words::new(comma_number(used), Role::Count, tokens.text.one).named(PAGE, "tavily-used"))
			.child(Words::new(tavily_usage_line(record.limit), Role::Ui, tokens.text.two).named(PAGE, "tavily-usage-line").wraps())
			.into_any_element();
	}
	let note = record.error.clone().unwrap_or_else(|| {
		if record.key_end.is_some() {
			"Usage updates after your next search.".to_owned()
		} else {
			"Free Tavily keys include 1,000 searches each month.".to_owned()
		}
	});
	v_flex()
		.flex_1()
		.min_w_0()
		.p(px(14.))
		.gap(px(4.))
		.rounded(tokens.radius.row)
		.border_1()
		.border_color(tokens.surface.border)
		.bg(tokens.surface.page)
		.child(Words::new("Monthly usage", Role::Ui, tokens.text.three).named(PAGE, "tavily-usage-title"))
		.child(Words::new(note, Role::Ui, tokens.text.two).named(PAGE, "tavily-usage-note").wraps())
		.into_any_element()
}

/// Draws the `Remembered` notes detail sheet with inline delete confirmation.
pub(crate) fn draw_remembered(page: &Entity<SettingsTeachingPage>, teacher: &str, cx: &App) -> AnyElement {
	let (notes, asking, busy, error) = {
		let s = page.read(cx);
		(s.notes.clone(), s.asking_note_delete.clone(), s.busy, s.error.clone())
	};
	let tokens = &cx.look().tokens;
	let body: AnyElement = match notes {
		Read::Waiting { .. } => Words::new("Loading notes...", Role::Body, tokens.text.two).named(PAGE, "notes-loading").into_any_element(),
		Read::Failed(err) => Words::new(err, Role::Ui, tokens.status.wrong).named(PAGE, "notes-error").wraps().into_any_element(),
		Read::Ready(items) if items.is_empty() => Words::new(format!("{teacher} hasn't saved any notes about you yet."), Role::Body, tokens.text.three).named(PAGE, "notes-empty").wraps().into_any_element(),
		Read::Ready(items) => {
			let rows: Vec<AnyElement> = items
				.into_iter()
				.enumerate()
				.map(|(i, note)| draw_remembered_row(page, i, note, asking.as_deref(), busy, cx))
				.collect();
			v_flex().w_full().gap(px(8.)).children(rows).into_any_element()
		}
	};
	let err_el = error.map(|msg| Words::new(msg, Role::Ui, tokens.status.wrong).named(PAGE, "notes-action-error").wraps());
	sheet(None, cx)
		.id(reg("settings-teaching:remembered"))
		.flex()
		.flex_col()
		.w_full()
		.px(px(24.))
		.pt(px(20.))
		.pb(px(24.))
		.gap(px(16.))
		.child(
			v_flex()
				.w_full()
				.gap(px(4.))
				.child(Words::new("Remembered", Role::Display, tokens.text.one).named(PAGE, "remembered-title"))
				.child(Words::new(format!("Things {teacher} remembered about how you learn."), Role::Ui, tokens.text.two).named(PAGE, "remembered-about").wraps()),
		)
		.child(body)
		.children(err_el)
		.test_support()
		.into_any_element()
}

fn draw_remembered_row(
	page: &Entity<SettingsTeachingPage>,
	i: usize,
	note: crate::records::settings_agent::RememberedNoteRecord,
	asking: Option<&str>,
	busy: bool,
	cx: &App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let day = saved_day_label(&note.created_at);
	let meta = match &note.space_name {
		Some(space) => format!("{space} · {day}"),
		None => day,
	};
	let controls: AnyElement = if asking == Some(note.id.as_str()) {
		let confirm_page = page.clone();
		let cancel_page = page.clone();
		let id = note.id.clone();
		let mut del = keys::danger(PAGE, &format!("note-confirm-{i}"), "Delete", cx);
		if busy {
			del = del.opacity(0.5);
		} else {
			del = del.on_click(move |_, _, cx| confirm_page.update(cx, |p, cx| p.confirm_delete_note(id.clone(), cx)));
		}
		let cancel = keys::quiet(PAGE, &format!("note-cancel-{i}"), "Keep", cx).on_click(move |_, _, cx| {
			cancel_page.update(cx, |p, cx| {
				p.asking_note_delete = None;
				cx.notify();
			});
		});
		h_flex()
			.flex_none()
			.items_center()
			.gap(px(8.))
			.child(Words::new("Delete this note?", Role::Ui, tokens.text.two).named(PAGE, &format!("note-ask-{i}")))
			.child(cancel)
			.child(del)
			.into_any_element()
	} else {
		let ask_page = page.clone();
		let id = note.id.clone();
		keys::quiet(PAGE, &format!("note-delete-{i}"), "Delete", cx)
			.on_click(move |_, _, cx| {
				ask_page.update(cx, |p, cx| {
					p.asking_note_delete = Some(id.clone());
					cx.notify();
				});
			})
			.into_any_element()
	};
	h_flex()
		.w_full()
		.items_center()
		.justify_between()
		.gap(px(12.))
		.p(px(12.))
		.rounded(tokens.radius.row)
		.border_1()
		.border_color(tokens.surface.border)
		.bg(tokens.surface.page)
		.child(
			v_flex()
				.flex_1()
				.min_w_0()
				.gap(px(4.))
				.child(Words::new(note.text, Role::Body, tokens.text.one).named(PAGE, &format!("note-text-{i}")).wraps())
				.child(Words::new(meta, Role::Ui, tokens.text.three).named(PAGE, &format!("note-meta-{i}"))),
		)
		.child(controls)
		.into_any_element()
}

/// Draws the full-page instructions panel (`← Teaching`, part tabs, Quiet `Textarea`, Save/Reset).
pub(crate) fn draw_instructions(page: &Entity<SettingsTeachingPage>, area_id: &'static str, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	let areas = teaching_areas();
	let area = areas.iter().find(|a| a.id == area_id).unwrap_or(&areas[0]);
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
	let parts = area_parts(area, &segs);
	let active_seg = parts.iter().find(|p| p.path == active_part);
	let has_override = active_seg.is_some_and(|p| p.override_text.is_some());
	let focused = input.read(cx).focus_handle(cx).is_focused(window);
	let side = cx.look().tokens.space.page_side.at(room.width);

	let back_page = page.clone();
	let (text_two, text_one) = {
		let tokens = &cx.look().tokens;
		(tokens.text.two, tokens.text.one)
	};
	let back_btn = Key::new(ctl(PAGE, "instructions-back"), KeyKind::Flat)
		.aria_label("Back to Teaching")
		.h(px(32.))
		.px(px(8.))
		.gap(px(6.))
		.child(Icon::new(IconName::ArrowLeft).size(px(14.)).text_color(text_two))
		.child(Words::new("Teaching", Role::Key, text_two).named(PAGE, "instructions-back-label"))
		.on_click(move |_, _, cx| back_page.update(cx, SettingsTeachingPage::request_close_instructions));

	let tabs = draw_part_tabs(page, &parts, &active_part, cx);
	let picked_idx = parts.iter().position(|part| part.path == active_part);
	let tab_bar = tab_row_sliding((reg("settings-teaching:parts"), "settings-teaching:parts"), tabs, picked_idx, (text_one, px(2.)), window, cx);
	let tokens = &cx.look().tokens;

	let editor = div()
		.id(ctl(PAGE, "instructions-editor"))
		.w_full()
		.h(px(360.))
		.p(px(12.))
		.rounded(tokens.radius.field)
		.border_1()
		.border_color(if focused { tokens.text.one } else { tokens.surface.edge })
		.bg(if focused { tokens.field.focused } else { tokens.surface.page })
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
	let err_el = error.map(|msg| Words::new(msg, Role::Ui, tokens.status.wrong).named(PAGE, "instructions-error").wraps());
	let narrow = room.size.width < px(900.);
	let page_max_w = tokens.size.page_max_w;
	let editor_sheet = sheet(None, cx)
		.flex()
		.flex_col()
		.w_full()
		.px(px(24.))
		.pt(px(20.))
		.pb(px(24.))
		.gap(px(16.))
		.child(editor)
		.children(err_el)
		.child(footer);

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
				.child(page_title(PAGE, "instructions-title", area.label, narrow, cx))
				.child(tab_bar)
				.child(editor_sheet),
		)
		.child(corner_room::foot(cx))
		.test_support()
		.into_any_element()
}

fn draw_part_tabs(
	page: &Entity<SettingsTeachingPage>,
	parts: &[&crate::records::settings_agent::PromptSegmentRecord],
	active_part: &str,
	cx: &App,
) -> Vec<AnyElement> {
	parts
		.iter()
		.enumerate()
		.map(|(i, part)| {
			let selected = part.path == active_part;
			let path = part.path.clone();
			let switch_page = page.clone();
			let label = if part.override_text.is_some() {
				format!("{} *", part_display_name(&part.path))
			} else {
				part_display_name(&part.path).to_owned()
			};
			tab_key_bare(PAGE, &format!("part-tab-{i}"), label, selected, cx)
				.on_click(move |_, window, cx| switch_page.update(cx, |p, cx| p.switch_part(path.clone(), window, cx)))
				.into_any_element()
		})
		.collect()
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
		save_btn = save_btn.opacity(0.5);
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
