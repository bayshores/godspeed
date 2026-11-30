//! Quiet UI for Settings → Teaching: 2-column area list (`TEACHING_AREAS` + `Remembered`) and
//! detail sheet with tool switches, Quiz style, Tavily web search, Graph toggles, custom rules
//! chips, and navigation into the full instructions panel.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::Selectable as _;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, TestSupportExt as _, Window, div, px};

use crate::derive::settings_agent::{SETTINGS_TWO_COL_MIN, TeachingAreaMeta, area_edited, saved_day_label, teaching_areas, tool_switch_label};
use crate::kit::choice::{ChoiceOption, segmented, switch};
use crate::kit::error_line::error_line;
use crate::kit::field::field;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::settings_teaching_panels::{draw_instructions, draw_remembered, draw_web_search};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::compose::Room;
use crate::pages::settings_teaching::SettingsTeachingPage;
use crate::records::Read;
use crate::records::settings_agent::{PromptSegmentRecord, TeachingSettingsView};

pub(super) const PAGE: &str = "settings-teaching";

/// Renders Settings → Teaching inside a scrolling region (or the full-page instructions editor).
#[cfg_attr(not(all(test, target_os = "macos")), expect(dead_code, reason = "mounted by the Settings shell; verified in layout_check::screens_settings_agent"))]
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
		.test_support()
		.into_any_element()
}

/// Embeddable Teaching section (2-column when `wide`, stacked when narrow).
#[cfg_attr(not(all(test, target_os = "macos")), expect(dead_code, reason = "mounted by the Settings shell; verified in layout_check::screens_settings_agent"))]
pub(crate) fn draw_section(page: &Entity<SettingsTeachingPage>, wide: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let (settings, segments, notes_count, pick) = {
		let s = page.read(cx);
		let count = s.notes.ready().map_or(0, Vec::len);
		(s.settings.clone(), s.segments.clone(), count, s.pick.clone())
	};
	let view = match settings {
		Read::Ready(v) => v,
		Read::Waiting { .. } => {
			return Words::new("Loading teaching settings...", Role::Body, cx.look().tokens.text.two).named(PAGE, "loading").into_any_element();
		}
		Read::Failed(_) => {
			let retry_page = page.clone();
			return error_line(PAGE, "load-error", "Couldn't load teaching settings.", move |_, cx| retry_page.update(cx, SettingsTeachingPage::reload), cx);
		}
	};
	let segs = segments.ready().cloned().unwrap_or_default();
	let areas = teaching_areas();
	let nav = draw_area_list(page, &areas, (&view, &segs), notes_count, &pick, wide, cx);
	let sheet = if pick == "remembered" {
		draw_remembered(page, &view.teacher_name, cx)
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
			.child(div().w(px(250.)).flex_none().child(nav))
			.child(div().flex_1().min_w_0().child(sheet))
			.test_support()
			.into_any_element()
	} else {
		v_flex()
			.id(reg("settings-teaching:stack"))
			.w_full()
			.gap(px(18.))
			.child(nav)
			.child(sheet)
			.test_support()
			.into_any_element()
	}
}

