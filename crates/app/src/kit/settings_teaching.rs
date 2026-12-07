//! Quiet UI for Settings → Teaching: 2-column area list (`TEACHING_AREAS` + `Remembered`) and
//! detail sheet with tool switches, Quiz style, Tavily web search, Graph toggles, custom rules
//! chips, and navigation into the full instructions panel.

use std::rc::Rc;

use gpui_kit::base::Selectable as _;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, SharedString, TestSupportExt as _, Window, div, px};

use super::corner_room;
use crate::derive::settings_agent::{SETTINGS_TWO_COL_MIN, TeachingAreaMeta, area_edited, saved_day_label, teaching_areas, tool_switch_label};
use crate::kit::choice::{ChoiceOption, segmented, switch};
use crate::kit::error_line::error_line;
use crate::kit::chips::item_chip;
use crate::kit::field::field;
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::settings::settings_row;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::settings_space_rules::draw_space_rules;
use crate::kit::settings_teaching_panels::{draw_instructions, draw_remembered, draw_web_search};
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::compose::Room;
use crate::pages::settings_teaching::SettingsTeachingPage;
use crate::records::Read;
use crate::records::settings_agent::{PromptSegmentRecord, TeachingSettingsView};

pub(super) const PAGE: &str = "settings-teaching";

/// Renders Settings → Teaching inside a scrolling region (or the full-page instructions editor).
pub(crate) fn draw(page: &Entity<SettingsTeachingPage>, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	if let Some(area_id) = page.read(cx).open_instructions_area {
		return draw_instructions(page, area_id, room, window, cx);
	}
	let side = cx.look().tokens.space.page_side.at(room.width);
	let scroll = page.read(cx).scroll.clone();
	let wide = room.size.width >= px(SETTINGS_TWO_COL_MIN);
	let content = draw_section(page, wide, window, cx);
	v_flex()
		.id(reg(&format!("scroll:settings-teaching:{}", room.width.name())))
		.flex_1()
		.min_h_0()
		.w_full()
		.overflow_y_scroll()
		.track_scroll(&scroll)
		.px(side)
		.py(px(24.))
		.items_center()
		.child(div().w_full().max_w(px(960.)).child(content))
		.child(corner_room::foot(cx))
		.test_support()
		.into_any_element()
}

/// Embeddable Teaching section (2-column when `wide`, stacked when narrow).
pub(crate) fn draw_section(page: &Entity<SettingsTeachingPage>, wide: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let (settings, segments, pick) = {
		let s = page.read(cx);
		(s.settings.clone(), s.segments.clone(), s.pick.clone())
	};
	let view = match settings {
		Read::Ready(v) => v,
		Read::Waiting { .. } => {
			return Words::new("Loading teaching settings...", Role::Body, cx.look().tokens.text.two).named(PAGE, "loading").into_any_element();
		}
		Read::Failed(_) => {
			let retry_page = page.clone();
			return error_line(PAGE, "load-error", "Couldn't load teaching settings.", move |_, cx| retry_page.update(cx, SettingsTeachingPage::reload), window, cx);
		}
	};
	let segs = segments.ready().cloned().unwrap_or_default();
	let areas = teaching_areas();
	let nav = draw_area_list(page, &areas, &pick, cx);
	let detail = if pick == "remembered" {
		draw_remembered(page, &view.teacher_name, cx)
	} else if pick == "space-rules" {
		draw_space_rules(page, &view, window, cx)
	} else {
		let area = areas.iter().find(|a| a.id == pick).unwrap_or(&areas[0]);
		draw_area_sheet(page, area, &view, &segs, window, cx)
	};
	if wide {
		h_flex()
			.id(reg("settings-teaching:grid"))
			.w_full()
			.items_start()
			.gap(px(24.))
			.child(div().w(px(260.)).flex_none().child(nav))
			.child(div().flex_1().min_w_0().child(detail))
			.test_support()
			.into_any_element()
	} else {
		v_flex()
			.id(reg("settings-teaching:stack"))
			.w_full()
			.gap(px(24.))
			.child(nav)
			.child(detail)
			.test_support()
			.into_any_element()
	}
}

