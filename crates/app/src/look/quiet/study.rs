//! Quiet's Study page (`/new`): `< Progress` back link, "What do you want to study?" title, and a
//! responsive 2-column layout (`Wide`/`VeryWide`: TopicBox + ErrorLine + Suggested on left, Coming
//! up deadlines on right; `Narrow`/`Medium`: single column), plus the "Start from facts" dialog.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Hsla, SharedString, TestSupportExt as _, Window, div, px};

use crate::derive::study_suggestions::{COMING_UP_ROWS, Suggestion, suggestion_line};
use crate::frame::go_to;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::meters::{meter, status_color};
use crate::kit::scroll_edges::with_edge_fades;
use crate::kit::study_page::facts_picker::facts_picker_dialog;
use crate::kit::study_page::topic_box::topic_box;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::compose::{Room, Width};
use crate::pages::study::{StudyDeadlineRow, StudyModel, StudyPage};
use crate::pages::{Place, SpacePage};

const MAX_PAGE: f32 = 1120.;

/// Renders Quiet's Study page for `room`.
pub(crate) fn study(model: &StudyModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	model.page.update(cx, |page, cx| page.prune_picker(window, cx));
	let scroll = model.page.read(cx).scroll.clone();
	let (error, busy_on) = {
		let start = model.frame.read(cx).lesson_start_state();
		(start.error.clone(), start.busy_on.clone())
	};

	let tokens = &cx.look().tokens;
	let side = tokens.space.page_side.at(room.width);
	let two_col = matches!(room.width, Width::Wide | Width::VeryWide) && !model.deadlines.is_empty();
	let space_color_index = model.active_space.as_ref().map(|s| s.color_index);

	let back_place = match &model.active_space {
		Some(space) => Place::Space { id: space.id.clone(), page: SpacePage::Progress },
		None => Place::Home,
	};
	let back_label = if model.active_space.is_some() { "Progress" } else { "Home" };
	let back = Key::new(ctl("study", "back"), KeyKind::Flat)
		.h(tokens.size.bar_key)
		.px(px(6.))
		.gap(px(4.))
		.child(Icon::new(IconName::ChevronLeft).size(px(14.)).text_color(tokens.text.two))
		.child(Words::new(back_label, Role::Key, tokens.text.two).named("study", "back"))
		.on_click(go_to(&model.frame, back_place, window));

	let title_role = if room.width == Width::Narrow { Role::Title } else { Role::Display };
	let head = v_flex()
		.w_full()
		.items_start()
		.gap(px(8.))
		.child(back)
		.child(Words::new("What do you want to study?", title_role, tokens.text.one).named("study", "title").wraps());

	let box_el = topic_box(model, window, cx);
	let err_color = cx.look().tokens.status.wrong;
	let err_el = error.as_ref().map(|msg| Words::new(msg.clone(), Role::Ui, err_color).named("study", "start-error").wraps());
	let suggested = (!model.suggestions.is_empty()).then(|| suggestions_card(model, busy_on.as_deref(), cx));
	let coming_up = (!model.deadlines.is_empty()).then(|| coming_up_section(model, space_color_index, busy_on.as_deref(), window, cx));

	let grid: AnyElement = if two_col {
		let left = v_flex().flex_1().min_w_0().gap(px(20.)).child(box_el).children(err_el).children(suggested);
		let right = div().flex_1().min_w_0().children(coming_up);
		h_flex().w_full().items_start().gap(px(24.)).child(left).child(right).into_any_element()
	} else {
		v_flex().w_full().gap(px(20.)).child(box_el).children(err_el).children(coming_up).children(suggested).into_any_element()
	};

	let tokens = &cx.look().tokens;
	let inner = v_flex()
		.id(reg("study:content"))
		.w_full()
		.max_w(px(MAX_PAGE))
		.mx_auto()
		.px(side)
		.pt(px(24.))
		.pb(tokens.space.section)
		.gap(px(24.))
		.child(head)
		.child(grid)
		.test_support();

	let scroll_id = ElementId::Name(format!("reg:scroll:study:{}", room.width.name()).into());
	let scrolling = div()
		.id(scroll_id)
		.size_full()
		.overflow_y_scroll()
		.track_scroll(&scroll)
		.child(inner)
		.test_support();

	let body = with_edge_fades(scrolling, &scroll, tokens.surface.page).size_full();
	let picker = facts_picker_dialog(model, window, cx);
	div().id(reg("study:page")).size_full().relative().child(body).children(picker).test_support().into_any_element()
}

