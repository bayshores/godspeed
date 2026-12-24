//! Lesson More menu dialogs (Skip question, Discard problem, Move space, Delete lesson) and
//! Markdown export for `LessonPage`.


use std::rc::Rc;

use gpui_kit::{AnyElement, App, AppContext as _, Context, Entity, IntoElement as _, Pixels, SharedString, Task, Window, div, px};
use gs_core::messages::citations::cites_in_words;
use gs_core::session::download_slug::slugify;
use gs_core::session::session_markdown::{MarkdownFor, session_markdown};
use gs_services::spaces::move_chat_to_space;

use super::lesson::{AnsweredBlock, Block, Enlarged, LessonPage, Waits};
use super::lesson_panels::{LessonDialogKind, LessonDialogModal};
use crate::later::update_later;
use crate::bridge;
use crate::derive::learner_files::LearnerFile;
use crate::derive::lesson::{EscTarget, Verdict, esc_target};
use crate::kit::dialog::Open;
use crate::kit::files_out::save_as;
use crate::kit::lesson::figure::{enlarged_figure, enlarged_page};
use crate::kit::lesson::focus::{Shows, focus_over};
use crate::kit::lesson::plan_map::{PlanSteps, plan_dialog};
use crate::kit::message_files::full_picture;
use crate::kit::notice::NoticeSpec;
use crate::kit::pan_zoom::FitView;
use crate::look::ActiveLook as _;
use crate::motion::scroll;
use crate::reading::{DiagramOpened, FoundAgain, SourceHovered, SourceOpened, TeacherText, enlarged_diagram, reveal_in};
use crate::records::files_ops::reveal_or_open_path;
use crate::records::lesson::QuestionKind;
use crate::records::lesson_items::{AnsweredRecord, RecordItem};
use crate::records::lesson_panels::{delete_lesson_now, dismiss_problem_now};
use crate::records::plugins_runtime::{PluginAnsweredInfo, PluginQuestionInfo, build_lesson_context};

impl LessonPage {
	/// A question waits for the learner's answer, not yet sent.
	pub(crate) fn waiting_question(&self) -> bool {
		matches!(&self.waits, Waits::Asking(asking) if asking.sent.is_none())
	}

