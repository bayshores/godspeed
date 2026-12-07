//! Settings → Teaching `"Space rules"` detail sheet: surfaces per-space rules alongside global
//! rules and remembered notes in one home, with a space filter, inline removal, and direct
//! rule addition.

use gpui_kit::base::Selectable as _;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, SharedString, TestSupportExt as _, Window, div, px};

use super::settings_teaching::PAGE;
use crate::derive::settings_agent::saved_day_label;
use crate::kit::chips::item_chip;
use crate::kit::field::field;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::marks::square;
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::pages::settings_teaching::SettingsTeachingPage;
use crate::records::settings_agent::{SpaceRulesRecord, TeachingSettingsView};

/// Draws the `"Space rules"` panel inside Settings → Teaching with a space filter row.
pub(crate) fn draw_space_rules(page: &Entity<SettingsTeachingPage>, view: &TeachingSettingsView, window: &mut Window, cx: &mut App) -> AnyElement {
	let (filter, rule_input, add_target, error) = {
		let s = page.read(cx);
		(s.space_filter.clone(), s.rule_input.clone(), s.active_space_rule_target(), s.error.clone())
	};
	let tokens = &cx.look().tokens;
	let filter_row = draw_space_filter_row(page, &view.space_rules, filter.as_deref(), cx);

	let visible: Vec<&SpaceRulesRecord> = match &filter {
		Some(id) if view.space_rules.iter().any(|s| &s.space_id == id) => view.space_rules.iter().filter(|s| &s.space_id == id).collect(),
		_ => view.space_rules.iter().collect(),
	};

	let body: AnyElement = if view.space_rules.is_empty() {
		Words::new("No open spaces yet. Rules for a space show up here once you add one.", Role::Body, tokens.text.three)
			.named(PAGE, "space-rules-empty")
			.wraps()
			.into_any_element()
	} else {
		let groups: Vec<AnyElement> = visible
			.iter()
			.map(|space| draw_space_group(page, space, view, cx))
			.collect();
		v_flex().w_full().gap(px(14.)).children(groups).into_any_element()
	};

	let add_block: Option<AnyElement> = if let Some(target_id) = add_target {
		let target_name = view
			.space_rules
			.iter()
			.find(|s| s.space_id == target_id)
			.map(|s| s.name.as_str())
			.unwrap_or("this space");
		let add_field = field(PAGE, "space-rule-add-input", &rule_input, None, window, cx);
		Some(
			v_flex()
				.w_full()
				.gap(px(6.))
				.pt(px(4.))
				.child(Words::new(format!("Add a rule for {target_name}"), Role::Ui, cx.look().tokens.text.two).named(PAGE, "space-rule-add-lbl"))
				.child(add_field)
				.into_any_element(),
		)
	} else if view.space_rules.len() > 1 {
		Some(
			Words::new("Pick a space above to add a rule.", Role::Ui, cx.look().tokens.text.three)
				.named(PAGE, "space-rule-pick-hint")
				.into_any_element(),
		)
	} else {
		None
	};

	let tokens = &cx.look().tokens;
	let err_el = error.map(|msg| Words::new(msg, Role::Ui, tokens.status.wrong).named(PAGE, "space-rules-error").wraps());
	sheet(None, cx)
		.id(reg("settings-teaching:space-rules"))
		.flex()
		.flex_col()
		.w_full()
		.px(px(24.))
		.pt(px(20.))
		.pb(px(24.))
		.gap(px(14.))
		.child(
			v_flex()
				.w_full()
				.gap(px(4.))
				.child(Words::new("Space rules", Role::Display, tokens.text.one).named(PAGE, "space-rules-title"))
				.child(
					Words::new("Rules that apply only to one space's lessons. You can also edit them in Edit space.", Role::Ui, tokens.text.two)
						.named(PAGE, "space-rules-about")
						.wraps(),
				),
		)
		.children(filter_row)
		.child(body)
		.children(add_block)
		.children(err_el)
		.test_support()
		.into_any_element()
}

