//! The rows of the teacher's sheet: what needs the learner (`needs_you`), what runs now
//! (`running`), and what the teacher did (`did`). A row that goes somewhere closes the sheet first.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ClickEvent, Div, Entity, Hsla, SharedString, TestSupportExt as _, Window, div, px};

use super::keys::{self, Key, KeyKind};
use super::popup::PopupControl;
use super::teacher_sheet::{NAME, ROW_H, ROW_PAD};
use super::teacher_sheet_flow::lines_in_rooms;
use super::words::{Role, TipPlace, Words};
use super::{ctl, glass, reg};
use crate::derive::activity::{ActivityBlob, ActivityProcess, AskedState, TimelineRow, ago_label, background_peek_line, fmt_tokens, format_elapsed, run_key};
use crate::derive::follow::safe_page;
use crate::frame::Frame;
use crate::look::ActiveLook as _;
use crate::motion::glide::glide;
use crate::pages::Place;
use crate::pages::activity::{ActivityRow, TeacherSheetModel};

/// What the rows of one model are named in, and whether they are on their way out: the rows that
/// leave are drawn from the model of the frame before, named apart from the live rows, and take no
/// press, focus or tip.
#[derive(Clone, Copy)]
struct Page {
	name: &'static str,
	leaving: bool,
}

impl Page {
	fn of(model: &TeacherSheetModel) -> Page {
		Page { name: if model.leaving { "teacher-leaving" } else { NAME }, leaving: model.leaving }
	}
}

/// What the learner did not get sent.
const NOT_SENT: &str = "It didn't go through.";

/// What waits for the learner, each row under its stable key: an ask that did not go through, a
/// chat whose turn did not, and a chat or lesson whose desk waits for an answer.
pub(super) fn needs_you(frame: &Entity<Frame>, teacher: &SharedString, model: &TeacherSheetModel, control: &PopupControl, cx: &App) -> Vec<(SharedString, AnyElement)> {
	let page = Page::of(model);
	let tokens = &cx.look().tokens;
	let (two, wrong) = (tokens.text.two, tokens.error_ink());
	let mut rows = Vec::new();
	for (at, ask) in model.waiting.unsent.iter().enumerate() {
		let (line, space) = (ask.line.clone(), ask.space_id.clone());
		let again = {
			let (frame, line, space) = (frame.clone(), line.clone(), space.clone());
			keys::plain(page.name, &format!("retry-{at}"), "Try again", cx).leaving(page.leaving).on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.ask_teacher(line.clone(), space.clone(), cx)))
		};
		let dismiss = {
			let frame = frame.clone();
			keys::close(page.name, &format!("dismiss-{at}"), cx).leaving(page.leaving).on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.forget_unsent_ask(&line, &space, cx)))
		};
		let key = format!("unsent:{}:{}", ask.space_id, ask.line);
		rows.push((key.into(), asking_tile(page, &format!("unsent-{at}"), (ask.line.clone(), NOT_SENT.into(), wrong), vec![again, dismiss], cx)));
	}
	for (id, title) in &model.waiting.failed {
		let open = keys::plain(page.name, &format!("open-{id}"), "Open", cx).leaving(page.leaving).on_click(going(control, frame, Place::SavedLesson(id.clone())));
		rows.push((format!("failed:{id}").into(), asking_tile(page, &format!("failed-chat-{id}"), (title.clone(), NOT_SENT.into(), wrong), vec![open], cx)));
	}
	for (id, title) in &model.waiting.chats {
		let answer = keys::plain(page.name, &format!("answer-{id}"), "Answer", cx).leaving(page.leaving).on_click(going(control, frame, Place::SavedLesson(id.clone())));
		rows.push((format!("waits:{id}").into(), asking_tile(page, &format!("waits-{id}"), (title.clone(), format!("{teacher} needs you").into(), two), vec![answer], cx)));
	}
	rows
}

