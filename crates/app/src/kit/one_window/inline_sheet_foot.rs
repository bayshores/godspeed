//! Inline cheat sheet secondary body sections and pinned foot composer:
//! pointing banner, empty/first-make prompt, latest teacher reply, live working/approvals/error
//! cards, collapsible rules disclosure, pointed-region chip, and pinned foot composer.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::Selectable as _;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ImageSource, SharedString, TestSupportExt as _, Window, div, img, px, rgb};

use super::inline_sheet::{InlineSheetSpec, PAGE};
use crate::derive::cheat_sheet::{PointedRegion, empty_chat_line, pointed_label};
use crate::kit::glass;
use crate::kit::cheat_sheet::approvals::sheet_approval_card;
use crate::kit::cheat_sheet::chat::NEWER_NOTICE;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::lesson::figure_image::inked_image;
use crate::kit::model_key::{ModelKeySpec, model_key};
use crate::kit::pixel;
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::words::{Role, Words, in_role};
use crate::kit::writing_row::{RowKey, space_row_key};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::motion::glide::glide;
use crate::pages::cheat_sheet::CheatSheetModel;
use crate::records::cheat_sheet::{SheetMessageRecord, SheetRuleRecord, SheetStudioView};

pub(super) fn pointing_banner(model: &CheatSheetModel, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let words = model.point_error.clone().unwrap_or_else(|| SharedString::from("Click on a page to point at the part you mean"));
	let page = model.page.clone();
	let cancel = Key::new(ctl(PAGE, "point-cancel"), KeyKind::Tile)
		.h(tokens.size.bar_key)
		.px(px(10.))
		.child(Words::new("Cancel", Role::Key, tokens.text.one).named(PAGE, "point-cancel"))
		.on_click(move |_, _, cx| page.update(cx, |p, cx| p.cancel_pointing(cx)));

	h_flex()
		.id(reg("ow-sheet:pointing"))
		.w_full()
		.items_center()
		.justify_between()
		.gap(px(12.))
		.px(px(14.))
		.py(px(8.))
		.rounded(tokens.radius.row)
		.bg(tokens.surface.selected)
		.child(div().flex_1().min_w_0().child(Words::new(words, Role::Ui, tokens.text.one).named(PAGE, "pointing-hint").wraps()))
		.child(cancel)
		.test_support()
		.into_any_element()
}

pub(super) fn empty_sheet_prompt(model: &CheatSheetModel, view: &SheetStudioView, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let older = (view.older_format && view.running.is_none()).then(|| {
		let remake_page = model.page.clone();
		let remake = Key::new(ctl(PAGE, "remake"), KeyKind::Tile)
			.h(tokens.size.key)
			.px(px(14.))
			.child(Words::new("Make it again", Role::Key, tokens.text.one).named(PAGE, "remake"))
			.on_click(move |_, _, cx| remake_page.update(cx, |p, cx| p.remake_older(cx)));
		h_flex()
			.w_full()
			.flex_wrap()
			.items_center()
			.justify_between()
			.gap(px(10.))
			.p(px(14.))
			.relative()
			.child(glass::backdrop(tokens.glass.card))
			.child(
				div()
					.flex_1()
					.min_w(px(180.))
					.child(Words::new("Your sheet was made by an older godspeed and can't be shown anymore.", Role::Ui, tokens.text.one).named(PAGE, "older-copy").wraps()),
			)
			.child(remake)
	});

	v_flex()
		.id(reg("ow-sheet:empty"))
		.w_full()
		.p(px(24.))
		.gap(px(12.))
		.relative()
		.child(glass::backdrop(tokens.glass.card))
		.child(Words::new("What do you want on your cheat sheet?", Role::Display, tokens.text.one).named(PAGE, "empty-heading").wraps())
		.child(Words::new(empty_chat_line(false), Role::Body, tokens.text.two).named(PAGE, "empty-body").wraps())
		.children(older)
		.test_support()
		.into_any_element()
}

