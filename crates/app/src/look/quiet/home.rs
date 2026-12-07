//! One Window Home (`/`):
//! - With spaces: 3-column workspace (`296 px` open spaces with strength ramp bars,
//!   elevated middle sheet with 7-day studied line, space-colored `Continue` in that lesson's color,
//!   unified `AskPage` composer with space picker, `Earlier` across spaces + `All N sessions`, and
//!   `336 px` right column with teacher question card, featured deadline, later deadlines +
//!   `+ Add a deadline`, and `Made` across spaces).
//! - New learner (0 spaces): centered `"What do you want to study?"`,
//!   composer without space picker or `Ideas`, `"Try asking"` suggestion chips, and `"Add a folder"`
//!   plate + `"Your notes, slides or code stay where they are."`.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, SharedString, TestSupportExt as _, Window, div, px};

use crate::kit::deadline_keys::to_deadlines;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::one_window::middle_sheet::{MIDDLE_MAX_W, MiddleSheetSpec, middle_sheet, one_window_composer};
use crate::kit::one_window::right_column::{RightColumnSpec, right_column};
use crate::kit::one_window::spaces_column::spaces_column;
use crate::kit::one_window::{TWO_COL_AT, ThreeColSpec, fits_three_columns, three_column_shell};
use crate::kit::placeholder::{block, part};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::compose::Room;
use crate::pages::home::{HomeForm, HomeModel};

const PAGE: &str = "home";

const NEW_LEARNER_CHIPS: [&str; 3] = [
	"Bayes' rule for my stats midterm",
	"System design for an interview on Friday",
	"Spanish from zero",
];

pub(crate) fn home(model: &HomeModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	if model.form == HomeForm::NewLearner {
		return new_learner(model, room, window, cx);
	}

	if !matches!(model.ready, crate::records::Read::Ready(_)) {
		let body = part(
			(PAGE, "starters"),
			&model.ready,
			|cx| {
				v_flex()
					.w_full()
					.p(px(24.))
					.gap(px(20.))
					.child(block(px(460.), px(40.), cx))
					.child(block(px(640.), px(140.), cx))
			},
			|_, _, _| None,
			("Couldn't load Home.", &model.frame),
			window,
			cx,
		);
		return div()
			.id(reg(&format!("{PAGE}:{}", room.width.name())))
			.w_full()
			.child(div().id(reg("home:starters")).w_full().min_h(px(240.)).children(body).test_support())
			.test_support()
			.into_any_element();
	}

	let three_col = fits_three_columns(room.size.width);
	let two_col = room.size.width >= px(TWO_COL_AT);
	let left = model.spaces.ready().map(|rows| spaces_column(rows, three_col, &model.frame, window, cx));
	let middle = home_middle_sheet(model, two_col, window, cx);

	let add_btn = (!model.open.is_empty()).then(|| {
		let key = keys::plain_plus(PAGE, "add-deadline", "Add a deadline", cx);
		to_deadlines(model, key, window, cx)
	});

	let right = right_column(
		RightColumnSpec {
			page: PAGE,
			space_color: None,
			gap: model.right_gap.as_ref(),
			featured_deadline: model.featured_deadline.as_ref(),
			later_deadlines: &model.later_deadlines,
			add_deadline_btn: add_btn,
			made: &model.made,
			selected_sheet_id: None,
			made_actions: Vec::new(),
			frame: &model.frame,
			scroll: &model.right_scroll,
			scrollable: two_col,
			horizontal_featured: !two_col,
		},
		window,
		cx,
	);

	three_column_shell(
		ThreeColSpec {
			id: PAGE,
			room,
			left_open: true,
			left,
			middle,
			right: Some(right),
		},
		window,
		cx,
	)
}