/// What runs now, each row under its stable key: the request a key asked while the learner
/// watches, the chats and the lesson off screen the teacher works in with their steps, and the jobs
/// in the background, then the jobs that failed.
pub(super) fn running(frame: &Entity<Frame>, model: &TeacherSheetModel, control: &PopupControl, window: &mut Window, cx: &mut App) -> Vec<(SharedString, AnyElement)> {
	let page = Page::of(model);
	let mut rows = Vec::new();
	if !model.watched.is_empty() {
		rows.push(("watched".into(), watched_tile(model, page, window, cx)));
	}
	for row in model.asked_rows.iter().filter(|row| row.state == AskedState::Working) {
		rows.push((format!("asked:{}", row.id).into(), working_tile(frame, model, (&row.id, &row.title), control, window, cx)));
	}
	if let (Some(id), Some(title)) = (&model.round_chat_id, &model.round_lesson) {
		rows.push((format!("asked:{id}").into(), working_tile(frame, model, (id, title), control, window, cx)));
	}
	for blob in &model.feed.blobs {
		rows.push((format!("blob:{}", blob.id).into(), job_row(frame, model, blob, control, window, cx)));
	}
	let (one, wrong) = (cx.look().tokens.text.one, cx.look().tokens.error_ink());
	for (at, failed) in model.feed.failed.iter().enumerate() {
		rows.push((
			format!("job-failed:{at}:{}", failed.title).into(),
			v_flex()
				.w_full()
				.min_h(px(ROW_H))
				.justify_center()
				.px(px(ROW_PAD))
				.py(px(6.))
				.gap(px(2.))
				.child(line_words(page, failed.title.clone(), one, &format!("failed-{at}")))
				.child(Words::new(format!("Failed: {}", failed.error), Role::Ui, wrong).named(page.name, &format!("failed-why-{at}")).wraps())
				.into_any_element(),
		));
	}
	rows
}

/// What the teacher did, each row under its stable key: Follow's offer to go where it just changed
/// something, the chats and lessons whose reply waits, its recent changes, and the deadline due
/// soon.
pub(super) fn did(frame: &Entity<Frame>, teacher: &SharedString, model: &TeacherSheetModel, control: &PopupControl, cx: &App) -> Vec<(SharedString, AnyElement)> {
	let page = Page::of(model);
	let tokens = &cx.look().tokens;
	let (one, two) = (tokens.text.one, tokens.text.two);
	let mut rows = Vec::new();
	if let Some((label, action)) = &model.go_offer {
		let said = action.label.clone();
		let (control, frame, action) = (control.clone(), frame.clone(), action.clone());
		let go = keys::plain(page.name, "go", label.clone(), cx).leaving(page.leaving).on_click(move |_, window, cx| {
			control.close(window, cx);
			frame.update(cx, |frame, cx| frame.follow_go(action.clone(), cx));
		});
		rows.push(("offer".into(), h_flex().w_full().min_h(px(ROW_H)).px(px(ROW_PAD)).gap(px(12.)).items_center().child(line_words(page, said, two, "offer")).child(go).into_any_element()));
	}
	for lesson in &model.ready_lessons {
		let thing = format!("ready-{}", lesson.id);
		let row = row_key(page, &thing, cx).child(line_words(page, format!("{}, your turn", lesson.title), one, &thing)).on_click(going(control, frame, Place::SavedLesson(lesson.id.clone())));
		rows.push((thing.into(), row.into_any_element()));
	}
	for row in model.asked_rows.iter().filter(|row| row.state == AskedState::Replied) {
		let thing = format!("replied-{}", row.id);
		let row = row_key(page, &thing, cx).child(line_words(page, format!("{}, {teacher} replied", row.title), one, &thing)).on_click(going(control, frame, Place::SavedLesson(row.id.clone())));
		rows.push((thing.into(), row.into_any_element()));
	}
	for (at, row) in model.recent.iter().enumerate() {
		let mut said = row.label.to_string();
		if let Some(space) = &row.space {
			said.push_str(&format!(" in {space}"));
		}
		if row.times > 1 {
			said.push_str(&format!(", {} times", row.times));
		}
		let thing = format!("recent-{at}");
		let key: SharedString = format!("recent:{}:{said}", row.at_ms).into();
		let words = line_words(page, said, two, &thing);
		let ago = Words::new(ago_label(row.at_ms, model.now_ms), Role::Ui, two).named(page.name, &format!("{thing}-ago"));
		rows.push((key, if safe_page(&row.action.page).is_some() {
			let (control, frame, action) = (control.clone(), frame.clone(), row.action.clone());
			row_key(page, &thing, cx)
				.child(words)
				.child(ago)
				.on_click(move |_, window, cx| {
					control.close(window, cx);
					frame.update(cx, |frame, cx| frame.follow_go(action.clone(), cx));
				})
				.into_any_element()
		} else {
			h_flex().w_full().min_h(px(ROW_H)).px(px(ROW_PAD)).gap(px(12.)).items_center().child(words).child(ago).into_any_element()
		}));
	}
	if let Some(due) = &model.due_soon {
		let (control, frame, space) = (control.clone(), frame.clone(), due.space_id.clone());
		let row = row_key(page, "due", cx)
			.child(line_words(page, format!("{} in {}", due.name, due.space), one, "due"))
			.child(Words::new(due.left.clone(), Role::Ui, two).named(page.name, "due-left"))
			.on_click(move |_, window, cx| {
				control.close(window, cx);
				frame.update(cx, |frame, cx| frame.open_due_soon_space(space.clone(), cx));
			});
		rows.push(("due".into(), row.into_any_element()));
	}
	rows
}