fn draw_area_list(page: &Entity<SettingsTeachingPage>, areas: &[TeachingAreaMeta], pick: &str, cx: &App) -> AnyElement {
	// One row per area, then Space rules and Remembered, each a word in ink, the picked one
	// medium on the highlighter.
	let rows = areas
		.iter()
		.map(|area| (area.id, area.label))
		.chain([("space-rules", "Space rules"), ("remembered", "Remembered")])
		.map(|(id, label)| {
		let tokens = &cx.look().tokens;
		let active = pick == id;
		let click_page = page.clone();
		let row_ink = if active && !tokens.is_light { tokens.text.max } else { tokens.text.one };
		let words = Words::new(label, Role::Ui, row_ink).upright().named(PAGE, &format!("area-label-{id}"));
		let row = Key::new(ctl(PAGE, &format!("area-{id}")), KeyKind::Flat)
			.selected(active)
			.w_full()
			.h_auto()
			.px(px(12.))
			.py(px(10.))
			.child(div().flex_1().min_w_0().flex().child(if active { words.medium() } else { words }.cut()))
			.on_click(move |_, _, cx| click_page.update(cx, |p, cx| p.select_item(id, cx)));
		if active { row.fill(tokens.surface.highlight) } else { row }
	});
	sheet(None, cx).flex().flex_col().w_full().p(px(8.)).children(rows).into_any_element()
}

fn draw_area_sheet(
	page: &Entity<SettingsTeachingPage>,
	area: &TeachingAreaMeta,
	view: &TeachingSettingsView,
	segs: &[PromptSegmentRecord],
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let about = area.about.replace("{teacher}", &view.teacher_name);
	let controls = draw_area_controls(page, area.id, view, window, cx);
	let rules_block = draw_rules_block(page, area.id, view, window, cx);
	let edited = area_edited(area, segs);
	let open_page = page.clone();
	let area_id = area.id;
	let edit_btn = keys::plain(PAGE, "edit-instructions", "Edit full instructions", cx)
		.on_click(move |_, window, cx| open_page.update(cx, |p, cx| p.open_instructions(area_id, window, cx)));

	let error = page.read(cx).error.clone();
	let tokens = &cx.look().tokens;
	let err_el = error.map(|msg| Words::new(msg, Role::Ui, tokens.status.wrong).named(PAGE, "error").wraps());

	// A settings card: its head, the area's line, then its rows close together.
	let full_hint = format!("What {} reads before every lesson.{}", view.teacher_name, if edited { " You changed these." } else { "" });
	sheet(None, cx)
		.id(reg("settings-teaching:sheet"))
		.flex()
		.flex_col()
		.w_full()
		.px(px(24.))
		.pt(px(20.))
		.pb(px(24.))
		.gap(px(12.))
		.child(h_flex().w_full().min_h(px(48.)).items_center().child(Words::new(area.label, Role::Display, tokens.text.one).named(PAGE, "sheet-title")))
		.child(Words::new(about, Role::Ui, tokens.text.two).named(PAGE, "sheet-about").wraps())
		.child(
			v_flex()
				.w_full()
				.children(controls)
				.child(rules_block)
				.children(err_el)
				.child(settings_row("full-instructions", "Full instructions", Some(full_hint.into()), edit_btn.into_any_element(), cx)),
		)
		.test_support()
		.into_any_element()
}