fn home_middle_sheet(model: &HomeModel, fill_height: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let headline: SharedString = model
		.studied
		.clone()
		.unwrap_or_else(|| SharedString::from("What do you want to study?"));

	let page_toggle = model.page.clone();
	let on_toggle_earlier = Rc::new(move |_: &mut Window, cx: &mut App| {
		page_toggle.update(cx, |p, cx| {
			p.earlier.toggle(cx);
			cx.notify();
		});
	});

	let qc_frame = model.frame.clone();
	let on_quick_check = model.quick_check_space.clone().map(|sp| {
		Rc::new(move |_: &mut Window, cx: &mut App| {
			qc_frame.update(cx, |f, cx| f.open_quick_check(sp.clone(), cx));
		}) as Rc<dyn Fn(&mut Window, &mut App)>
	});

	middle_sheet(
		MiddleSheetSpec {
			page: PAGE,
			space_color: None,
			headline,
			continue_hero: model.continue_hero.as_ref(),
			due_reviews: model.due_reviews,
			on_quick_check,
			ask_model: &model.ask_model,
			show_space_picker: true,
			earlier: &model.earlier,
			total_sessions: model.total_sessions,
			earlier_expanded: model.earlier_expanded,
			earlier_expanded_at: model.earlier_expanded_at,
			show_row_space_square: true,
			on_toggle_earlier,
			frame: &model.frame,
			scroll: &model.middle_scroll,
			fill_height,
		},
		window,
		cx,
	)
}

/// Centered New Learner view: 0 spaces yet.
fn new_learner(model: &HomeModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let side = tokens.space.page_side.at(room.width);

	let narrow = matches!(room.width, crate::look::compose::Width::Narrow);
	let title = {
		let w = Words::new("What do you want to study?", Role::Mark { narrow }, tokens.text.one).named(PAGE, "new-title");
		if narrow { w.wraps() } else { w }
	};

	let composer = div().w_full().max_w(px(MIDDLE_MAX_W)).child(one_window_composer(PAGE, &model.ask_model, false, false, window, cx));
	let tokens = &cx.look().tokens;

	let chips: Vec<AnyElement> = NEW_LEARNER_CHIPS
		.iter()
		.enumerate()
		.map(|(idx, line)| {
			let ask = model.ask_model.ask.clone();
			let text = SharedString::from(*line);
			Key::new(ctl(PAGE, &format!("try-chip-{idx}")), KeyKind::Plain)
				.h(tokens.size.key)
				.px(px(14.))
				.child(Words::new(text.clone(), Role::Key, tokens.text.one).named(PAGE, &format!("try-chip-{idx}")))
				.on_click(move |_, _, cx| ask.update(cx, |p, cx| p.send_line(text.clone(), cx)))
				.into_any_element()
		})
		.collect();

	let try_block = v_flex()
		.w_full()
		.max_w(px(760.))
		.items_center()
		.gap(px(12.))
		.child(Words::new("Try asking", Role::Ui, tokens.text.two).named(PAGE, "try-asking"))
		.child(h_flex().w_full().flex_wrap().justify_center().gap(px(10.)).children(chips));

	let add_frame = model.frame.clone();
	let add_folder = Key::new(ctl(PAGE, "add-folder"), KeyKind::Plain)
		.h(tokens.size.key)
		.px(px(16.))
		.gap(px(8.))
		.child(Icon::new(IconName::Folder).size(px(15.)).text_color(tokens.text.two))
		.child(Words::new("Add a folder", Role::Key, tokens.text.one).named(PAGE, "add-folder"))
		.on_click(move |_, window, cx| add_frame.update(cx, |frame, cx| frame.open_add_space(window, cx)));

	let folder_hint = {
		let w = Words::new("Your notes, slides or code stay where they are.", Role::Ui, tokens.text.two).named(PAGE, "folder-hint");
		if narrow { w.wraps() } else { w }
	};
	let foot_row = h_flex()
		.w_full()
		.max_w(px(MIDDLE_MAX_W))
		.flex_wrap()
		.items_center()
		.justify_center()
		.gap(px(14.))
		.pt(px(8.))
		.child(add_folder)
		.child(folder_hint);

	let group = v_flex()
		.w_full()
		.max_w(px(760.))
		.items_center()
		.gap(px(24.))
		.child(div().w_full().flex().justify_center().child(title))
		.child(composer)
		.child(try_block)
		.child(foot_row);

	let inner = v_flex()
		.w_full()
		.min_h_full()
		.px(side)
		.py(px(40.))
		.items_center()
		.justify_center()
		.child(group);

	div()
		.id(reg(&format!("scroll:home:{}", room.width.name())))
		.size_full()
		.overflow_y_scroll()
		.child(inner)
		.test_support()
		.into_any_element()
}
