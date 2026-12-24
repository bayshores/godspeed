//! The rows of the teacher's sheet: what needs the learner (`needs_you`), what runs now
//! (`running`), and what the teacher did (`did`). A row that goes somewhere closes the sheet first.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ClickEvent, Div, Entity, Hsla, SharedString, TestSupportExt as _, Window, div, px};

use super::changing::{Named, crossing};
use super::error_line::STOP_FAILED;
use super::keys::{self, Key, KeyKind};
use super::popup::PopupControl;
use super::teacher_sheet::{ROW_H, ROW_PAD};
use super::teacher_sheet_flow::{Builder, LINE_GAP, Rows, key_hash, lines_in_rooms};
use super::words::{Role, TipPlace, Words};
use super::{ctl, glass, reg};
use crate::derive::activity::{ActivityBlob, ActivityProcess, AskedState, TimelineRow, ago_label, background_peek_line, fmt_tokens, format_elapsed, needs_you_line, run_key};
use crate::derive::follow::safe_page;
use crate::frame::Frame;
use crate::look::ActiveLook as _;
use crate::motion::glide::glide;
use crate::pages::activity::{ActivityRow, TeacherSheetModel};

/// What the learner did not get sent.
const NOT_SENT: &str = "It didn't go through.";

/// What waits for the learner, each row under its stable key: an ask that did not go through, a
/// chat whose turn did not, and a chat or lesson whose desk waits for an answer.
pub(super) fn needs_you(out: &mut Rows, (frame, teacher): (&Entity<Frame>, &SharedString), (model, page): (&TeacherSheetModel, &Named), control: &PopupControl, cx: &App) {
	let leaving = !page.live;
	let tokens = &cx.look().tokens;
	let (two, wrong) = (tokens.text.two, tokens.error_ink());
	for (at, ask) in model.waiting.unsent.iter().enumerate() {
		out.add(format!("unsent:{}:{}", ask.space_id, ask.line), || {
			let (line, space) = (ask.line.clone(), ask.space_id.clone());
			let again = {
				let (frame, line, space) = (frame.clone(), line.clone(), space.clone());
				keys::plain(&page.page, &format!("retry-{at}"), "Try again", cx).aria_label(format!("Try again, {line}")).leaving(leaving).on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.ask_teacher(line.clone(), space.clone(), cx)))
			};
			let dismiss = {
				let frame = frame.clone();
				keys::close(&page.page, &format!("dismiss-{at}"), cx).aria_label(format!("Dismiss, {line}")).leaving(leaving).on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.forget_unsent_ask(&line, &space, cx)))
			};
			asking_tile(page, &format!("unsent-{at}"), (ask.line.clone(), NOT_SENT.into(), wrong), vec![again, dismiss], cx)
		});
	}
	for (id, title) in &model.waiting.failed {
		out.add(format!("failed:{id}"), || {
			let open = keys::plain(&page.page, &format!("open-{id}"), "Open", cx).aria_label(format!("Open, {title}")).leaving(leaving).on_click(going(control, frame, id));
			asking_tile(page, &format!("failed-chat-{id}"), (title.clone(), NOT_SENT.into(), wrong), vec![open], cx)
		});
	}
	for (id, title) in &model.waiting.chats {
		out.add(format!("waits:{id}"), || {
			let answer = keys::plain(&page.page, &format!("answer-{id}"), "Answer", cx).aria_label(format!("Answer, {title}")).leaving(leaving).on_click(going(control, frame, id));
			asking_tile(page, &format!("waits-{id}"), (title.clone(), needs_you_line(teacher), two), vec![answer], cx)
		});
	}
}

