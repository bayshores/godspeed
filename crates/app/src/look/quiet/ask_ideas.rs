//! Quiet's "Try asking" starter chips, "All ideas" collapsible fold, and active-chat Ideas pop-up
//! card on the Ask page.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, SharedString, TestSupportExt as _, Window, div, px};

use crate::derive::ideas::IdeaGroup;
use crate::kit::ask::PAGE;
use crate::kit::fold::{FoldSpec, fold};
use crate::kit::keys::{Key, KeyKind};
use crate::kit::popup::{self, PopupControl};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::pages::ask::AskModel;

/// Renders the "Try asking" starter chips and collapsible "All ideas" section under `NewChat`.
pub(super) fn try_asking(model: &AskModel, window: &mut Window, cx: &mut App) -> AnyElement {
	let askable = model.health.askable;
	let tokens = &cx.look().tokens;
	let head = Words::new("Try asking", Role::Section, tokens.text.three).named(PAGE, "try-asking-head");

	let chips: Vec<AnyElement> = model
		.starters
		.iter()
		.enumerate()
		.map(|(at, line)| {
			let (ask, text) = (model.ask.clone(), line.clone());
			let tokens = &cx.look().tokens;
			Key::new(ctl(PAGE, &format!("starter-{at}")), KeyKind::Plain)
				.max_w_full()
				.min_h(tokens.size.key)
				.px(px(12.))
				.py(px(6.))
				.child(Words::new(line.clone(), Role::Ui, tokens.text.one).named(PAGE, &format!("starter-{at}")).wraps())
				.on_click(move |_, _, cx| {
					if askable {
						ask.update(cx, |page, cx| page.send_line(text.clone(), cx));
					}
				})
				.into_any_element()
		})
		.collect();

	let groups_body = idea_groups_view(model, &model.all_ideas, None, "fold", cx);
	let ask_fold = model.ask.clone();
	let all_fold = fold(
		FoldSpec {
			page: PAGE,
			thing: "all-ideas".into(),
			motion_key: "ask:all-ideas".into(),
			title: "All ideas".into(),
			count: None,
			open: model.all_ideas_open,
		},
		groups_body,
		move |_, _, cx| ask_fold.update(cx, |page, cx| page.toggle_all_ideas(cx)),
		window,
		cx,
	);

	v_flex()
		.id(reg("ask:try-asking"))
		.w_full()
		.gap(px(10.))
		.when(!askable, |el| el.opacity(0.45))
		.child(head)
		.child(h_flex().w_full().flex_wrap().gap(px(8.)).children(chips))
		.child(all_fold)
		.test_support()
		.into_any_element()
}

/// Renders the "Ideas" trigger and upward pop-up card shown in an active chat's writing row.
pub(super) fn ideas_popup(model: &AskModel, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let trigger = Key::new(ctl(PAGE, "ideas"), KeyKind::Flat)
		.h(tokens.size.key)
		.px(px(8.))
		.gap(px(6.))
		.child(Icon::new(IconName::Target).size(px(14.)).text_color(tokens.text.two))
		.child(Words::new("Ideas", Role::Key, tokens.text.two).named(PAGE, "ideas"));

	let groups = model.all_ideas.clone();
	let ask = model.ask.clone();
	let askable = model.health.askable;
	popup::card(
		"ask-ideas",
		trigger,
		Anchor::BottomLeft,
		move |control, _, cx| {
			let body = idea_groups_in_popup(&ask, askable, &groups, control, cx);
			div().id(reg("ask:ideas-scroll")).w_full().max_h(px(360.)).overflow_y_scroll().child(body).test_support().into_any_element()
		},
		window,
		cx,
	)
}

fn idea_groups_view(model: &AskModel, groups: &[IdeaGroup], control: Option<PopupControl>, prefix: &str, cx: &App) -> AnyElement {
	let askable = model.health.askable;
	let sections: Vec<AnyElement> = groups
		.iter()
		.enumerate()
		.map(|(g_idx, group)| {
			let rows = idea_rows(&model.ask, askable, group, g_idx, control.clone(), prefix, cx);
			let tokens = &cx.look().tokens;
			v_flex()
				.w_full()
				.gap(px(4.))
				.child(Words::new(group.name.clone(), Role::Section, tokens.text.three).named(PAGE, &format!("{prefix}-group-{g_idx}")))
				.children(rows)
				.into_any_element()
		})
		.collect();
	v_flex().w_full().pt(px(8.)).gap(px(14.)).children(sections).into_any_element()
}

fn idea_groups_in_popup(ask: &gpui_kit::Entity<crate::pages::ask::AskPage>, askable: bool, groups: &[IdeaGroup], control: PopupControl, cx: &App) -> AnyElement {
	let sections: Vec<AnyElement> = groups
		.iter()
		.enumerate()
		.map(|(g_idx, group)| {
			let rows = idea_rows(ask, askable, group, g_idx, Some(control.clone()), "pop", cx);
			let tokens = &cx.look().tokens;
			v_flex()
				.w_full()
				.gap(px(4.))
				.child(Words::new(group.name.clone(), Role::Section, tokens.text.three).named(PAGE, &format!("pop-group-{g_idx}")))
				.children(rows)
				.into_any_element()
		})
		.collect();
	v_flex().w_full().gap(px(12.)).children(sections).into_any_element()
}

fn idea_rows(
	ask: &gpui_kit::Entity<crate::pages::ask::AskPage>,
	askable: bool,
	group: &IdeaGroup,
	g_idx: usize,
	control: Option<PopupControl>,
	prefix: &str,
	cx: &App,
) -> Vec<AnyElement> {
	group
		.ideas
		.iter()
		.enumerate()
		.map(|(i_idx, idea)| {
			let tokens = &cx.look().tokens;
			let tag = format!("{prefix}-idea-{g_idx}-{i_idx}");
			if let Some(needs) = &idea.needs {
				return h_flex()
					.w_full()
					.px(px(8.))
					.py(px(6.))
					.gap(px(8.))
					.flex_wrap()
					.items_baseline()
					.child(Words::new(idea.line.clone(), Role::Ui, tokens.text.three).named(PAGE, &tag).wraps())
					.child(Words::new(needs.clone(), Role::Ui, tokens.text.three).named(PAGE, &format!("{tag}-needs")).wraps())
					.into_any_element();
			}
			let (ask, line, control): (_, SharedString, _) = (ask.clone(), idea.line.clone(), control.clone());
			Key::new(ctl(PAGE, &tag), KeyKind::Flat)
				.w_full()
				.min_h(px(32.))
				.px(px(8.))
				.py(px(4.))
				.child(Words::new(idea.line.clone(), Role::Ui, tokens.text.one).named(PAGE, &tag).wraps())
				.on_click(move |_, window, cx| {
					if let Some(ctrl) = &control {
						ctrl.close(window, cx);
					}
					if askable {
						ask.update(cx, |page, cx| page.send_line(line.clone(), cx));
					}
				})
				.into_any_element()
		})
		.collect()
}
