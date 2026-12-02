//! `v0.6.83` Study page (`/new`): `< Progress` back link above `64 px`/`44 px` Literata Light
//! `"What do you want to study?"` title in a `.lh-page` column (`max_w 1460`, `pt 40`, `gap 24`),
//! responsive 2-column layout (TopicBox + ErrorLine + Suggested `.lh-sheet` on left, Coming up
//! deadline `.lh-sheet` rows with solid space-color DotGothic16 count blocks flush on their left
//! edge on right), plus the `"Start from facts"` `.lh-popup` dialog.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Hsla, SharedString, TestSupportExt as _, Window, div, px};

use crate::kit::corner_room;
use crate::derive::study_suggestions::{COMING_UP_ROWS, Suggestion, suggestion_line};
use crate::frame::go_to;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::marks::{status_blocks, step_blocks};
use crate::kit::scroll_edges::{EndRoom, SCROLL_GUTTER, with_edge_fades_past};
use crate::kit::sheet::sheet;
use crate::kit::study_page::facts_picker::facts_picker_dialog;
use crate::kit::study_page::topic_box::topic_box;
use crate::kit::words::{Role, Words};
use crate::kit::pixel::{self, SheetEdge};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::compose::{Room, Width};
use crate::pages::study::{StudyDeadlineRow, StudyModel, StudyPage};
use crate::pages::{Place, SpacePage};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::look::fonts::display_face;

const COUNT_W: f32 = 96.;
/// The room at the page's top and over the corner card at its foot.
const STUDY_TOP: f32 = 40.;
const STUDY_FOOT: f32 = 64.;

/// Renders the `v0.6.83` Study page for `room`.
pub(crate) fn study(model: &StudyModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	model.page.update(cx, |page, cx| page.prune_picker(window, cx));
	let scroll = model.page.read(cx).scroll.clone();
	let (error, busy_on) = {
		let start = model.frame.read(cx).lesson_start_state();
		(start.error.clone(), start.busy_on.clone())
	};

	let tokens = &cx.look().tokens;
	let side = tokens.space.page_side.at(room.width);
	let narrow = room.width == Width::Narrow;
	// Wide, the box and the suggestions are the left half whether or not deadlines fill the right.
	let two_col = matches!(room.width, Width::Wide | Width::VeryWide);
	let space_color_index = model.active_space.as_ref().map(|s| s.color_index);

	let back_place = match &model.active_space {
		Some(space) => Place::Space { id: space.id.clone(), page: SpacePage::Progress },
		None => Place::Home,
	};
	let back_label = if model.active_space.is_some() { "Progress" } else { "Home" };
	let back = Key::new(ctl("study", "back"), KeyKind::Flat)
		.h(tokens.size.small_key)
		.pl(px(0.))
		.pr(px(8.))
		.gap(px(8.))
		.child(PixelIcon::new(PixelGlyph::Chevron).rotate(180).color(tokens.text.one))
		.child(Words::new(back_label, Role::Key, tokens.text.one).named("study", "back"))
		.on_click(go_to(&model.frame, back_place, window));

	let title_role = if narrow { tokens.type_.page_title_narrow } else { tokens.type_.page_title };
	let title_el = div()
		.id(ElementId::Name("txt:study:title".into()))
		.w_full()
		.font_family(display_face(title_role.size))
		.text_size(title_role.size)
		.line_height(title_role.line)
		.font_weight(title_role.weight)
		.text_color(tokens.text.one)
		.whitespace_normal()
		.child("What do you want to study?")
		.test_support();
	let head = v_flex().w_full().items_start().gap(px(10.)).child(back).child(title_el);

	let box_el = topic_box(model, window, cx);
	let err_color = cx.look().tokens.status.wrong;
	let err_el = error.as_ref().map(|msg| Words::new(msg.clone(), Role::Ui, err_color).named("study", "start-error").wraps());
	let suggested = (!model.suggestions.is_empty()).then(|| suggestions_card(model, space_color_index, busy_on.as_deref(), cx));
	let coming_up = (!model.deadlines.is_empty()).then(|| coming_up_section(model, space_color_index, room.width, busy_on.as_deref(), window, cx));

	let grid: AnyElement = if two_col {
		let left = v_flex().flex_1().min_w_0().gap(px(24.)).child(box_el).children(err_el).children(suggested);
		let right = div().flex_1().min_w_0().children(coming_up);
		h_flex().w_full().items_start().gap(px(24.)).child(left).child(right).into_any_element()
	} else {
		v_flex().w_full().gap(px(24.)).child(box_el).children(err_el).children(coming_up).children(suggested).into_any_element()
	};

	let tokens = &cx.look().tokens;
	let inner = v_flex()
		.id(reg("study:content"))
		.w_full()
		// The scrollbar's gutter beside the region comes out of the right side, so the content stays centered.
		.max_w(tokens.size.page_max_w + side * 2. - px(SCROLL_GUTTER))
		.mx_auto()
		.pl(side)
		.pr(side - px(SCROLL_GUTTER))
		.pt(px(STUDY_TOP))
		.pb(px(STUDY_FOOT))
		.gap(px(32.))
		.child(head)
		.child(grid)
		.test_support();

	let scroll_id = ElementId::Name(format!("reg:scroll:study:{}", room.width.name()).into());
	let scrolling = div().id(scroll_id).size_full().overflow_y_scroll().track_scroll(&scroll).child(inner).child(corner_room::foot(cx)).test_support();

	let room = EndRoom { top: px(STUDY_TOP), bottom: px(STUDY_FOOT) + corner_room::height(cx) };
	let body = with_edge_fades_past(scrolling, &scroll, tokens.surface.page, room).size_full();
	let picker = facts_picker_dialog(model, window, cx);
	div().id(reg("study:page")).size_full().relative().child(body).children(picker).test_support().into_any_element()
}