fn coming_up_section(model: &StudyModel, color_index: Option<usize>, busy_on: Option<&str>, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let all_key = (model.total_deadlines > COMING_UP_ROWS)
		.then_some(model.active_space.as_ref())
		.flatten()
		.map(|space| {
			keys::quiet("study", "deadlines-all", format!("All {}", model.total_deadlines), cx)
				.on_click(go_to(&model.frame, Place::Space { id: space.id.clone(), page: SpacePage::Deadlines }, window))
		});
	let head = h_flex()
		.w_full()
		.items_center()
		.justify_between()
		.gap(px(8.))
		.child(Words::new("Coming up", Role::Section, tokens.text.one).named("study", "coming-up"))
		.children(all_key);

	let rows = model.deadlines.iter().enumerate().map(|(at, row)| deadline_card(model, row, at, color_index, busy_on, window, cx));
	v_flex().id(reg("study:coming-up")).w_full().gap(px(12.)).child(head).children(rows).test_support().into_any_element()
}

fn deadline_card(model: &StudyModel, row: &StudyDeadlineRow, at: usize, color_index: Option<usize>, busy_on: Option<&str>, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let block_bg: Hsla = match (color_index, row.pale) {
		(Some(idx), false) => tokens.spaces[idx].fill,
		(Some(idx), true) => tokens.spaces[idx].fill.opacity(0.22),
		(None, _) => tokens.surface.track,
	};
	let block_ink = if color_index.is_some() && !row.pale { tokens.text.on_main } else { tokens.text.one };
	let unit_el = (!row.count_unit.is_empty()).then(|| Words::new(row.count_unit.clone(), Role::Ui, block_ink).named("study", &format!("dl-unit-{at}")));
	let count_block = v_flex()
		.w(px(64.))
		.min_h(px(64.))
		.flex_none()
		.items_center()
		.justify_center()
		.px(px(6.))
		.py(px(8.))
		.rounded(tokens.radius.block)
		.bg(block_bg)
		.child(Words::new(row.count_num.clone(), Role::Key, block_ink).named("study", &format!("dl-num-{at}")))
		.children(unit_el);

	let name_link = Key::new(ctl("study", &format!("dl-open-{at}")), KeyKind::Flat)
		.min_w_0()
		.px(px(2.))
		.child(Words::new(row.name.clone(), Role::Section, tokens.text.one).named("study", &format!("dl-name-{at}")).cut())
		.on_click(go_to(&model.frame, Place::Deadline(row.id.clone()), window));

	let meta_text = match &row.progress_line {
		Some(progress) if !row.due_line.is_empty() => format!("{} · {progress}", row.due_line),
		Some(progress) => progress.to_string(),
		None => row.due_line.to_string(),
	};
	let meta = (!meta_text.is_empty()).then(|| Words::new(meta_text, Role::Ui, tokens.text.two).named("study", &format!("dl-meta-{at}")).wraps());
	let bar = (!row.statuses.is_empty()).then(|| {
		let idx = color_index.unwrap_or(0);
		let parts: Vec<(f32, Hsla)> = row.statuses.iter().map(|&s| (1., status_color(s, idx, cx))).collect();
		div().w_full().max_w(px(160.)).pt(px(2.)).child(meter(&format!("study-dl-{}", row.id), &parts, 1., window, cx))
	});

	let study_label = if row.has_continue { "Continue" } else { "Study" };
	let study_key = action_key(
		"study",
		&format!("dl-study-{at}"),
		study_label,
		busy_on.is_some(),
		{
			let (page, id) = (model.page.clone(), row.id.clone());
			move |cx| page.update(cx, |p, cx| p.start_deadline(id.clone(), false, cx))
		},
		cx,
	);
	let work_key = row.has_problems.then(|| {
		action_key(
			"study",
			&format!("dl-work-{at}"),
			"Work on it",
			busy_on.is_some(),
			{
				let (page, id) = (model.page.clone(), row.id.clone());
				move |cx| page.update(cx, |p, cx| p.start_deadline(id.clone(), true, cx))
			},
			cx,
		)
	});

	let words = v_flex().flex_1().min_w_0().gap(px(4.)).child(name_link).children(meta).children(bar);
	let actions = h_flex().flex_wrap().items_center().gap(px(6.)).child(study_key).children(work_key);
	let tokens = &cx.look().tokens;

	h_flex()
		.id(reg(&format!("study:dl-{at}")))
		.w_full()
		.p(px(12.))
		.gap(px(12.))
		.items_center()
		.rounded(tokens.radius.raised)
		.bg(tokens.surface.raised)
		.shadow(tokens.shadow.raised.clone())
		.child(count_block)
		.child(words)
		.child(actions)
		.test_support()
		.into_any_element()
}

