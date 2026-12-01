//! Ask's `"Try asking"` row of starter lines, the `"All ideas"` key that unfolds every group, and
//! an open chat's Ideas pop-up card.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, SharedString, TestSupportExt as _, Window, div, px};

use crate::derive::ideas::IdeaGroup;
use crate::kit::ask::PAGE;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::popup::{self, PopupControl};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::motion::glide::glide;
use crate::pages::ask::AskModel;

/// Renders `"Try asking"` and its starter lines under `NewChat`, then every group once unfolded.
pub(super) fn try_asking(model: &AskModel, two_col: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let askable = model.health.askable;
	let tokens = &cx.look().tokens;
	let head = Words::new("Try asking", Role::Section, tokens.text.two).upright().named(PAGE, "try-asking-head");

	let chips: Vec<AnyElement> = model
		.starters
		.iter()
		.enumerate()
		.map(|(at, line)| {
			let (ask, text) = (model.ask.clone(), line.clone());
			let tokens = &cx.look().tokens;
			// As wide as its words, on the idea rows' tone (`IDEA_KEY`).
			Key::new(ctl(PAGE, &format!("starter-{at}")), KeyKind::Flat)
				.fill(tokens.surface.hover)
				.max_w_full()
				.h_auto()
				.px(px(12.))
				.py(px(8.))
				.corner(tokens.radius.row)
				.child(Words::new(line.clone(), Role::Ui, tokens.text.one).named(PAGE, &format!("starter-{at}")).wraps())
				.on_click(move |_, _, cx| {
					if askable {
						ask.update(cx, |page, cx| page.send_line(text.clone(), cx));
					}
				})
				.into_any_element()
		})
		.collect();

	// "All ideas" ends the row and goes once it has unfolded every group under it.
	let open = model.all_ideas_open;
	let all_key = (!open).then(|| {
		let ask = model.ask.clone();
		keys::plain(PAGE, "all-ideas", "All ideas", cx).on_click(move |_, _, cx| ask.update(cx, |page, cx| page.open_all_ideas(cx)))
	});
	let groups = if open { idea_groups_view(model, &model.all_ideas, two_col, cx) } else { v_flex().w_full().into_any_element() };

	let row = h_flex().w_full().flex_wrap().items_center().gap(px(8.)).child(div().pr(px(8.)).child(head)).children(chips).children(all_key);
	v_flex()
		.id(reg("ask:try-asking"))
		.w_full()
		.when(!askable, |el| el.opacity(0.45))
		.child(row)
		.child(glide("ask:all-ideas", groups, window, cx))
		.test_support()
		.into_any_element()
}

/// Renders the `"Ideas"` trigger and upward `.lh-popup` card shown in an active chat's writing row.
pub(super) fn ideas_popup(model: &AskModel, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let trigger = Key::new(ctl(PAGE, "ideas"), KeyKind::Plain)
		.h(tokens.size.key)
		.px(px(12.))
		.gap(px(6.))
		.child(Icon::new(IconName::Target).size(px(14.)).text_color(tokens.text.two))
		.child(Words::new("Ideas", Role::Key, tokens.text.one).named(PAGE, "ideas"));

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

fn idea_groups_view(model: &AskModel, groups: &[IdeaGroup], two_col: bool, cx: &App) -> AnyElement {
	let askable = model.health.askable;
	let sections: Vec<AnyElement> = groups
		.iter()
		.enumerate()
		.map(|(g_idx, group)| {
			let rows = idea_rows(&model.ask, askable, (group, g_idx), (None, "fold"), cx);
			let tokens = &cx.look().tokens;
			v_flex()
				.flex_1()
				.min_w_0()
				.gap(px(6.))
				.child(Words::new(group.name.clone(), Role::Section, tokens.text.one).named(PAGE, &format!("fold-group-{g_idx}")))
				.child(v_flex().w_full().gap(px(4.)).children(rows))
				.into_any_element()
		})
		.collect();
	if two_col && sections.len() > 1 {
		let mut rows = Vec::new();
		let mut iter = sections.into_iter();
		while let Some(first) = iter.next() {
			if let Some(second) = iter.next() {
				rows.push(h_flex().w_full().items_start().gap(px(16.)).child(first).child(second).into_any_element());
			} else {
				rows.push(h_flex().w_full().items_start().gap(px(16.)).child(first).child(div().flex_1()).into_any_element());
			}
		}
		v_flex().w_full().pt(px(16.)).gap(px(16.)).children(rows).into_any_element()
	} else {
		v_flex().w_full().pt(px(16.)).gap(px(16.)).children(sections).into_any_element()
	}
}

fn idea_groups_in_popup(ask: &gpui_kit::Entity<crate::pages::ask::AskPage>, askable: bool, groups: &[IdeaGroup], control: PopupControl, cx: &App) -> AnyElement {
	let sections: Vec<AnyElement> = groups
		.iter()
		.enumerate()
		.map(|(g_idx, group)| {
			let rows = idea_rows(ask, askable, (group, g_idx), (Some(control.clone()), "pop"), cx);
			let bar_ink = cx.look().tokens.bar.ink;
			v_flex()
				.w_full()
				.gap(px(6.))
				.child(Words::new(group.name.clone(), Role::Section, bar_ink).named(PAGE, &format!("pop-group-{g_idx}")))
				.child(v_flex().w_full().gap(px(4.)).children(rows))
				.into_any_element()
		})
		.collect();
	v_flex().w_full().gap(px(14.)).children(sections).into_any_element()
}

fn idea_rows(
	ask: &gpui_kit::Entity<crate::pages::ask::AskPage>,
	askable: bool,
	(group, g_idx): (&IdeaGroup, usize),
	(control, prefix): (Option<PopupControl>, &str),
	cx: &App,
) -> Vec<AnyElement> {
	let in_popup = control.is_some();
	group
		.ideas
		.iter()
		.enumerate()
		.map(|(i_idx, idea)| {
			let tokens = &cx.look().tokens;
			let (fg, muted, tile_bg, kind) = if in_popup {
				(tokens.bar.ink, tokens.bar.muted, tokens.bar.card, KeyKind::Bar)
			} else {
				(tokens.text.one, tokens.text.two, tokens.surface.hover, KeyKind::Flat)
			};
			let tag = format!("{prefix}-idea-{g_idx}-{i_idx}");
			if let Some(needs) = &idea.needs {
				return v_flex()
					.w_full()
					.px(px(12.))
					.py(px(8.))
					.gap(px(2.))
					.rounded(tokens.radius.row)
					.bg(tile_bg)
					.child(Words::new(idea.line.clone(), Role::Ui, muted).named(PAGE, &tag).wraps())
					.child(Words::new(needs.clone(), Role::Small, muted).named(PAGE, &format!("{tag}-needs")).wraps())
					.into_any_element();
			}
			let (ask, line, control): (_, SharedString, _) = (ask.clone(), idea.line.clone(), control.clone());
			Key::new(ctl(PAGE, &tag), kind)
				.fill(tile_bg)
				.w_full()
				.min_h(px(36.))
				.px(px(12.))
				.py(px(6.))
				.corner(tokens.radius.row)
				.child(Words::new(idea.line.clone(), Role::Ui, fg).named(PAGE, &tag).wraps())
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