	/// Esc with nothing open: stops the running reply, or asks before skipping the waiting
	/// question or discarding the open problem. A read-only chat takes neither.
	pub(crate) fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		match esc_target(self.waiting_question(), self.homework.open_problem.is_some(), self.busy()) {
			Some(EscTarget::StopReply) => self.stop(cx),
			Some(_) if self.unsorted() => {}
			Some(EscTarget::SkipQuestion) => self.open_dialog(LessonDialogKind::SkipQuestion, window, cx),
			Some(EscTarget::DiscardProblem) => self.ask_discard_problem(window, cx),
			None => {}
		}
	}

	/// Puts the files the column shows in place of the equal ones in `items`, just read again. A
	/// picture is kept decoded by its live bytes, so new ones would be decoded again and blink.
	pub(super) fn keep_shown_files(&self, items: &mut [RecordItem]) {
		let shown: Vec<&LearnerFile> = self
			.blocks
			.iter()
			.filter_map(|block| match block {
				Block::Plate(_, files) | Block::Answered(AnsweredBlock { files, .. }) | Block::Thinking { files, .. } => Some(files),
				_ => None,
			})
			.flatten()
			.collect();
		for item in items {
			let (RecordItem::Learner(_, files) | RecordItem::Answered(AnsweredRecord { files, .. }) | RecordItem::Thinking { files, .. }) = item else { continue };
			for file in files {
				if let Some(&same) = shown.iter().find(|&&old| *old == *file) {
					*file = same.clone();
				}
			}
		}
	}

	/// Creates a `TeacherText` passage wired to the column reveal handle, source-mark clicks,
	/// enlarged diagram modal requests, and find updates.
	pub(crate) fn new_passage(&mut self, text: &str, cx: &mut Context<Self>) -> Entity<TeacherText> {
		let passage = cx.new(|cx| TeacherText::new(text, Some(reveal_in(self.column.clone(), self.moves.find.clone())), cx));
		self.wire_passage(&passage, cx);
		passage
	}

	/// Creates a streaming `TeacherText` passage whose incomplete fences hold a placeholder until `finish()`.
	pub(crate) fn new_streaming_passage(&mut self, text: &str, cx: &mut Context<Self>) -> Entity<TeacherText> {
		let passage = cx.new(|cx| TeacherText::streaming(text, Some(reveal_in(self.column.clone(), self.moves.find.clone())), cx));
		self.wire_passage(&passage, cx);
		passage
	}

	fn wire_passage(&mut self, passage: &Entity<TeacherText>, cx: &mut Context<Self>) {
		let opened = cx.subscribe(passage, |page, _, opened: &SourceOpened, cx| page.open_source(&opened.0, cx));
		let hovered = cx.subscribe(passage, |page, passage, hovered: &SourceHovered, cx| page.hover_source(passage.entity_id(), hovered.0.as_ref(), cx));
		let found = cx.subscribe(passage, |page, _, _: &FoundAgain, cx| page.refresh_find(cx));
		let diagram = cx.subscribe(passage, |_, _, opened: &DiagramOpened, cx| {
			let source = opened.source.clone();
			update_later(opened.window, cx.entity(), cx, move |page, window, cx| page.enlarge(Enlarged::Diagram(source), window, cx));
		});
		self._opened.insert(passage.entity_id(), [opened, hovered, found, diagram]);
	}

	/// True while either a Lesson More dialog or the enlarged view is open.
	pub(crate) fn has_open_modal(&self) -> bool {
		self.panels.dialog.is_some() || self.enlarged.is_some()
	}

	/// Shows `what` large over the lesson.
	pub(crate) fn enlarge(&mut self, what: Enlarged, window: &mut Window, cx: &mut Context<Self>) {
		let back_to = window.focused(cx).unwrap_or_else(|| cx.focus_handle());
		// The problem opens large at its first line, at rest.
		if matches!(what, Enlarged::Problem) {
			scroll::place(&self.homework.problem_scroll, px(0.));
		}
		self.enlarged = Some((what, Open::new(back_to, window, cx), cx.new(|_| FitView::new())));
		cx.notify();
	}

	/// Closes the enlarged view and gives the keys back.
	pub(crate) fn close_enlarged(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if let Some((_, open, _)) = &mut self.enlarged {
			open.close(window, cx);
			cx.notify();
		}
	}

	/// Whether the open problem is shown over the chat and takes the page's choice keys there: no
	/// question waits under it, so a key reaches nothing hidden.
	pub(crate) fn problem_over_takes_keys(&self) -> bool {
		self.homework.problem_takes_picks(&self.waits) && self.enlarged.as_ref().is_some_and(|(what, open, _)| matches!(what, Enlarged::Problem) && !open.closing())
	}

	/// Routes bare `+`/`-`/`0`/arrow keys to an open enlarged view (plan map, diagram, figure).
	pub(crate) fn enlarged_key_down(&mut self, event: &gpui_kit::KeyDownEvent, cx: &mut Context<Self>) -> bool {
		let Some((what, open, view)) = &self.enlarged else { return false };
		// The open problem has no zoom: the frame hands its keys to its choices. A sent picture has none either.
		if open.closing() || matches!(what, Enlarged::Problem | Enlarged::Picture(_)) {
			return false;
		}
		view.update(cx, |view, cx| {
			let handled = view.key_down(event);
			if handled {
				cx.notify();
			}
			handled
		})
	}

	/// Saves `bytes` as `name` where the learner picks, with a notice of how it went.
	pub(crate) fn save_file(&self, name: &str, bytes: Vec<u8>, cx: &mut Context<Self>) {
		save_as(name, bytes, self.frame.clone(), cx);
	}

	fn forget_gone_enlarged(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.enlarged.as_ref().is_some_and(|(_, open, _)| open.gone(window, cx)) {
			self.enlarged = None;
		}
	}

	/// Draws "The plan" pop-up at the `Frame` overlay layer.
	pub(crate) fn enlarged_view(&mut self, space_color: Option<usize>, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
		self.forget_gone_enlarged(window, cx);
		// The problem shown over the chat closes when the problem ends under it, giving the keys back.
		if self.homework.open_problem.is_none() && self.enlarged.as_ref().is_some_and(|(what, open, _)| matches!(what, Enlarged::Problem) && !open.closing()) {
			self.close_enlarged(window, cx);
		}
		let (Enlarged::Plan, open, view) = self.enlarged.as_ref()? else { return None };
		let color = {
			let tokens = &cx.look().tokens;
			space_color.map_or(tokens.bar.ink, |i| tokens.spaces[i % tokens.spaces.len()].fill)
		};
		let this = cx.entity();
		let close = move |window: &mut Window, cx: &mut App| this.update(cx, |page, cx| page.close_enlarged(window, cx));
		let jump_page = cx.entity();
		let on_jump = Rc::new(move |to: SharedString, window: &mut Window, cx: &mut App| {
			jump_page.update(cx, |page, cx| {
				page.close_enlarged(window, cx);
				page.reveal_answer(to, cx);
			});
		});
		let steps = PlanSteps {
			titles: &self.plan_steps,
			links: &self.plan_links,
			visited: &self.plan_visited,
			jumps: &self.plan_jumps,
			current: self.current,
			color,
		};
		Some(plan_dialog(steps, open, view, on_jump, close, window, cx))
	}

	/// Draws an enlarged diagram, figure or printed page over a lesson `room_h` tall, or a sent
	/// picture over the window.
	pub(crate) fn enlarged_over(&mut self, room_h: Pixels, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
		self.forget_gone_enlarged(window, cx);
		let (what, open, view) = self.enlarged.as_ref()?;
		let this = cx.entity();
		let close = move |window: &mut Window, cx: &mut App| this.update(cx, |page, cx| page.close_enlarged(window, cx));
		let view = view.clone();
		match what {
			Enlarged::Diagram(source) => {
				let source = source.clone();
				let shows = Shows { name: "mermaid-focus", title: "Diagram".into() };
				Some(focus_over(open, shows, room_h, move |height, window, cx| enlarged_diagram((&source, &view), height, window, cx), close, window, cx))
			}
			Enlarged::Figure(svg, accent) => {
				let (svg, accent) = (svg.clone(), *accent);
				let shows = Shows { name: "figure-focus", title: "Figure".into() };
				let body = move |height, window: &mut Window, cx: &mut App| enlarged_figure((&svg, accent, &view), height, window, cx).unwrap_or_else(|| div().into_any_element());
				Some(focus_over(open, shows, room_h, body, close, window, cx))
			}
			Enlarged::Page(bytes, mark) => {
				let (bytes, mark, printed) = (bytes.clone(), mark.clone(), self.printed);
				let shows = Shows { name: "page-focus", title: "Problem page".into() };
				let body = move |height, window: &mut Window, cx: &mut App| enlarged_page((&bytes, printed, mark.as_ref(), &view), height, window, cx).unwrap_or_else(|| div().into_any_element());
				Some(focus_over(open, shows, room_h, body, close, window, cx))
			}
			Enlarged::Picture(image) => Some(full_picture(open, image.clone(), close, window, cx)),
			// Each is drawn by its own look: the plan's map and the problem read the page.
			Enlarged::Plan | Enlarged::Problem => None,
		}
	}

	/// Opens one of the Lesson More confirmation or Move dialogs.
	pub(crate) fn open_dialog(&mut self, kind: LessonDialogKind, window: &mut Window, cx: &mut Context<Self>) {
		let back_to = window.focused(cx).unwrap_or_else(|| cx.focus_handle());
		self.panels.dialog = Some(LessonDialogModal { open: Open::new(back_to, window, cx), kind, busy: false, error: None, _task: Task::ready(()) });
		cx.notify();
	}

	/// Asks before the open problem is discarded.
	pub(crate) fn ask_discard_problem(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if let Some(problem) = self.homework.open_problem.as_ref().map(|open| open.tool_call_id.clone()) {
			self.open_dialog(LessonDialogKind::DiscardProblem { problem }, window, cx);
		}
	}

	/// True while the problem `id` posed is the open one.
	pub(crate) fn is_open_problem(&self, id: &str) -> bool {
		self.homework.open_problem.as_ref().is_some_and(|open| open.tool_call_id == id)
	}

	pub(crate) fn close_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if let Some(modal) = &mut self.panels.dialog
			&& !modal.busy
		{
			modal.open.close(window, cx);
			cx.notify();
		}
	}

	pub(crate) fn set_move_target(&mut self, space_id: SharedString, cx: &mut Context<Self>) {
		if let Some(modal) = &mut self.panels.dialog
			&& let LessonDialogKind::MoveSpace { picked } = &mut modal.kind
		{
			*picked = Some(space_id);
			cx.notify();
		}
	}

	/// Confirms the active Lesson dialog with a single-send busy guard.
	pub(crate) fn confirm_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let Some(modal) = &mut self.panels.dialog else { return };
		if modal.busy || modal.open.closing() {
			return;
		}
		match &modal.kind {
			LessonDialogKind::SkipQuestion => {
				modal.open.close(window, cx);
				self.send_skip_question(cx);
			}
			LessonDialogKind::DiscardProblem { problem } => {
				let asked = problem.clone();
				modal.open.close(window, cx);
				if !self.is_open_problem(&asked) {
					return;
				}
				if self.busy() {
					self.send_stop(cx);
				}
				self.discard_open_problem(cx);
			}
			LessonDialogKind::EndPlan => self.run_end_plan(window, cx),
			LessonDialogKind::MoveSpace { picked } => {
				if let Some(target) = picked.clone() {
					self.run_move_space(target, window, cx);
				}
			}
			LessonDialogKind::DeleteLesson => self.run_delete_lesson(window, cx),
		}
	}

	fn discard_open_problem(&mut self, cx: &mut Context<Self>) {
		let Some(problem) = self.homework.open_problem.clone() else { return };
		// Going on drops what failed, and a pick kept for Try again with it, as the go-ahead does.
		self.failure = None;
		let Some(app) = self.app.clone() else {
			self.homework.open_problem = None;
			self.homework.problem_picked.clear();
			self.sync_writing_box(cx);
			cx.notify();
			return;
		};
		let Some(chat_id) = self.chat_id.clone() else { return };
		let (id, call_id) = (chat_id.to_string(), problem.tool_call_id.to_string());
		bridge::read(
			cx,
			"lesson-discard-problem",
			move || dismiss_problem_now(&app, &id, &call_id),
			move |page, result, cx| match result.and_then(|r| r) {
				Ok(()) => {
					let on_page = page.homework.open_problem.as_ref().is_some_and(|open| open.tool_call_id == problem.tool_call_id);
					if page.chat_id.as_ref() != Some(&chat_id) || !on_page {
						return;
					}
					page.homework.problem_picked.clear();
					page.persist_draft(cx);
					page.homework.open_problem = None;
					page.sync_writing_box(cx);
					cx.notify();
				}
				Err(why) => {
					eprintln!("[lesson] discard problem failed: {why}");
					page.push_notice(why, true, cx);
				}
			},
		)
		.detach();
	}

	fn run_move_space(&mut self, target: SharedString, window: &mut Window, cx: &mut Context<Self>) {
		let Some(modal) = &mut self.panels.dialog else { return };
		if Some(&target) == self.space.as_ref() {
			modal.open.close(window, cx);
			cx.notify();
			return;
		}
		let Some(app) = self.app.clone() else {
			self.space = Some(target);
			modal.open.close(window, cx);
			cx.notify();
			return;
		};
		let Some(chat_id) = self.chat_id.clone() else { return };
		modal.busy = true;
		modal.error = None;
		let (id, dst, window_handle) = (chat_id.to_string(), target.to_string(), window.window_handle());
		let task = bridge::run(
			cx,
			"lesson-move-space",
			async move { move_chat_to_space(&app, &id, &dst).await.map_err(|f| f.error) },
			move |page, result, cx| match result.and_then(|r| r) {
				Ok(()) => {
					page.space = Some(target);
					if let Some(modal) = &mut page.panels.dialog {
						modal.busy = false;
						let _ = window_handle.update(cx, |_, window, cx| modal.open.close(window, cx));
					}
					page.feed.update(cx, |feed, cx| feed.read_lessons(cx));
					page.reload_chat(chat_id, cx);
					cx.notify();
				}
				Err(why) => {
					if let Some(modal) = &mut page.panels.dialog {
						modal.busy = false;
						modal.error = Some(SharedString::from(why));
					}
					cx.notify();
				}
			},
		);
		if let Some(modal) = &mut self.panels.dialog {
			modal._task = task;
		}
		cx.notify();
	}

	fn run_delete_lesson(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let Some(modal) = &mut self.panels.dialog else { return };
		let return_space = self.space.clone();
		let Some(app) = self.app.clone() else {
			modal.open.close(window, cx);
			if let Some(frame) = self.frame.upgrade() {
				let removed = self.chat_id.clone();
				cx.defer(move |cx| frame.update(cx, |frame, cx| frame.open_space_after_removing(return_space, removed.as_deref(), cx)));
			}
			cx.notify();
			return;
		};
		let Some(chat_id) = self.chat_id.clone() else { return };
		modal.busy = true;
		modal.error = None;
		let (id, window_handle) = (chat_id.to_string(), window.window_handle());
		let task = bridge::run(
			cx,
			"lesson-delete",
			async move { delete_lesson_now(&app, &id).await },
			move |page, result, cx| match result.and_then(|r| r) {
				Ok(()) => {
					if let Some(modal) = &mut page.panels.dialog {
						modal.busy = false;
						let _ = window_handle.update(cx, |_, window, cx| modal.open.close(window, cx));
					}
					page.feed.update(cx, |feed, cx| feed.read_lessons(cx));
					if let Some(frame) = page.frame.upgrade() {
						cx.defer(move |cx| frame.update(cx, |frame, cx| frame.open_space_after_removing(return_space, Some(&chat_id), cx)));
					}
					cx.notify();
				}
				Err(why) => {
					if let Some(modal) = &mut page.panels.dialog {
						modal.busy = false;
						modal.error = Some(SharedString::from(why));
					}
					cx.notify();
				}
			},
		);
		if let Some(modal) = &mut self.panels.dialog {
			modal._task = task;
		}
		cx.notify();
	}

	/// Exports the lesson as Markdown: reads the chat off the UI thread, then asks where to save
	/// `<slug>.md`.
	pub(crate) fn export_markdown(&mut self, cx: &mut Context<Self>) {
		let title = self.title.to_string();
		let filename = format!("{}.md", slugify(&title));
		let (Some(app), Some(chat_id)) = (self.app.clone(), self.chat_id.clone()) else {
			self.save_file(&filename, format!("# {title}\n").into_bytes(), cx);
			return;
		};
		let id = chat_id.to_string();
		self.panels._export = bridge::read(
			cx,
			"lesson-export-read",
			move || app.stores.chats.get_chat(&id).map(|rec| session_markdown(rec["messages"].items(), Some(&title), MarkdownFor::Learner)).unwrap_or_else(|| format!("# {title}\n")),
			move |page, result, cx| match result {
				Ok(markdown) => page.save_file(&filename, markdown.into_bytes(), cx),
				Err(why) => {
					eprintln!("[lesson-panels] could not export {chat_id}: {why}");
					page.push_notice("Couldn't export this lesson.".to_owned(), true, cx);
				}
			},
		);
	}

	pub(super) fn plugin_context(&self, cx: &App) -> gs_json::Json {
		let space_pair = self.space.as_ref().and_then(|id| {
			let name = self.feed.read(cx).data().spaces.ready()?.iter().find(|s| &s.id == id)?.name.to_string();
			Some((id.to_string(), name))
		});
		let question = match &self.waits {
			Waits::Asking(asking) => {
				let options = match &asking.question.kind {
					QuestionKind::MultiChoice(spec) => spec.choices.iter().map(|c| c.label.to_string()).collect(),
					QuestionKind::Written(_) | QuestionKind::Code(_) => Vec::new(),
				};
				Some(PluginQuestionInfo { id: asking.question.tool_call_id.to_string(), text: asking.question.question.to_string(), options })
			}
			Waits::Nothing(_) => None,
		};
		let last_answered = self.blocks.iter().rev().find_map(|b| match b {
			Block::Answered(a) => Some(PluginAnsweredInfo {
				id: a.tool_call_id.to_string(),
				text: a.question.to_string(),
				options: a.options.iter().map(ToString::to_string).collect(),
				answer: a.right_text.as_ref().map(ToString::to_string).or_else(|| a.typed_right.as_ref().map(|t| t.source.to_string())),
				correct: a.verdict.and_then(|v| match v {
					Verdict::Right => Some(true),
					Verdict::Partial | Verdict::Wrong => Some(false),
					Verdict::DidntKnow | Verdict::Skipped => None,
				}),
			}),
			_ => None,
		});
		let teacher_msg = self.blocks.iter().rev().find_map(|b| match b {
			Block::Passage { text, .. } => Some(cites_in_words(text.read(cx).written())),
			_ => None,
		});
		build_lesson_context(
			space_pair.as_ref().map(|(id, name)| (id.as_str(), name.as_str())),
			self.title.as_ref(),
			question.as_ref(),
			last_answered.as_ref(),
			teacher_msg.as_deref(),
		)
	}

	/// Sets the model this lesson's next reply runs on (None for the agent's own default) and
	/// updates the active agent's sticky default.
	pub(crate) fn pick_model(&mut self, model: Option<SharedString>, cx: &mut Context<Self>) {
		let model = model.filter(|id| !id.is_empty() && id.as_ref() != "default");
		self.chat_model.clone_from(&model);
		self.feed.update(cx, |feed, cx| feed.note_sticky_model(model.clone(), cx));
		cx.notify();
		let (Some(app), Some(chat_id)) = (self.app.clone(), self.chat_id.clone()) else { return };
		let id = chat_id.clone();
		bridge::read(cx, "set-chat-model", move || gs_services::workspace::set_chat_model(&app, &chat_id, model.as_deref()), move |page, result, cx| {
			if let Err(why) = result.and_then(|saved| saved) {
				eprintln!("[lesson] set-chat-model failed: {why}");
				page.feed.update(cx, |feed, cx| feed.sync_agent_models(cx));
				if page.chat_id.as_ref() == Some(&id) {
					page.push_notice("Couldn't change the model. Try again.".to_owned(), true, cx);
					page.reload_chat_picks(id, cx);
				}
			}
		})
		.detach();
	}

	/// Sets the reasoning effort this lesson's next replies ask for (None for the model's own
	/// default) and updates the active agent's sticky default.
	pub(crate) fn pick_effort(&mut self, effort: Option<SharedString>, cx: &mut Context<Self>) {
		let effort = effort.filter(|id| !id.is_empty() && id.as_ref() != "default");
		self.chat_effort.clone_from(&effort);
		self.feed.update(cx, |feed, cx| feed.note_sticky_effort(effort.clone(), cx));
		cx.notify();
		let (Some(app), Some(chat_id)) = (self.app.clone(), self.chat_id.clone()) else { return };
		let id = chat_id.clone();
		bridge::read(cx, "set-chat-effort", move || gs_services::workspace::set_chat_effort(&app, &chat_id, effort.as_deref()), move |page, result, cx| {
			if let Err(why) = result.and_then(|saved| saved) {
				eprintln!("[lesson] set-chat-effort failed: {why}");
				page.feed.update(cx, |feed, cx| feed.sync_agent_models(cx));
				if page.chat_id.as_ref() == Some(&id) {
					page.push_notice("Couldn't change the effort. Try again.".to_owned(), true, cx);
					page.reload_chat_picks(id, cx);
				}
			}
		})
		.detach();
	}

	/// Opens a PDF the learner sent in the computer's PDF app. A notice says when it cannot.
	pub(crate) fn open_sent_pdf(&self, path: &str, cx: &mut Context<Self>) {
		if let Err(why) = reveal_or_open_path(path, false) {
			eprintln!("[lesson] could not open {path}: {why}");
			self.push_notice(why, true, cx);
		}
	}

	pub(super) fn push_notice(&self, words: String, error: bool, cx: &mut Context<Self>) {
		if let Some(frame) = self.frame.upgrade() {
			cx.defer(move |cx| {
				frame.update(cx, |frame, cx| {
					let _ = frame.notify_notice(NoticeSpec { space_color: None, words: words.into(), error, key: None }, cx);
				});
			});
		}
	}
}