fn draw_area_controls(page: &Entity<SettingsTeachingPage>, area_id: &str, view: &TeachingSettingsView, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	match area_id {
		"questions" => {
			let picked = usize::from(view.free_recall());
			let q_page = page.clone();
			let seg = segmented(
				"quiz-style",
				PAGE,
				vec![
					ChoiceOption { id: "quiz-mc".into(), label: "Multiple choice".into() },
					ChoiceOption { id: "quiz-recall".into(), label: "Free recall".into() },
				],
				picked,
				Rc::new(move |idx, _, cx| q_page.update(cx, |p, cx| p.set_quiz_style(idx == 1, cx))),
				window,
				cx,
			);
			let tokens = &cx.look().tokens;
			Some(
				h_flex()
					.w_full()
					.items_center()
					.justify_between()
					.gap(px(12.))
					.child(
						v_flex()
							.flex_1()
							.min_w_0()
							.gap(px(2.))
							.child(Words::new("Quiz style", Role::Body, tokens.text.one).named(PAGE, "quiz-label"))
							.child(
								Words::new("How check questions ask you to answer during lessons.", Role::Ui, tokens.text.three)
									.named(PAGE, "quiz-hint")
									.wraps(),
							),
					)
					.child(seg)
					.into_any_element(),
			)
		}
		"facts" => {
			let research_on = view.tool_on("research");
			let research_row = draw_tool_switch(page, "research", research_on, "Look up current facts and documentation during research.", window, cx);
			let web_block = research_on.then(|| draw_web_search(page, window, cx));
			let build_page = page.clone();
			let build_row = draw_named_switch(
				"graph-enabled",
				"Build the graph from lessons",
				"Update your concept map automatically after each lesson.",
				view.graph_enabled,
				Rc::new(move |next, _, cx| build_page.update(cx, |p, cx| p.toggle_graph_enabled(next, cx))),
				window,
				cx,
			);
			let gt_page = page.clone();
			let gt_row = draw_named_switch(
				"graph-tools",
				"Your graph",
				&format!("Let {} read what you already know from your graph.", view.teacher_name),
				view.graph_tools_on(),
				Rc::new(move |next, _, cx| gt_page.update(cx, |p, cx| p.toggle_graph_tools(next, cx))),
				window,
				cx,
			);
			Some(v_flex().w_full().gap(px(14.)).child(research_row).children(web_block).child(build_row).child(gt_row).into_any_element())
		}
		"demos" => {
			let demo_row = draw_tool_switch(page, "demo", view.tool_on("demo"), "Interactive simulations and live examples in lessons.", window, cx);
			let visual_row = draw_tool_switch(page, "visual", view.tool_on("visual"), "Exact diagrams, plots, and step-by-step figures.", window, cx);
			Some(v_flex().w_full().gap(px(14.)).child(demo_row).child(visual_row).into_any_element())
		}
		"files" => {
			let pdf_row = draw_tool_switch(page, "pdf", view.tool_on("pdf"), "Read slides, problem sets, and textbook PDFs you drop in.", window, cx);
			Some(pdf_row)
		}
		_ => None,
	}
}

fn draw_tool_switch(page: &Entity<SettingsTeachingPage>, id: &'static str, on: bool, hint: &str, window: &mut Window, cx: &mut App) -> AnyElement {
	let p = page.clone();
	draw_named_switch(
		&format!("tool-{id}"),
		tool_switch_label(id),
		hint,
		on,
		Rc::new(move |next, _, cx| p.update(cx, |page, cx| page.toggle_tool(id, next, cx))),
		window,
		cx,
	)
}

fn draw_named_switch(
	thing: &str,
	label: &str,
	hint: &str,
	checked: bool,
	on_change: crate::kit::choice::OnToggle,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let sw = switch(PAGE, thing, checked, label.to_owned(), on_change, window, cx);
	let tokens = &cx.look().tokens;
	h_flex()
		.w_full()
		.items_center()
		.justify_between()
		.gap(px(14.))
		.child(
			v_flex()
				.flex_1()
				.min_w_0()
				.gap(px(2.))
				.child(Words::new(label.to_owned(), Role::Body, tokens.text.one).named(PAGE, &format!("{thing}-label")))
				.child(Words::new(hint.to_owned(), Role::Ui, tokens.text.three).named(PAGE, &format!("{thing}-hint")).wraps()),
		)
		.child(sw)
		.into_any_element()
}