fn coming_up_section(model: &StudyModel, color_index: Option<usize>, width: Width, busy_on: Option<&str>, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let all_key = (model.total_deadlines > COMING_UP_ROWS)
		.then_some(model.active_space.as_ref())
		.flatten()
		.map(|space| {
			keys::quiet("study", "deadlines-all", format!("All {}", model.total_deadlines), cx)
				.h(tokens.size.small_key)
				.on_click(go_to(&model.frame, Place::Space { id: space.id.clone(), page: SpacePage::Deadlines }, window))
		});
	let head = h_flex()
		.w_full()
		.min_h(px(48.))
		.items_center()
		.justify_between()
		.gap(px(12.))
		.child(Words::new("Coming up", Role::Display, tokens.text.one).named("study", "coming-up"))
		.children(all_key);

	let stack_keys = matches!(width, Width::Narrow | Width::Wide);
	let rows = model.deadlines.iter().enumerate().map(|(at, row)| deadline_card(model, (row, at), (color_index, stack_keys, busy_on), window, cx));
	v_flex().id(reg("study:coming-up")).w_full().gap(px(16.)).child(head).children(rows).test_support().into_any_element()
}

fn count_block(row: &StudyDeadlineRow, at: usize, color_index: Option<usize>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let wash: Hsla = if tokens.is_light { gpui_kit::rgb(0xffffff).into() } else { gpui_kit::rgb(0x000000).into() };
	let block_bg: Hsla = match (color_index, row.pale) {
		(Some(idx), false) => tokens.spaces[idx].fill,
		(Some(idx), true) => tokens.spaces[idx].fill.blend(wash.opacity(0.43)),
		(None, _) => tokens.surface.track,
	};
	let block_ink = if color_index.is_some() && !row.pale { tokens.text.on_space } else { tokens.text.one };
	let num_el = div()
		.id(ElementId::Name(format!("txt:study:dl-num-{at}").into()))
		.font_family(tokens.fonts.pixel)
		.text_size(px(32.))
		.line_height(px(36.))
		.text_color(block_ink)
		.whitespace_nowrap()
		.flex_none()
		.child(row.count_num.clone())
		.test_support();
	let unit_el = (!row.count_unit.is_empty()).then(|| Words::new(row.count_unit.clone(), Role::Count, block_ink).named("study", &format!("dl-unit-{at}")));
	v_flex()
		.w(px(COUNT_W))
		.min_h(px(84.))
		.flex_none()
		.items_center()
		.justify_center()
		.px(px(8.))
		.py(px(10.))
		.relative()
		.child(pixel::sheet_edge_fill(block_bg, SheetEdge::Left))
		.child(num_el)
		.children(unit_el)
		.into_any_element()
}