/// What runs now, each row under its stable key: the request a key asked while the learner
/// watches, the chats and the lesson off screen the teacher works in with their steps, and the jobs
/// in the background, then the jobs that failed.
pub(super) fn running(out: &mut Rows, frame: &Entity<Frame>, (model, page): (&TeacherSheetModel, &Named), control: &PopupControl, window: &mut Window, cx: &mut App) {
	if !model.watched.is_empty() {
		out.add("watched", || watched_tile(model, page, window, cx));
	}
	for row in model.asked_rows.iter().filter(|row| row.state == AskedState::Working) {
		out.add(format!("asked:{}", row.id), || working_tile(frame, (model, page), (&row.id, &row.title), control, window, cx));
	}
	if let (Some(id), Some(title)) = (&model.round_chat_id, &model.round_lesson) {
		out.add(format!("asked:{id}"), || working_tile(frame, (model, page), (id, title), control, window, cx));
	}
	for blob in &model.feed.blobs {
		out.add(format!("blob:{}", blob.id), || job_row(frame, (model, page), blob, control, window, cx));
	}
	let (one, wrong) = (cx.look().tokens.text.one, cx.look().tokens.error_ink());
	for failed in &model.feed.failed {
		out.add(format!("job-failed:{}", failed.id), || {
			v_flex()
				.w_full()
				.min_h(px(ROW_H))
				.justify_center()
				.px(px(ROW_PAD))
				.py(px(6.))
				.gap(px(LINE_GAP))
				.child(line_words(page, failed.title.clone(), one, &format!("failed-{}", failed.id)))
				.child(Words::new(format!("Failed: {}", failed.error), Role::Ui, wrong).named(&page.page, &format!("failed-why-{}", failed.id)).wraps())
				.into_any_element()
		});
	}
}

/// What the teacher did, each row under its stable key: Follow's offer to go where it just changed
/// something, the chats and lessons whose reply waits, its recent changes, and the deadline due
/// soon.
pub(super) fn did(out: &mut Rows, (frame, teacher): (&Entity<Frame>, &SharedString), (model, page): (&TeacherSheetModel, &Named), control: &PopupControl, window: &mut Window, cx: &mut App) {
	let tokens = &cx.look().tokens;
	let (one, two) = (tokens.text.one, tokens.text.two);
	if let Some((label, action)) = &model.go_offer {
		out.add("offer", || {
			let said = action.label.clone();
			let (control, frame, action) = (control.clone(), frame.clone(), action.clone());
			let go = keys::plain(&page.page, "go", label.clone(), cx).leaving(!page.live).on_click(move |_, window, cx| {
				control.close(window, cx);
				frame.update(cx, |frame, cx| frame.follow_go(action.clone(), cx));
			});
			h_flex().w_full().min_h(px(ROW_H)).px(px(ROW_PAD)).gap(px(12.)).items_center().child(line_words(page, said, two, "offer")).child(go).into_any_element()
		});
	}
	for lesson in &model.ready_lessons {
		let thing = format!("ready-{}", lesson.id);
		out.add(thing.clone(), || row_key(page, &thing, cx).child(line_words(page, format!("{}, your turn", lesson.title), one, &thing)).on_click(going(control, frame, &lesson.id)).into_any_element());
	}
	for row in model.asked_rows.iter().filter(|row| row.state == AskedState::Replied) {
		let thing = format!("replied-{}", row.id);
		out.add(thing.clone(), || row_key(page, &thing, cx).child(line_words(page, format!("{}, {teacher} replied", row.title), one, &thing)).on_click(going(control, frame, &row.id)).into_any_element());
	}
	// A row is the same row when the teacher repeats it: its words change in place, so it is keyed by
	// what stays (its label and space, and which of its kind it is counted from the oldest, so a newer
	// row coming in above never changes it), never by its newest time.
	for (at, row) in model.recent.iter().enumerate() {
		let mut said = row.label.to_string();
		if let Some(space) = &row.space {
			said.push_str(&format!(" in {space}"));
		}
		let kin = model.recent[at + 1..].iter().filter(|older| older.label == row.label && older.space == row.space).count();
		let key = format!("recent:{said}:{kin}");
		if row.times > 1 {
			said.push_str(&format!(", {} times", row.times));
		}
		let (thing, crossing_id) = (format!("recent-{at}"), format!("recent-{}", key_hash(&key)));
		out.add(key, || {
			let said = SharedString::from(said);
			let words = div().flex_1().min_w_0().flex().child(crossing(&page.page, &crossing_id, &said, |words, named| Some(named.words(Words::new(words.clone(), Role::Ui, two).cut().tip_place(TipPlace::AboveWithin), &thing)), window, cx));
			let ago = Words::new(ago_label(row.at_ms, model.now_ms), Role::Ui, two).named(&page.page, &format!("{thing}-ago"));
			if safe_page(&row.action.page).is_some() {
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
			}
		});
	}
	if let Some(due) = &model.due_soon {
		out.add("due", || {
			let (control, frame, space) = (control.clone(), frame.clone(), due.space_id.clone());
			row_key(page, "due", cx)
				.child(line_words(page, format!("{} in {}", due.name, due.space), one, "due"))
				.child(Words::new(due.left.clone(), Role::Ui, two).named(&page.page, "due-left"))
				.on_click(move |_, window, cx| {
					control.close(window, cx);
					frame.update(cx, |frame, cx| frame.open_due_soon_space(space.clone(), cx));
				})
				.into_any_element()
		});
	}
}