fn draw_space_filter_row(page: &Entity<SettingsTeachingPage>, spaces: &[SpaceRulesRecord], filter: Option<&str>, cx: &App) -> Option<AnyElement> {
	if spaces.len() <= 1 {
		return None;
	}
	let tokens = &cx.look().tokens;
	let active_ink = if tokens.is_light { tokens.text.one } else { tokens.text.max };
	let all_active = filter.is_none_or(|id| !spaces.iter().any(|s| s.space_id == id));
	let all_page = page.clone();
	let all_chip = Key::new(ctl(PAGE, "space-filter-all"), KeyKind::Flat)
		.selected(all_active)
		.h(tokens.size.small_key)
		.px(px(10.))
		.child(Words::new("All spaces", Role::Key, if all_active { active_ink } else { tokens.text.two }).named(PAGE, "space-filter-all"))
		.on_click(move |_, _, cx| all_page.update(cx, |p, cx| p.select_space_filter(None, cx)));
	let all_chip = if all_active { all_chip.fill(tokens.surface.highlight) } else { all_chip };
	let space_chips = spaces.iter().map(|space| {
		let active = filter == Some(space.space_id.as_str());
		let sp_page = page.clone();
		let sp_id = space.space_id.clone();
		let chip = Key::new(ctl(PAGE, &format!("space-filter-{}", space.space_id)), KeyKind::Flat)
			.selected(active)
			.h(tokens.size.small_key)
			.px(px(10.))
			.gap(px(6.))
			.child(square(space.color_index, cx).size(px(8.)))
			.child(Words::new(space.name.clone(), Role::Key, if active { active_ink } else { tokens.text.two }).named(PAGE, &format!("space-filter-lbl-{}", space.space_id)))
			.on_click(move |_, _, cx| sp_page.update(cx, |p, cx| p.select_space_filter(Some(sp_id.clone()), cx)));
		if active { chip.fill(tokens.surface.highlight) } else { chip }
	});
	Some(h_flex().w_full().flex_wrap().items_center().gap(px(6.)).child(all_chip).children(space_chips).into_any_element())
}

fn draw_space_group(page: &Entity<SettingsTeachingPage>, space: &SpaceRulesRecord, view: &TeachingSettingsView, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let head = h_flex()
		.w_full()
		.items_center()
		.gap(px(8.))
		.child(square(space.color_index, cx).size(px(10.)))
		.child(Words::new(space.name.clone(), Role::Section, tokens.text.one).medium().named(PAGE, &format!("space-rules-name-{}", space.space_id)));
	let content: AnyElement = if space.rules.is_empty() {
		Words::new("No rules for this space yet.", Role::Ui, tokens.text.three)
			.named(PAGE, &format!("space-rules-none-{}", space.space_id))
			.into_any_element()
	} else {
		let chips: Vec<AnyElement> = space
			.rules
			.iter()
			.enumerate()
			.map(|(i, rule)| {
				let saved_at = view.saved_rule_times.get(&(space.space_id.clone(), rule.clone()));
				let saved = saved_at.map(|iso| {
					let day = SharedString::from(saved_day_label(iso));
					let words = Words::new(format!("Saved by {}", view.teacher_name), Role::Ui, tokens.text.two)
						.named(PAGE, &format!("space-rule-saved-{}-{i}", space.space_id));
					div()
						.id(ctl(PAGE, &format!("space-rule-saved-tip-{}-{i}", space.space_id)))
						.flex_none()
						.child(words)
						.tooltip(move |window, cx| Tooltip::new(day.clone()).build(window, cx))
				});
				let rm_page = page.clone();
				let sp_id = space.space_id.clone();
				let rule_rm = rule.clone();
				let rm_btn = Key::new(ctl(PAGE, &format!("space-rule-rm-{}-{i}", space.space_id)), KeyKind::Flat)
					.size(px(24.))
					.justify_center()
					.tip("Remove rule")
					.child(PixelIcon::new(PixelGlyph::Close).color(tokens.text.two))
					.on_click(move |_, _, cx| rm_page.update(cx, |p, cx| p.remove_space_rule(&sp_id, &rule_rm, cx)));
				item_chip(tokens.surface.well)
					.child(Words::new(rule.clone(), Role::Ui, tokens.text.one).named(PAGE, &format!("space-rule-text-{}-{i}", space.space_id)).wraps())
					.children(saved)
					.child(rm_btn)
					.into_any_element()
			})
			.collect();
		h_flex().w_full().flex_wrap().items_center().gap(px(6.)).children(chips).into_any_element()
	};
	v_flex().w_full().gap(px(8.)).child(head).child(content).into_any_element()
}