pub(super) fn latest_agent_reply(model: &CheatSheetModel, view: &SheetStudioView, cx: &App) -> Option<AnyElement> {
	let tokens = &cx.look().tokens;
	let latest = view.messages.iter().rev().find_map(|m| match m {
		SheetMessageRecord::Agent { id, text, .. } if !text.trim().is_empty() => Some((id, text)),
		_ => None,
	});
	let (id, text) = latest?;
	let body: AnyElement = if let Some(entity) = model.teacher_texts.get(id) {
		in_role(Role::Reading, tokens.text.body, cx).w_full().child(entity.clone()).into_any_element()
	} else {
		Words::new(text.clone(), Role::Reading, tokens.text.body).named(PAGE, "latest-reply").wraps().into_any_element()
	};
	Some(div().id(reg("ow-sheet:reply")).w_full().pt(px(2.)).child(body).test_support().into_any_element())
}

pub(super) fn live_status_blocks(model: &CheatSheetModel, view: &SheetStudioView, window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
	let mut out = Vec::new();
	if view.running.is_some() {
		let stop_page = model.page.clone();
		let tokens = &cx.look().tokens;
		let label = if view.current().is_some() {
			format!("{} is changing your sheet...", model.teacher)
		} else {
			format!("{} is making your sheet...", model.teacher)
		};
		let stop_btn = Key::new(ctl(PAGE, "stop"), KeyKind::Tile)
			.h(tokens.size.bar_key)
			.px(px(12.))
			.child(Words::new("Stop", Role::Key, tokens.text.one).named(PAGE, "stop"))
			.on_click(move |_, _, cx| stop_page.update(cx, |p, cx| p.stop_run(cx)));
		out.push(
			h_flex()
				.id(reg("ow-sheet:working"))
				.w_full()
				.items_center()
				.justify_between()
				.gap(px(10.))
				.px(px(14.))
				.py(px(10.))
				.relative()
				.child(glass::backdrop(tokens.glass.card))
				.child(Words::new(label, Role::Ui, tokens.text.two).named(PAGE, "working"))
				.child(stop_btn)
				.test_support()
				.into_any_element(),
		);
		for (at, approval) in view.approvals.iter().enumerate() {
			out.push(sheet_approval_card(&model.page, approval, at, window, cx));
		}
	} else if let Some(err) = &view.error {
		let retry_page = model.page.clone();
		let tokens = &cx.look().tokens;
		let retry_btn = Key::new(ctl(PAGE, "retry"), KeyKind::Tile)
			.h(tokens.size.bar_key)
			.px(px(12.))
			.child(Words::new("Try again", Role::Key, tokens.text.one).named(PAGE, "retry"))
			.on_click(move |_, _, cx| retry_page.update(cx, |p, cx| p.retry_run(cx)));
		out.push(
			v_flex()
				.id(reg("ow-sheet:failed"))
				.w_full()
				.p(px(14.))
				.gap(px(8.))
				.relative()
				.child(glass::backdrop(tokens.glass.card))
				.child(Words::new(format!("{} couldn't finish that.", model.teacher), Role::Ui, tokens.status.wrong).named(PAGE, "failed-head").wraps())
				.child(Words::new(err.clone(), Role::Ui, tokens.text.two).named(PAGE, "failed-body").wraps())
				.child(h_flex().child(retry_btn))
				.test_support()
				.into_any_element(),
		);
	}
	out
}