fn deadline_card(
	model: &StudyModel,
	(row, at): (&StudyDeadlineRow, usize),
	(color_index, stack_keys, busy_on): (Option<usize>, bool, Option<&str>),
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let count = count_block(row, at, color_index, cx);
	let tokens = &cx.look().tokens;
	let name_link = Key::new(ctl("study", &format!("dl-open-{at}")), KeyKind::Flat)
		.min_w_0()
		.px(px(2.))
		.child(Words::new(row.name.clone(), Role::Title, tokens.text.one).named("study", &format!("dl-name-{at}")).cut())
		.on_click(go_to(&model.frame, Place::Deadline(row.id.clone()), window));

	let meta_text = match &row.progress_line {
		Some(progress) if !row.due_line.is_empty() => format!("{} · {progress}", row.due_line),
		Some(progress) => progress.to_string(),
		None => row.due_line.to_string(),
	};
	let meta = (!meta_text.is_empty()).then(|| Words::new(meta_text, Role::Ui, tokens.text.two).named("study", &format!("dl-meta-{at}")));
	// How far it is as blocks after the line (`DeadlineMarks`): its problems, or its topics.
	let marks = match row.problems {
		Some(count) => Some(step_blocks(count.done, count.total, cx)),
		None => (!row.statuses.is_empty()).then(|| status_blocks(&row.statuses, cx)),
	};
	let line = h_flex().w_full().flex_wrap().items_center().gap_x(px(14.)).gap_y(px(6.)).children(meta).children(marks);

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

	let words = v_flex().flex_1().min_w_0().gap(px(6.)).child(name_link).child(line);
	let actions = h_flex().flex_none().flex_wrap().items_center().gap(px(8.)).child(study_key).children(work_key);

	let right_body: AnyElement = if stack_keys {
		v_flex()
			.flex_1()
			.min_w_0()
			.px(px(20.))
			.py(px(14.))
			.gap(px(10.))
			.child(words)
			.child(h_flex().w_full().justify_end().child(actions))
			.into_any_element()
	} else {
		h_flex()
			.flex_1()
			.min_w_0()
			.px(px(24.))
			.py(px(14.))
			.gap(px(16.))
			.items_center()
			.child(words)
			.child(actions)
			.into_any_element()
	};

	sheet(color_index, cx)
		.id(reg(&format!("study:dl-{at}")))
		.w_full()
		.min_h(px(84.))
		.overflow_hidden()
		.flex()
		.flex_row()
		.items_stretch()
		.child(count)
		.child(right_body)
		.test_support()
		.into_any_element()
}

fn suggestions_card(model: &StudyModel, color_index: Option<usize>, busy_on: Option<&str>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let heading = match &model.active_space {
		Some(space) => SharedString::from(format!("Suggested for {}", space.name)),
		None => SharedString::from("Suggested"),
	};
	let head = h_flex()
		.w_full()
		.min_h(px(48.))
		.items_center()
		.child(div().w_full().min_w_0().child(Words::new(heading, Role::Display, tokens.text.one).named("study", "suggestions-title").wraps()));
	let rows = model.suggestions.iter().enumerate().map(|(at, item)| suggestion_row(&model.page, item, at, busy_on, cx));
	sheet(color_index, cx)
		.id(reg("study:suggestions"))
		.w_full()
		.flex()
		.flex_col()
		.pt(px(20.))
		.px(px(24.))
		.pb(px(24.))
		.gap(px(14.))
		.child(head)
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
	let blocks = match item {
		Suggestion::Continue(lesson) => lesson.blocks().map(|count| step_blocks(count.done, count.total, cx)),
		_ => None,
	};
	let line = h_flex().w_full().min_w_0().items_center().gap(px(10.)).children(blocks).child(div().flex_1().min_w_0().child(Words::new(subtitle, Role::Ui, tokens.text.two).named("study", &format!("suggest-sub-{at}")).cut()));
	let words = v_flex()
		.flex_1()
		.min_w_0()
		.gap(px(4.))
		.child(Words::new(title, Role::Section, tokens.text.one).named("study", &format!("suggest-title-{at}")).cut())
		.child(line);
	h_flex().w_full().items_center().gap(px(14.)).child(words).child(button).into_any_element()
}

fn action_key(page: &str, thing: &str, label: &str, disabled: bool, on_press: impl Fn(&mut App) + 'static, cx: &App) -> AnyElement {
	let key = keys::plain(page, thing, label.to_owned(), cx);
	if disabled {
		div().opacity(0.5).child(key).into_any_element()
	} else {
		key.on_click(move |_, _, cx| on_press(cx)).into_any_element()
	}
}