/// A press that closes the sheet and opens the chat `chat_id`, whose space comes back when it is
/// closed: the learner asked for it.
fn going(control: &PopupControl, frame: &Entity<Frame>, chat_id: &SharedString) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
	let (control, frame, chat_id) = (control.clone(), frame.clone(), chat_id.clone());
	move |_, window, cx| {
		control.close(window, cx);
		frame.update(cx, |frame, cx| frame.open_saved_chat(chat_id.clone(), window, cx));
	}
}

/// A row of the sheet that presses as a whole.
fn row_key(page: &Named, thing: &str, cx: &App) -> Key {
	Key::new(ctl(&page.page, thing), KeyKind::Row).leaving(!page.live).w_full().min_h(px(ROW_H)).px(px(ROW_PAD)).gap(px(12.)).corner(cx.look().tokens.radius.row)
}

/// One line of a row, cut where the row ends, and whole in its tip.
fn line_words(page: &Named, text: impl Into<SharedString>, tone: Hsla, thing: &str) -> Div {
	div().flex_1().min_w_0().flex().child(Words::new(text, Role::Ui, tone).named(&page.page, thing).cut().tip_place(TipPlace::AboveWithin))
}

/// A tile in the sheet: a block of rows that belong together, on the sheet's card glass.
fn tile(page: &Named, thing: &str, lines: Vec<AnyElement>, cx: &App) -> AnyElement {
	v_flex()
		.id(reg(&format!("{}:{thing}", page.page)))
		.relative()
		.w_full()
		.px(px(ROW_PAD))
		.py(px(6.))
		.gap(px(LINE_GAP))
		.child(glass::backdrop(cx.look().tokens.glass.card))
		.children(lines)
		.test_support()
		.into_any_element()
}

/// A tile that asks the learner something: its title, what it says in `tone`, and its keys.
fn asking_tile(page: &Named, thing: &str, (title, says, tone): (SharedString, SharedString, Hsla), keys: Vec<Key>, cx: &App) -> AnyElement {
	let one = cx.look().tokens.text.one;
	let words = v_flex()
		.flex_1()
		.min_w_0()
		.py(px(4.))
		.gap(px(2.))
		.child(div().w_full().min_w_0().flex().child(Words::new(title, Role::Ui, one).named(&page.page, &format!("{thing}-title")).medium().cut().tip_place(TipPlace::AboveWithin)))
		.child(Words::new(says, Role::Ui, tone).named(&page.page, &format!("{thing}-says")).wraps());
	tile(page, thing, vec![h_flex().w_full().gap(px(8.)).items_center().child(words).children(keys).into_any_element()], cx)
}

/// A chat or lesson the teacher works in: its title with Stop, then its steps, the newest without
/// a check while it runs, and why Stop did not go through. Each comes and goes in a room of its own.
fn working_tile(frame: &Entity<Frame>, (model, page): (&TeacherSheetModel, &Named), (id, title): (&SharedString, &SharedString), control: &PopupControl, window: &mut Window, cx: &mut App) -> AnyElement {
	let one = cx.look().tokens.text.one;
	let stop = keys::plain(&page.page, &format!("stop-{id}"), "Stop", cx).aria_label(format!("Stop, {title}"));
	let stop = if model.stopping_talks.contains(id) {
		stop.disabled(true)
	} else {
		let (frame, id) = (frame.clone(), id.clone());
		stop.on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.stop_talk_turn(id.clone(), cx)))
	};
	let thing = format!("asked-{id}");
	let head = h_flex().w_full().min_h(px(ROW_H - 12.)).gap(px(12.)).items_center().child(line_words(page, title.clone(), one, &thing)).child(stop.leaving(!page.live));
	let mut lines: Vec<(SharedString, Builder)> = Vec::new();
	if model.round_chat_id.as_ref() == Some(id) {
		let newest = model.round_rows.len().saturating_sub(1);
		for (at, row) in model.round_rows.iter().enumerate() {
			let (frame, control, row) = (frame.clone(), control.clone(), row.clone());
			lines.push((row.id().clone(), Rc::new(move |page, cx| step_line(page, (&frame, &control), &row, at == newest, cx))));
		}
	}
	if let Some(why) = model.stop_errors.get(id) {
		let (why, id) = (why.clone(), id.clone());
		lines.push(("stop-why".into(), Rc::new(move |page, cx| Words::new(why.clone(), Role::Ui, cx.look().tokens.error_ink()).named(&page.page, &format!("stop-why-{id}")).wraps().into_any_element())));
	}
	let mut shown = vec![head.into_any_element()];
	shown.extend(lines_in_rooms(&format!("steps-{id}"), LINE_GAP, lines, page, window, cx));
	tile(page, &thing, shown, cx)
}