/// A press that closes the sheet and takes the window to `place`.
fn going(control: &PopupControl, frame: &Entity<Frame>, place: Place) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
	let (control, frame) = (control.clone(), frame.clone());
	move |_, window, cx| {
		control.close(window, cx);
		frame.update(cx, |frame, cx| frame.go(place.clone(), cx));
	}
}

/// A row of the sheet that presses as a whole.
fn row_key(page: Page, thing: &str, cx: &App) -> Key {
	Key::new(ctl(page.name, thing), KeyKind::Row).leaving(page.leaving).w_full().min_h(px(ROW_H)).px(px(ROW_PAD)).gap(px(12.)).corner(cx.look().tokens.radius.row)
}

/// One line of a row, cut where the row ends, and whole in its tip.
fn line_words(page: Page, text: impl Into<SharedString>, tone: Hsla, thing: &str) -> Div {
	div().flex_1().min_w_0().flex().child(Words::new(text, Role::Ui, tone).named(page.name, thing).cut().tip_place(TipPlace::AboveWithin))
}

/// A tile in the sheet: a block of rows that belong together, on the sheet's card glass.
fn tile(page: Page, thing: &str, lines: Vec<AnyElement>, cx: &App) -> AnyElement {
	v_flex()
		.id(reg(&format!("{}:{thing}", page.name)))
		.relative()
		.w_full()
		.px(px(ROW_PAD))
		.py(px(6.))
		.gap(px(2.))
		.child(glass::backdrop(cx.look().tokens.glass.card))
		.children(lines)
		.test_support()
		.into_any_element()
}

/// A tile that asks the learner something: its title, what it says in `tone`, and its keys.
fn asking_tile(page: Page, thing: &str, (title, says, tone): (SharedString, SharedString, Hsla), keys: Vec<Key>, cx: &App) -> AnyElement {
	let one = cx.look().tokens.text.one;
	let words = v_flex()
		.flex_1()
		.min_w_0()
		.py(px(4.))
		.gap(px(2.))
		.child(div().w_full().min_w_0().flex().child(Words::new(title, Role::Ui, one).named(page.name, &format!("{thing}-title")).medium().cut().tip_place(TipPlace::AboveWithin)))
		.child(Words::new(says, Role::Ui, tone).named(page.name, &format!("{thing}-says")).wraps());
	tile(page, thing, vec![h_flex().w_full().gap(px(8.)).items_center().child(words).children(keys).into_any_element()], cx)
}

/// A chat or lesson the teacher works in: its title with Stop, then its steps, the newest without
/// a check while it runs. A step that comes while the tile shows opens its room, then fades in.
fn working_tile(frame: &Entity<Frame>, model: &TeacherSheetModel, (id, title): (&SharedString, &SharedString), control: &PopupControl, window: &mut Window, cx: &mut App) -> AnyElement {
	let page = Page::of(model);
	let tokens = &cx.look().tokens;
	let (one, wrong) = (tokens.text.one, tokens.error_ink());
	let stop = keys::plain(page.name, &format!("stop-{id}"), "Stop", cx).leaving(page.leaving);
	let stop = if model.stopping_talks.contains(id) {
		stop.disabled(true)
	} else {
		let (frame, id) = (frame.clone(), id.clone());
		stop.on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.stop_talk_turn(id.clone(), cx)))
	};
	let thing = format!("asked-{id}");
	let head = h_flex().w_full().min_h(px(ROW_H - 12.)).gap(px(12.)).items_center().child(line_words(page, title.clone(), one, &thing)).child(stop);
	let mut lines = vec![head.into_any_element()];
	if model.round_chat_id.as_ref() == Some(id) {
		let newest = model.round_rows.len().saturating_sub(1);
		let steps = model.round_rows.iter().enumerate().map(|(at, row)| (row.id().clone(), step_line(page, (frame, control), row, (at, at == newest), cx))).collect();
		lines.extend(lines_in_rooms(&format!("steps-{id}"), steps, page.leaving, window, cx));
	}
	if let Some(why) = model.stop_errors.get(id) {
		lines.push(Words::new(why.clone(), Role::Ui, wrong).named(page.name, &format!("stop-why-{id}")).wraps().into_any_element());
	}
	tile(page, &thing, lines, cx)
}