fn draw_rules_block(page: &Entity<SettingsTeachingPage>, area_id: &'static str, view: &TeachingSettingsView, window: &mut Window, cx: &mut App) -> AnyElement {
	let rules = view.rules_for(area_id);
	let (rule_input, editing) = {
		let s = page.read(cx);
		(s.rule_input.clone(), s.editing_rule.clone())
	};
	let chips: Vec<AnyElement> = rules
		.iter()
		.enumerate()
		.map(|(i, rule)| {
			let saved_at = view.saved_rule_times.get(&(area_id.to_owned(), rule.clone()));
			if let Some((old, edit_input)) = &editing
				&& old == rule
			{
				let save_page = page.clone();
				let cancel_page = page.clone();
				let edit_field = field(PAGE, &format!("rule-edit-{i}"), edit_input, None, window, cx);
				return h_flex()
					.w_full()
					.items_center()
					.gap(px(8.))
					.child(div().flex_1().min_w_0().child(edit_field))
					.child(keys::main(PAGE, &format!("rule-save-{i}"), "Save", cx).on_click(move |_, _, cx| save_page.update(cx, |p, cx| p.save_edit_rule(area_id, cx))))
					.child(keys::quiet(PAGE, &format!("rule-cancel-{i}"), "Cancel", cx).on_click(move |_, _, cx| cancel_page.update(cx, SettingsTeachingPage::cancel_edit_rule)))
					.into_any_element();
			}
			let edit_page = page.clone();
			let remove_page = page.clone();
			let rule_for_edit = rule.clone();
			let rule_for_rm = rule.clone();
			// "Saved by" names who saved it; its day is on hover.
			let saved = saved_at.map(|iso| {
				let day = SharedString::from(saved_day_label(iso));
				let words = Words::new(format!("Saved by {}", view.teacher_name), Role::Ui, cx.look().tokens.text.two).named(PAGE, &format!("rule-saved-{i}"));
				div().id(ctl(PAGE, &format!("rule-saved-tip-{i}"))).flex_none().child(words).tooltip(move |window, cx| Tooltip::new(day.clone()).build(window, cx))
			});
			let tokens = &cx.look().tokens;
			let rm_btn = Key::new(ctl(PAGE, &format!("rule-rm-{i}")), KeyKind::Flat)
				.size(px(24.))
				.justify_center()
				.tip("Remove rule")
				.child(PixelIcon::new(PixelGlyph::Close).color(tokens.text.two))
				.on_click(move |_, _, cx| remove_page.update(cx, |p, cx| p.remove_rule(area_id, &rule_for_rm, cx)));
			let text_btn = Key::new(ctl(PAGE, &format!("rule-chip-{i}")), KeyKind::Flat)
				.min_w_0()
				.h_auto()
				.p(px(0.))
				.child(Words::new(rule.clone(), Role::Ui, tokens.text.one).named(PAGE, &format!("rule-text-{i}")).wraps())
				.on_click(move |_, window, cx| edit_page.update(cx, |p, cx| p.begin_edit_rule(rule_for_edit.clone(), window, cx)));
			item_chip(tokens.surface.well).child(text_btn).children(saved).child(rm_btn).into_any_element()
		})
		.collect();

	// Return adds the typed rule, so the field has no key of its own.
	let add_field = field(PAGE, "rule-add-input", &rule_input, None, window, cx);
	let tokens = &cx.look().tokens;
	v_flex()
		.w_full()
		.gap(px(8.))
		.py(px(12.))
		.child(Words::new("Your rules", Role::Section, tokens.text.one).medium().named(PAGE, "rules-title"))
		.child(
			v_flex()
				.w_full()
				.gap(px(6.))
				.children((!chips.is_empty()).then(|| h_flex().w_full().flex_wrap().items_center().gap(px(6.)).children(chips)))
				.child(add_field),
		)
		.into_any_element()
}