pub(super) fn rules_disclosure(model: &CheatSheetModel, rules: &[SheetRuleRecord], window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let toggle_page = model.page.clone();
	let toggle = Key::new(ctl(PAGE, "rules-toggle"), KeyKind::Row)
		.h(tokens.size.bar_key)
		.px(px(4.))
		.gap(px(8.))
		.aria_expanded(model.rules_open)
		.child(PixelIcon::new(PixelGlyph::Chevron).rotate(if model.rules_open { 90 } else { 0 }).size(px(12.)).color(tokens.text.three))
		.child(Words::new("This sheet's rules", Role::Ui, tokens.text.two).named(PAGE, "rules-label"))
		.child(Words::new(rules.len().to_string(), Role::Count, tokens.text.three).named(PAGE, "rules-count"))
		.on_click(move |_, _, cx| toggle_page.update(cx, |p, cx| p.toggle_rules(cx)));

	let open_list = model.rules_open.then(|| {
		let chips: Vec<AnyElement> = rules.iter().enumerate().map(|(i, rule)| rule_chip(model, i, rule, cx)).collect();
		v_flex().w_full().pt(px(8.)).gap(px(6.)).children(chips)
	});

	v_flex()
		.id(reg("ow-sheet:rules"))
		.w_full()
		.child(h_flex().w_full().child(toggle))
		.child(glide("ow-sheet:rules-glide", div().w_full().children(open_list), window, cx))
		.test_support()
		.into_any_element()
}

fn rule_chip(model: &CheatSheetModel, idx: usize, rule: &SheetRuleRecord, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let rm_page = model.page.clone();
	let text_to_remove = rule.text.clone();
	let remove = Key::new(ctl(PAGE, &format!("rule-remove-{idx}")), KeyKind::Row)
		.size(px(24.))
		.justify_center()
		.tip("Remove rule")
		.child(Icon::new(IconName::Close).size(px(12.)).text_color(tokens.text.three))
		.on_click(move |_, _, cx| rm_page.update(cx, |p, cx| p.remove_rule(text_to_remove.clone(), cx)));

	h_flex()
		.id(reg(&format!("ow-sheet:rule-{idx}")))
		.w_full()
		.items_center()
		.gap(px(8.))
		.pl(px(12.))
		.pr(px(6.))
		.py(px(6.))
		.relative()
		.child(glass::backdrop(tokens.glass.card))
		.child(div().flex_1().min_w_0().child(Words::new(rule.text.clone(), Role::Ui, tokens.text.one).named(PAGE, &format!("rule-{idx}")).wraps()))
		.child(remove)
		.test_support()
		.into_any_element()
}