/// One step of the teacher's round: a check once it is done, and a change it made presses to go
/// where it made it.
fn step_line(page: Page, (frame, control): (&Entity<Frame>, &PopupControl), row: &TimelineRow, (at, live): (usize, bool), cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let tone = if live { tokens.text.one } else { tokens.text.two };
	let thing = format!("step-{at}");
	let mark = check_slot(!live, tokens.text.two);
	let words = line_words(page, row.text().clone(), tone, &thing);
	match row {
		TimelineRow::Step { .. } => h_flex().w_full().min_h(px(36.)).gap(px(12.)).items_center().child(mark).child(words).into_any_element(),
		TimelineRow::Change { action, .. } => {
			let (control, frame, action) = (control.clone(), frame.clone(), action.as_ref().clone());
			// Its lit fill reaches past the words on both sides, so they stay in line with the steps.
			Key::new(ctl(page.name, &thing), KeyKind::Row)
				.leaving(page.leaving)
				.ml(px(-6.))
				.mr(px(-6.))
				.min_h(px(ROW_H))
				.px(px(6.))
				.gap(px(12.))
				.corner(tokens.radius.row)
				.child(mark)
				.child(words)
				.on_click(move |_, window, cx| {
					control.close(window, cx);
					frame.update(cx, |frame, cx| frame.follow_go(action.clone(), cx));
				})
				.into_any_element()
		}
	}
}

/// The 16 px place for a step's check, empty while the step runs.
fn check_slot(done: bool, tone: Hsla) -> Div {
	div().size(px(16.)).flex_none().flex().items_center().justify_center().children(done.then(|| Icon::new(IconName::Check).size(px(14.)).text_color(tone)))
}

/// What a "stay and watch" key asked, and the teacher's steps on it since, each row opening its
/// room and fading in as it arrives; the newest step runs.
fn watched_tile(model: &TeacherSheetModel, page: Page, window: &mut Window, cx: &mut App) -> AnyElement {
	let newest_step = model.watched.iter().rposition(|(_, row)| matches!(row, ActivityRow::Step(_)));
	let lines: Vec<(SharedString, AnyElement)> = model
		.watched
		.iter()
		.enumerate()
		.map(|(at, (number, row))| {
			let tokens = &cx.look().tokens;
			let (one, two) = (tokens.text.one, tokens.text.two);
			let thing = format!("row-{at}");
			let line = match row {
				ActivityRow::Asked { line, .. } => div().w_full().py(px(6.)).child(Words::new(line.clone(), Role::Ui, one).named(page.name, &thing).medium().wraps()).into_any_element(),
				ActivityRow::Working(sentence) => div().w_full().py(px(4.)).child(Words::new(sentence.clone(), Role::Ui, one).named(page.name, &thing).wraps()).into_any_element(),
				ActivityRow::Step(step) => {
					let live = Some(at) == newest_step;
					let words = Words::new(step.clone(), Role::Ui, if live { one } else { two }).named(page.name, &thing).wraps();
					h_flex().w_full().min_h(px(36.)).gap(px(12.)).items_center().child(check_slot(!live, two)).child(words).into_any_element()
				}
			};
			(format!("row-{number}").into(), line)
		})
		.collect();
	let lines = lines_in_rooms("watched-rows", lines, page.leaving, window, cx);
	tile(page, "watched", lines, cx)
}