/// One step of the teacher's round: a check once it is done, and a change it made presses to go
/// where it made it.
fn step_line(page: &Named, (frame, control): (&Entity<Frame>, &PopupControl), row: &TimelineRow, live: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let tone = if live { tokens.text.one } else { tokens.text.two };
	let thing = format!("step-{}", row.id());
	let mark = check_slot(!live, tokens.text.two);
	let words = line_words(page, row.text().clone(), tone, &thing);
	match row {
		TimelineRow::Step { .. } => h_flex().w_full().min_h(px(36.)).gap(px(12.)).items_center().child(mark).child(words).into_any_element(),
		TimelineRow::Change { action, .. } => {
			let (control, frame, action) = (control.clone(), frame.clone(), action.as_ref().clone());
			// Its lit fill reaches past the words on both sides, so they stay in line with the steps.
			Key::new(ctl(&page.page, &thing), KeyKind::Row)
				.leaving(!page.live)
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
/// room and fading in as it arrives and fading out as it goes; the newest step runs.
fn watched_tile(model: &TeacherSheetModel, page: &Named, window: &mut Window, cx: &mut App) -> AnyElement {
	let newest_step = model.watched.iter().rposition(|(_, row)| matches!(row, ActivityRow::Step(_)));
	let lines: Vec<(SharedString, Builder)> = model
		.watched
		.iter()
		.enumerate()
		.map(|(at, (number, row))| {
			let (row, thing) = (row.clone(), format!("row-{number}"));
			let build: Builder = Rc::new(move |page, cx| {
				let tokens = &cx.look().tokens;
				let (one, two) = (tokens.text.one, tokens.text.two);
				match &row {
					ActivityRow::Asked { line, .. } => div().w_full().py(px(6.)).child(Words::new(line.clone(), Role::Ui, one).named(&page.page, &thing).medium().wraps()).into_any_element(),
					ActivityRow::Working(sentence) => div().w_full().py(px(4.)).child(Words::new(sentence.clone(), Role::Ui, one).named(&page.page, &thing).wraps()).into_any_element(),
					ActivityRow::Step(step) => {
						let live = Some(at) == newest_step;
						let words = Words::new(step.clone(), Role::Ui, if live { one } else { two }).named(&page.page, &thing).wraps();
						h_flex().w_full().min_h(px(36.)).gap(px(12.)).items_center().child(check_slot(!live, two)).child(words).into_any_element()
					}
				}
			});
			(format!("row-{number}").into(), build)
		})
		.collect();
	let lines = lines_in_rooms("watched-rows", LINE_GAP, lines, page, window, cx);
	tile(page, "watched", lines, cx)
}

/// A job in the background: what it does and how long it has run, Stop, and a press that folds
/// open what it runs on.
fn job_row(frame: &Entity<Frame>, (model, page): (&TeacherSheetModel, &Named), blob: &ActivityBlob, control: &PopupControl, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (one, two, radius) = (tokens.text.one, tokens.text.two, tokens.radius.row);
	let open = model.open_blob.as_ref() == Some(&blob.id);
	let run = run_key(&blob.id, blob.started_at);
	let (pending, failed) = (model.abort_pending.contains(&run), model.abort_failed.contains(&run));
	let fold = {
		let (frame, id) = (frame.clone(), blob.id.clone());
		Key::new(ctl(&page.page, &format!("blob-{}", blob.id)), KeyKind::Row)
			.leaving(!page.live)
			.aria_expanded(open)
			.flex_1()
			.min_w_0()
			.min_h(px(ROW_H))
			.px(px(ROW_PAD))
			.gap(px(12.))
			.corner(radius)
			.child(line_words(page, background_peek_line(blob), one, &format!("blob-line-{}", blob.id)))
			.child(Words::new(format_elapsed(model.now_ms - blob.started_at), Role::Ui, two).named(&page.page, &format!("elapsed-{}", blob.id)))
			.on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.toggle_activity_blob(id.clone(), cx)))
	};
	let stop = (blob.process != ActivityProcess::Request).then(|| {
		let stop = keys::plain(&page.page, &format!("abort-{}", blob.id), "Stop", cx).aria_label(format!("Stop, {}", background_peek_line(blob)));
		let stop = if pending {
			stop.disabled(true)
		} else {
			let (frame, process, id, chat_id, started) = (frame.clone(), blob.process, blob.id.clone(), blob.chat_id.clone(), blob.started_at);
			stop.on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.abort_activity_blob(process, id.clone(), chat_id.clone(), started, cx)))
		};
		stop.leaving(!page.live)
	});
	let detail = if open { job_detail(page, (frame, control), (blob, pending), cx) } else { div().into_any_element() };
	let id = blob.id.clone();
	let why: Vec<(SharedString, Builder)> = failed
		.then(|| -> (SharedString, Builder) {
			("abort-why".into(), Rc::new(move |page, cx| div().px(px(ROW_PAD)).pb(px(4.)).child(Words::new(STOP_FAILED, Role::Ui, cx.look().tokens.error_ink()).named(&page.page, &format!("abort-why-{id}"))).into_any_element()))
		})
		.into_iter()
		.collect();
	v_flex()
		.w_full()
		// Stop lines up with the keys inside the boxed rows above it.
		.child(h_flex().w_full().gap(px(8.)).items_center().when(stop.is_some(), |row| row.pr(px(ROW_PAD))).child(fold).children(stop))
		.children(lines_in_rooms(&format!("job-{}", blob.id), 0., why, page, window, cx))
		.child(glide(&format!("teacher-blob-{}", blob.id), detail, window, cx))
		.into_any_element()
}

