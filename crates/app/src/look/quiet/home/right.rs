//! Home right column (`368 pt`): hug-content cross-space `Deadlines` card (with featured next-due
//! well, `30 pt` `Study` key, later deadline rows, and teacher gap card), separate cross-space
//! `Quick check` card, and compact `Made` card. Exports `home_right_deadlines_body` so open
//! unspaced Home chats plug the exact same content into the right column switcher.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, SharedString, TestSupportExt as _, Window, div, px};

use super::{PAGE, space_dot};
use crate::frame::{Frame, go_to};
use crate::kit::corner_room;
use crate::kit::deadline_keys::to_deadlines;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::one_window::right_column::{made_row, teacher_question_card};
use crate::kit::pixel;
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::scroll_edges::{EndRoom, with_edge_fades_past};
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::motion::glide::glide_open;
use crate::pages::Place;
use crate::pages::home::{HomeDeadline, HomeModel};

/// Renders Home's scrollable (wide) or stacked (narrow) right column wrapping
/// `home_right_deadlines_body`.
pub(super) fn home_right_column(model: &HomeModel, scrollable: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let body = home_right_deadlines_body(model, window, cx);
	if !scrollable {
		return body;
	}
	let corner_h = corner_room::height(cx);
	let page_bg = cx.look().tokens.surface.page;
	let scroller = div()
		.id(reg("scroll:ow-home-right"))
		.size_full()
		.overflow_y_scroll()
		.track_scroll(&model.right_scroll)
		.child(v_flex().w_full().pb(px(24.) + corner_h).child(body))
		.test_support();
	with_edge_fades_past(scroller, &model.right_scroll, page_bg, EndRoom { top: px(0.), bottom: corner_h })
		.size_full()
		.into_any_element()
}

/// Reusable hug-content body of Home's right column (`Deadlines`, separate `Quick check`, and
/// `Made`), also mounted inside the right switcher's `Deadlines` tab on unspaced Home chats.
pub(crate) fn home_right_deadlines_body(model: &HomeModel, window: &mut Window, cx: &mut App) -> AnyElement {
	let deadlines_card = (!model.open.is_empty() || model.featured_deadline.is_some() || !model.later_deadlines.is_empty())
		.then(|| deadlines_card(model, window, cx));
	let quick_card = quick_check_card(model, cx);
	let made_card = (!model.made.is_empty()).then(|| made_card(model, window, cx));
	let has_below = deadlines_card.is_some() || quick_card.is_some() || made_card.is_some();

	let gap_el = {
		let card = model
			.right_gap
			.as_ref()
			.map(|gap| {
				div()
					.w_full()
					.when(has_below, |d| d.pb(px(12.)))
					.child(teacher_question_card(PAGE, gap, &model.frame, cx))
					.into_any_element()
			})
			.unwrap_or_else(|| div().into_any_element());
		glide_open("ow-home-gap", model.right_gap.is_some(), card, window, cx)
	};

	let cards = has_below.then(|| {
		v_flex()
			.w_full()
			.gap(px(12.))
			.children(deadlines_card)
			.children(quick_card)
			.children(made_card)
	});

	v_flex().w_full().child(gap_el).children(cards).into_any_element()
}

fn deadlines_card(model: &HomeModel, window: &mut Window, cx: &mut App) -> AnyElement {
	let add_btn = (!model.open.is_empty()).then(|| {
		let tokens = &cx.look().tokens;
		let key = Key::new(ctl(PAGE, "add-deadline"), KeyKind::OnRaised)
			.small()
			.px(px(10.))
			.gap(px(6.))
			.aria_label("Add a deadline")
			.child(PixelIcon::new(PixelGlyph::Plus).size(px(12.)).color(tokens.text.two))
			.child(Words::new("Add", Role::Key, tokens.text.one).named(PAGE, "add-deadline"));
		to_deadlines(model, key, window, cx)
	});

	let featured = model
		.featured_deadline
		.as_ref()
		.map(|dl| featured_deadline_well(dl, &model.frame, window, cx));

	let later = (!model.later_deadlines.is_empty()).then(|| {
		let rows: Vec<AnyElement> = model
			.later_deadlines
			.iter()
			.map(|dl| later_deadline_row(dl, &model.frame, window, cx))
			.collect();
		v_flex().w_full().gap(px(2.)).children(rows)
	});

	let tokens = &cx.look().tokens;
	let empty = (featured.is_none() && later.is_none()).then(|| {
		div().px(px(6.)).child(Words::new("No deadlines yet.", Role::Ui, tokens.text.three).named(PAGE, "deadlines-empty"))
	});

	let head = h_flex()
		.w_full()
		.px(px(6.))
		.items_center()
		.justify_between()
		.gap(px(8.))
		.child(Words::new("Deadlines", Role::Section, tokens.text.one).named(PAGE, "deadlines-head"))
		.children(add_btn);

	sheet(None, cx)
		.id(reg("home:deadlines"))
		.w_full()
		.flex()
		.flex_col()
		.px(px(10.))
		.py(px(16.))
		.gap(px(10.))
		.child(head)
		.children(featured)
		.children(later)
		.children(empty)
		.test_support()
		.into_any_element()
}