/// A job in the background: what it does and how long it has run, Stop, and a press that folds
/// open what it runs on.
fn job_row(frame: &Entity<Frame>, model: &TeacherSheetModel, blob: &ActivityBlob, control: &PopupControl, window: &mut Window, cx: &mut App) -> AnyElement {
	let page = Page::of(model);
	let tokens = &cx.look().tokens;
	let (one, two, wrong, radius) = (tokens.text.one, tokens.text.two, tokens.error_ink(), tokens.radius.row);
	let open = model.open_blob.as_ref() == Some(&blob.id);
	let run = run_key(&blob.id, blob.started_at);
	let (pending, failed) = (model.abort_pending.contains(&run), model.abort_failed.contains(&run));
	let fold = {
		let (frame, id) = (frame.clone(), blob.id.clone());
		Key::new(ctl(page.name, &format!("blob-{}", blob.id)), KeyKind::Row)
			.leaving(page.leaving)
			.aria_expanded(open)
			.flex_1()
			.min_w_0()
			.min_h(px(ROW_H))
			.px(px(ROW_PAD))
			.gap(px(12.))
			.corner(radius)
			.child(line_words(page, background_peek_line(blob), one, &format!("blob-line-{}", blob.id)))
			.child(Words::new(format_elapsed(model.now_ms - blob.started_at), Role::Ui, two).named(page.name, &format!("elapsed-{}", blob.id)))
			.on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.toggle_activity_blob(id.clone(), cx)))
	};
	let stop = (blob.process != ActivityProcess::Request).then(|| {
		let stop = keys::plain(page.name, &format!("abort-{}", blob.id), "Stop", cx).leaving(page.leaving);
		if pending {
			stop.disabled(true)
		} else {
			let (frame, process, id, chat_id, started) = (frame.clone(), blob.process, blob.id.clone(), blob.chat_id.clone(), blob.started_at);
			stop.on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.abort_activity_blob(process, id.clone(), chat_id.clone(), started, cx)))
		}
	});
	let detail = if open { job_detail(page, (frame, control), (blob, pending), cx) } else { div().into_any_element() };
	let why = failed.then(|| div().px(px(ROW_PAD)).pb(px(4.)).child(Words::new("Stop didn't go through. Try again.", Role::Ui, wrong).named(page.name, &format!("abort-why-{}", blob.id))));
	v_flex()
		.w_full()
		// Stop lines up with the keys inside the boxed rows above it.
		.child(h_flex().w_full().gap(px(8.)).items_center().when(stop.is_some(), |row| row.pr(px(ROW_PAD))).child(fold).children(stop))
		.children(why)
		.child(glide(&format!("teacher-blob-{}", blob.id), detail, window, cx))
		.into_any_element()
}

/// What a job runs on, folded open under its row.
fn job_detail(page: Page, (frame, control): (&Entity<Frame>, &PopupControl), (blob, pending): (&ActivityBlob, bool), cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (one, two) = (tokens.text.one, tokens.text.two);
	let id = &blob.id;
	let doing = if blob.activity.is_empty() { blob.phase.clone() } else { Some(blob.activity.clone()) };
	let context = blob.context.map(|c| SharedString::from(format!("{} / {}", fmt_tokens(c.used), fmt_tokens(c.limit))));
	let open_lesson = (blob.opens_lesson && !blob.chat_id.is_empty()).then(|| keys::plain(page.name, &format!("blob-lesson-{id}"), "Open lesson", cx).leaving(page.leaving).on_click(going(control, frame, Place::SavedLesson(blob.chat_id.clone()))));
	v_flex()
		.id(reg(&format!("{}:blob-detail-{id}", page.name)))
		.w_full()
		.px(px(ROW_PAD))
		.pb(px(8.))
		.gap(px(4.))
		.children(doing.map(|d| Words::new(d, Role::Ui, one).named(page.name, &format!("blob-doing-{id}")).wraps()))
		.children(blob.lesson_title.clone().map(|l| fact(page, "Lesson", l, Role::Ui, &format!("blob-lesson-title-{id}"), (one, two))))
		.children(context.map(|c| fact(page, "Context", c, Role::Count, &format!("blob-context-{id}"), (one, two))))
		.children(blob.model.clone().map(|m| fact(page, "Model", m, Role::Ui, &format!("blob-model-{id}"), (one, two))))
		.children(blob.steps.map(|s| fact(page, "Steps", s.to_string().into(), Role::Count, &format!("blob-steps-{id}"), (one, two))))
		.children(open_lesson.map(|key| div().pt(px(4.)).child(key)))
		.children(pending.then(|| Words::new("Stopping…", Role::Ui, two).named(page.name, &format!("blob-wait-{id}"))))
		.test_support()
		.into_any_element()
}

/// One fact of a job's fold: its name, and its value at the row's end.
fn fact(page: Page, name: &str, value: SharedString, role: Role, thing: &str, (one, two): (Hsla, Hsla)) -> AnyElement {
	h_flex()
		.w_full()
		.gap(px(12.))
		.justify_between()
		.items_baseline()
		.child(Words::new(name, Role::Ui, two).named(page.name, &format!("{thing}-name")))
		.child(div().min_w_0().flex().child(Words::new(value, role, one).named(page.name, thing).cut().tip_place(TipPlace::AboveWithin)))
		.into_any_element()
}