pub(super) fn pinned_composer(
	spec: &InlineSheetSpec<'_>,
	view: &SheetStudioView,
	has_version: bool,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let model = spec.model;
	let ask_model = spec.ask_model;
	let mut notes: Vec<AnyElement> = Vec::new();
	let err = if view.newer {
		Some(SharedString::from(NEWER_NOTICE))
	} else {
		model.action_error.clone()
	};
	if let Some(msg) = err {
		notes.push(Words::new(msg, Role::Ui, cx.look().tokens.status.wrong).named(PAGE, "error").wraps().into_any_element());
	}
	if let Some(pointed) = &model.pointed {
		notes.push(pointed_chip(model, view, pointed, cx));
	}

	let tokens = &cx.look().tokens;
	let point_page = model.page.clone();
	let point_btn = Key::new(ctl(PAGE, "point"), KeyKind::Tile)
		.h(tokens.size.key)
		.px(px(12.))
		.gap(px(8.))
		.selected(model.pointing)
		.disabled(!has_version)
		.child(Icon::new(IconName::Target).size(px(14.)).text_color(tokens.text.two))
		.child(Words::new("Point at the sheet", Role::Key, tokens.text.one).named(PAGE, "point"))
		.on_click(move |_, _, cx| point_page.update(cx, |p, cx| p.toggle_pointing(cx)));

	let ask_m = ask_model.ask.clone();
	let ask_e = ask_model.ask.clone();
	let picker = model_key(
		ModelKeySpec {
			page: PAGE,
			models: &ask_model.models,
			current_model: ask_model.current_model_id.as_deref(),
			current_effort: ask_model.current_effort.as_deref(),
			on_pick_model: Rc::new(move |next, _, cx| ask_m.update(cx, |p, cx| p.pick_model(next, cx))),
			on_pick_effort: Rc::new(move |level, _, cx| ask_e.update(cx, |p, cx| p.pick_effort(level, cx))),
		},
		window,
		cx,
	);

	let has_approval = view.running.is_some() && !view.approvals.is_empty();
	let send_page = model.page.clone();
	let ask_btn = space_row_key(
		PAGE,
		RowKey {
			thing: "ask",
			words: format!("Ask {}", model.teacher).into(),
			bright: model.can_send && !has_approval,
			off: !model.can_send,
			on_press: Rc::new(move |_, cx| send_page.update(cx, |p, cx| p.submit_box(cx))),
		},
		Some(spec.space_color),
		window,
		cx,
	);

	let tokens = &cx.look().tokens;
	let blocked = view.running.is_some() || view.newer || model.busy_send;
	let controls = h_flex()
		.min_h(px(40.))
		.flex_none()
		.w_full()
		.min_w_0()
		.flex_wrap()
		.items_center()
		.justify_between()
		.gap_x(px(8.))
		.gap_y(px(6.))
		.child(point_btn)
		.child(h_flex().min_w_0().flex_shrink(1.).items_center().gap(px(8.)).children(picker).child(ask_btn));

	let well = div()
		.id(reg("ow-sheet:writing"))
		.relative()
		.w_full()
		.flex_none()
		.flex()
		.flex_col()
		.child(pixel::notched_backdrop(tokens.surface.hover, None))
		.pt(px(12.))
		.px(px(16.))
		.pb(px(10.))
		.gap(px(8.))
		.when(blocked, |el| el.opacity(0.6))
		.child(div().id(ctl(PAGE, "writing")).w_full().child(model.writing.clone()).test_support())
		.child(controls)
		.test_support();

	v_flex()
		.id(reg("ow-sheet:foot"))
		.w_full()
		.flex_none()
		.px(px(24.))
		.pt(px(10.))
		.pb(px(18.))
		.gap(px(8.))
		.children(notes)
		.child(well)
		.test_support()
		.into_any_element()
}

fn pointed_chip(model: &CheatSheetModel, view: &SheetStudioView, pointed: &PointedRegion, cx: &mut App) -> AnyElement {
	let corner = cx.look().tokens.radius.square;
	let thumb = (!pointed.png.is_empty()).then(|| inked_image(&pointed.png, true, cx)).flatten().map(|picture| {
		div()
			.w(px(36.))
			.h(px(24.))
			.flex_none()
			.rounded(corner)
			.bg(rgb(0xffffff))
			.overflow_hidden()
			.child(img(ImageSource::Render(picture)).size_full().rounded(corner))
	});
	let tokens = &cx.look().tokens;
	let label = format!("Pointing at {}", pointed_label(&pointed.region, view.pages_of(pointed.region.n)));
	let clear_page = model.page.clone();
	let clear_btn = Key::new(ctl(PAGE, "pointed-clear"), KeyKind::Row)
		.size(px(24.))
		.justify_center()
		.tip("Don't send the part you pointed at")
		.child(Icon::new(IconName::Close).size(px(12.)).text_color(tokens.text.two))
		.on_click(move |_, _, cx| clear_page.update(cx, |p, cx| p.clear_pointed(cx)));

	h_flex()
		.id(reg("ow-sheet:pointed-chip"))
		.max_w_full()
		.items_center()
		.gap(px(8.))
		.px(px(10.))
		.py(px(6.))
		.relative()
		.child(glass::backdrop(tokens.glass.card))
		.children(thumb)
		.child(div().flex_1().min_w_0().child(Words::new(label, Role::Ui, tokens.text.one).named(PAGE, "pointed-chip").cut()))
		.child(clear_btn)
		.test_support()
		.into_any_element()
}