fn featured_deadline_well(dl: &HomeDeadline, frame: &Entity<Frame>, window: &mut Window, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let due_color = if dl.late { tokens.status.wrong } else { tokens.text.two };

	let open_btn = Key::new(ctl(PAGE, "featured-deadline"), KeyKind::Flat)
		.on_well()
		.flex_1()
		.min_w_0()
		.px(px(4.))
		.py(px(4.))
		.gap(px(8.))
		.items_start()
		.child(div().pt(px(8.)).flex_none().child(space_dot(Some(dl.color_index), cx)))
		.child(
			v_flex()
				.flex_1()
				.min_w_0()
				.gap(px(2.))
				.child(Words::new(dl.title.clone(), Role::Ui, tokens.text.one).named(PAGE, "feat-dl-title").wraps())
				.child(Words::new(dl.due_label.clone(), Role::Count, due_color).named(PAGE, "feat-dl-due")),
		)
		.on_click(go_to(frame, Place::Deadline(dl.id.clone()), window));

	let study_frame = frame.clone();
	let (sp_id, dl_id, homework) = (dl.space_id.clone(), dl.id.clone(), dl.homework);
	let study_btn = Key::new(ctl(PAGE, "featured-study"), KeyKind::OnRaised)
		.small()
		.px(px(12.))
		.child(Words::new("Study", Role::Key, tokens.text.one).named(PAGE, "featured-study"))
		.on_click(move |_, _, cx| {
			study_frame.update(cx, |f, cx| f.start_deadline_lesson(sp_id.clone(), dl_id.clone(), homework, cx));
		});

	// `px(10)` card + `pl(2)` well + `px(4)` open_btn places the dot at `card_x + 16`, sharing
	// the exact left edge of the `Deadlines` heading and every later deadline row below it.
	h_flex()
		.id(reg("home:featured-well"))
		.relative()
		.w_full()
		.pl(px(2.))
		.pr(px(6.))
		.py(px(8.))
		.gap(px(8.))
		.items_center()
		.justify_between()
		.child(pixel::notched_backdrop(tokens.surface.well, None))
		.child(open_btn)
		.child(study_btn)
		.test_support()
		.into_any_element()
}

fn later_deadline_row(dl: &HomeDeadline, frame: &Entity<Frame>, window: &mut Window, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let spot = tokens.spaces[dl.color_index % tokens.spaces.len()].spot;
	let due_color = if dl.late { tokens.status.wrong } else { tokens.text.two };

	Key::new(ctl(PAGE, &format!("deadline-{}", dl.id)), KeyKind::Flat)
		.row_accent(spot)
		.w_full()
		.min_w_0()
		.min_h(px(34.))
		.px(px(6.))
		.py(px(5.))
		.gap(px(10.))
		.justify_between()
		.child(
			h_flex()
				.flex_1()
				.min_w_0()
				.items_center()
				.gap(px(8.))
				.child(space_dot(Some(dl.color_index), cx))
				.child(div().flex_1().min_w_0().child(Words::new(dl.title.clone(), Role::Ui, tokens.text.one).named(PAGE, &format!("dl-{}", dl.id)).wraps())),
		)
		.child(Words::new(dl.due_label.clone(), Role::Count, due_color).named(PAGE, &format!("dl-date-{}", dl.id)))
		.on_click(go_to(frame, Place::Deadline(dl.id.clone()), window))
		.into_any_element()
}

fn quick_check_card(model: &HomeModel, cx: &App) -> Option<AnyElement> {
	if model.due_reviews == 0 || model.ask_model.quick_check_open {
		return None;
	}
	let sp = model.quick_check_space.clone()?;
	let tokens = &cx.look().tokens;
	let label: SharedString = if model.due_reviews == 1 {
		SharedString::from("1 review due")
	} else {
		format!("{} reviews due", model.due_reviews).into()
	};
	let frame = model.frame.clone();
	let btn = Key::new(ctl(PAGE, "quick-check"), KeyKind::OnRaised)
		.small()
		.px(px(12.))
		.child(Words::new("Quick check", Role::Key, tokens.text.one).named(PAGE, "quick-check"))
		.on_click(move |_, _, cx| frame.update(cx, |f, cx| f.open_quick_check(sp.clone(), cx)));

	Some(
		sheet(None, cx)
			.id(reg("home:quick-check-card"))
			.w_full()
			.flex()
			.items_center()
			.justify_between()
			.gap(px(12.))
			.px(px(16.))
			.py(px(12.))
			.child(Words::new(label, Role::Ui, tokens.text.one).named(PAGE, "quick-check-due"))
			.child(btn)
			.test_support()
			.into_any_element(),
	)
}

fn made_card(model: &HomeModel, window: &mut Window, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let rows: Vec<AnyElement> = model
		.made
		.iter()
		.map(|item| made_row(PAGE, item, None, tokens.text.two, &model.frame, window, cx))
		.collect();

	sheet(None, cx)
		.id(reg("home:made"))
		.w_full()
		.flex()
		.flex_col()
		.px(px(10.))
		.py(px(16.))
		.gap(px(8.))
		.child(div().px(px(6.)).child(Words::new("Made", Role::Section, tokens.text.one).named(PAGE, "made-head")))
		.child(v_flex().w_full().gap(px(2.)).children(rows))
		.test_support()
		.into_any_element()
}