/// What a job runs on, folded open under its row.
fn job_detail(page: &Named, (frame, control): (&Entity<Frame>, &PopupControl), (blob, pending): (&ActivityBlob, bool), cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (one, two) = (tokens.text.one, tokens.text.two);
	let id = &blob.id;
	let doing = if blob.activity.is_empty() { blob.phase.clone() } else { Some(blob.activity.clone()) };
	let context = blob.context.map(|c| SharedString::from(format!("{} / {}", fmt_tokens(c.used), fmt_tokens(c.limit))));
	let open_lesson = (blob.opens_lesson && !blob.chat_id.is_empty()).then(|| keys::plain(&page.page, &format!("blob-lesson-{id}"), "Open lesson", cx).aria_label(blob.lesson_title.as_ref().map_or_else(|| "Open lesson".to_owned(), |title| format!("Open lesson, {title}"))).leaving(!page.live).on_click(going(control, frame, &blob.chat_id)));
	v_flex()
		.id(reg(&format!("{}:blob-detail-{id}", page.page)))
		.w_full()
		.px(px(ROW_PAD))
		.pb(px(8.))
		.gap(px(4.))
		.children(doing.map(|d| Words::new(d, Role::Ui, one).named(&page.page, &format!("blob-doing-{id}")).wraps()))
		.children(blob.lesson_title.clone().map(|l| fact(page, "Lesson", l, Role::Ui, &format!("blob-lesson-title-{id}"), (one, two))))
		.children(context.map(|c| fact(page, "Context", c, Role::Count, &format!("blob-context-{id}"), (one, two))))
		.children(blob.model.clone().map(|m| fact(page, "Model", m, Role::Ui, &format!("blob-model-{id}"), (one, two))))
		.children(blob.steps.map(|s| fact(page, "Steps", s.to_string().into(), Role::Count, &format!("blob-steps-{id}"), (one, two))))
		.children(open_lesson.map(|key| div().pt(px(4.)).child(key)))
		.children(pending.then(|| Words::new("Stopping…", Role::Ui, two).named(&page.page, &format!("blob-wait-{id}"))))
		.test_support()
		.into_any_element()
}

/// One fact of a job's fold: its name, and its value at the row's end.
fn fact(page: &Named, name: &str, value: SharedString, role: Role, thing: &str, (one, two): (Hsla, Hsla)) -> AnyElement {
	h_flex()
		.w_full()
		.gap(px(12.))
		.justify_between()
		.items_baseline()
		.child(Words::new(name, Role::Ui, two).named(&page.page, &format!("{thing}-name")))
		.child(div().min_w_0().flex().child(Words::new(value, role, one).named(&page.page, thing).cut().tip_place(TipPlace::AboveWithin)))
		.into_any_element()
}