fn draw_area_list(
	page: &Entity<SettingsTeachingPage>,
	areas: &[TeachingAreaMeta],
	(view, segs): (&TeachingSettingsView, &[PromptSegmentRecord]),
	notes_count: usize,
	pick: &str,
	wide: bool,
	cx: &App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let area_rows: Vec<AnyElement> = areas
		.iter()
		.map(|area| {
			let active = pick == area.id;
			let rules = view.rules_for(area.id).len();
			let edited = area_edited(area, segs);
			let hint = match (rules, edited) {
				(0, false) => None,
				(n, false) => Some(format!("{n}")),
				(0, true) => Some("edited".to_owned()),
				(n, true) => Some(format!("{n} · edited")),
			};
			let click_page = page.clone();
			let id = area.id;
			let color = if active { tokens.text.one } else { tokens.text.two };
			Key::new(ctl(PAGE, &format!("area-{id}")), KeyKind::Flat)
				.selected(active)
				.w_full()
				.h(px(36.))
				.px(px(10.))
				.justify_between()
				.gap(px(8.))
				.child(div().flex_1().min_w_0().flex().child(Words::new(area.label, Role::Body, color).named(PAGE, &format!("area-label-{id}")).cut()))
				.children(hint.map(|h| Words::new(h, Role::Ui, tokens.text.three).named(PAGE, &format!("area-hint-{id}"))))
				.on_click(move |_, _, cx| click_page.update(cx, |p, cx| p.select_item(id, cx)))
				.into_any_element()
		})
		.collect();

	let rem_active = pick == "remembered";
	let rem_page = page.clone();
	let rem_row = Key::new(ctl(PAGE, "area-remembered"), KeyKind::Flat)
		.selected(rem_active)
		.w_full()
		.h(px(36.))
		.px(px(10.))
		.justify_between()
		.gap(px(8.))
		.child(Words::new("Remembered", Role::Body, if rem_active { tokens.text.one } else { tokens.text.two }).named(PAGE, "area-label-remembered"))
		.children((notes_count > 0).then(|| Words::new(notes_count.to_string(), Role::Ui, tokens.text.three).named(PAGE, "area-hint-remembered")))
		.on_click(move |_, _, cx| rem_page.update(cx, |p, cx| p.select_item("remembered", cx)));

	let mut list = v_flex()
		.w_full()
		.gap(px(2.))
		.children(area_rows)
		.child(div().w_full().py(px(6.)).child(div().w_full().h(px(1.)).bg(tokens.surface.track)))
		.child(rem_row);
	if !wide {
		list = list.p(px(10.)).rounded(tokens.radius.raised).bg(tokens.surface.hover);
	}
	list.into_any_element()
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

	v_flex()
		.id(reg("settings-teaching:sheet"))
		.w_full()
		.p(px(22.))
		.gap(px(20.))
		.rounded(tokens.radius.raised)
		.bg(tokens.surface.hover)
		.child(
			v_flex()
				.w_full()
				.gap(px(4.))
				.child(Words::new(area.label, Role::Section, tokens.text.one).named(PAGE, "sheet-title"))
				.child(Words::new(about, Role::Ui, tokens.text.two).named(PAGE, "sheet-about").wraps()),
		)
		.children(controls)
		.child(rules_block)
		.children(err_el)
		.child(
			v_flex()
				.w_full()
				.pt(px(12.))
				.gap(px(10.))
				.child(div().w_full().h(px(1.)).bg(tokens.surface.track))
				.child(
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
								.child(Words::new("Full instructions", Role::Body, tokens.text.one).named(PAGE, "full-title"))
								.child(
									Words::new(
										if edited { "Using your edited instructions for this area." } else { "View or customize the underlying prompt files." },
										Role::Ui,
										tokens.text.three,
									)
									.named(PAGE, "full-note")
									.wraps(),
								),
						)
						.child(edit_btn),
				),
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
	let (rule_input, editing, busy) = {
		let s = page.read(cx);
		(s.rule_input.clone(), s.editing_rule.clone(), s.busy)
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
			let saved_line = saved_at.map(|iso| format!("Saved by {}, {}", view.teacher_name, saved_day_label(iso)));
			let tokens = &cx.look().tokens;
			let rm_btn = Key::new(ctl(PAGE, &format!("rule-rm-{i}")), KeyKind::Flat)
				.size(px(26.))
				.justify_center()
				.tip("Remove rule")
				.child(Icon::new(IconName::Close).size(px(13.)).text_color(tokens.text.three))
				.on_click(move |_, _, cx| remove_page.update(cx, |p, cx| p.remove_rule(area_id, &rule_for_rm, cx)));
			let text_btn = Key::new(ctl(PAGE, &format!("rule-chip-{i}")), KeyKind::Flat)
				.flex_1()
				.min_w_0()
				.px(px(10.))
				.py(px(7.))
				.child(
					v_flex()
						.w_full()
						.gap(px(2.))
						.child(Words::new(rule.clone(), Role::Body, tokens.text.one).named(PAGE, &format!("rule-text-{i}")).wraps())
						.children(saved_line.map(|line| Words::new(line, Role::Ui, tokens.text.three).named(PAGE, &format!("rule-saved-{i}")))),
				)
				.on_click(move |_, window, cx| edit_page.update(cx, |p, cx| p.begin_edit_rule(rule_for_edit.clone(), window, cx)));
			h_flex()
				.w_full()
				.items_center()
				.gap(px(6.))
				.pr(px(4.))
				.rounded(tokens.radius.row)
				.bg(tokens.surface.page)
				.child(text_btn)
				.child(rm_btn)
				.into_any_element()
		})
		.collect();

	let add_field = field(PAGE, "rule-add-input", &rule_input, None, window, cx);
	let add_page = page.clone();
	let mut add_btn = keys::plain(PAGE, "rule-add", "Add", cx);
	if busy {
		add_btn = add_btn.opacity(0.5);
	} else {
		add_btn = add_btn.on_click(move |_, window, cx| add_page.update(cx, |p, cx| p.add_rule(area_id, window, cx)));
	}
	let tokens = &cx.look().tokens;
	v_flex()
		.w_full()
		.gap(px(10.))
		.child(Words::new("Your rules", Role::Body, tokens.text.one).named(PAGE, "rules-title"))
		.children((!chips.is_empty()).then(|| v_flex().w_full().gap(px(6.)).children(chips)))
		.child(
			h_flex()
				.w_full()
				.items_center()
				.gap(px(8.))
				.child(div().flex_1().min_w_0().child(add_field))
				.child(add_btn),
		)
		.into_any_element()
}