fn suggestions_card(model: &StudyModel, busy_on: Option<&str>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let heading = match &model.active_space {
		Some(space) => SharedString::from(format!("Suggested for {}", space.name)),
		None => SharedString::from("Suggested"),
	};
	let rows = model.suggestions.iter().enumerate().map(|(at, item)| suggestion_row(&model.page, item, at, busy_on, cx));
	v_flex()
		.id(reg("study:suggestions"))
		.w_full()
		.p(px(16.))
		.gap(px(14.))
		.rounded(tokens.radius.raised)
		.bg(tokens.surface.raised)
		.shadow(tokens.shadow.raised.clone())
		.child(div().w_full().min_w_0().child(Words::new(heading, Role::Section, tokens.text.one).named("study", "suggestions-title").wraps()))
		.children(rows)
		.test_support()
		.into_any_element()
}

fn suggestion_row(page: &gpui_kit::Entity<StudyPage>, item: &Suggestion, at: usize, busy_on: Option<&str>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let subtitle = suggestion_line(item);
	let (title, button): (SharedString, AnyElement) = match item {
		Suggestion::Continue(lesson) => {
			let (p, chat_id) = (page.clone(), lesson.chat_id.clone());
			let btn = keys::plain("study", &format!("suggest-{at}"), "Open", cx).on_click(move |_, _, cx| p.update(cx, |page, cx| page.open_lesson(chat_id.clone(), cx))).into_any_element();
			(lesson.title.clone(), btn)
		}
		Suggestion::NextUp(file) => {
			let (p, file_id) = (page.clone(), file.file_id.clone());
			let btn = action_key("study", &format!("suggest-{at}"), "Study", busy_on.is_some(), move |cx| p.update(cx, |page, cx| page.start_file(file_id.clone(), cx)), cx);
			(file.display_name.clone(), btn)
		}
		Suggestion::Path { topic_id, name, .. } => {
			let (p, id) = (page.clone(), topic_id.clone());
			let btn = action_key("study", &format!("suggest-{at}"), "Study", busy_on.is_some(), move |cx| p.update(cx, |page, cx| page.start_path(id.clone(), cx)), cx);
			(name.clone(), btn)
		}
		Suggestion::WorkOnNext(work) => {
			let (p, id) = (page.clone(), work.topic_id.clone());
			let btn = action_key("study", &format!("suggest-{at}"), "Study", busy_on.is_some(), move |cx| p.update(cx, |page, cx| page.start_topic(id.clone(), cx)), cx);
			(work.name.clone(), btn)
		}
	};
	let words = v_flex()
		.flex_1()
		.min_w_0()
		.gap(px(2.))
		.child(Words::new(title, Role::Body, tokens.text.one).named("study", &format!("suggest-title-{at}")).cut())
		.child(Words::new(subtitle, Role::Ui, tokens.text.two).named("study", &format!("suggest-sub-{at}")).cut());
	h_flex().w_full().items_center().gap(px(12.)).child(words).child(button).into_any_element()
}

fn action_key(page: &str, thing: &str, label: &str, disabled: bool, on_press: impl Fn(&mut App) + 'static, cx: &App) -> AnyElement {
	let key = keys::plain(page, thing, label.to_owned(), cx);
	if disabled {
		div().opacity(0.5).child(key).into_any_element()
	} else {
		key.on_click(move |_, _, cx| on_press(cx)).into_any_element()
	}
}
