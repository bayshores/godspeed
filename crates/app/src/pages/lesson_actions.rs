//! Lesson More menu dialogs (Skip question, Discard problem, Move space, Delete lesson) and
//! Markdown export for `LessonPage`.

use std::rc::Rc;

use gpui_kit::{AnyElement, App, AppContext as _, ClipboardItem, Context, Entity, ScrollHandle, SharedString, Task, Window};
use gs_base::fsx::write_atomic;
use gs_core::session::download_slug::slugify;
use gs_core::session::session_markdown::session_markdown;
use gs_services::spaces::move_chat_to_space;

use super::lesson::{Block, LessonPage, Waits};
use super::lesson_panels::{LessonDialogKind, LessonDialogModal};
use super::{Place, SpacePage};
use crate::later::update_later;
use crate::bridge;
use crate::derive::lesson::{EscTarget, Verdict, esc_target};
use crate::kit::dialog::Open;
use crate::kit::files_in::{PickOptions, pick_paths};
use crate::kit::notice::NoticeSpec;
use crate::reading::{DiagramOpened, FoundAgain, SourceOpened, TeacherText, enlarged_dialog, reveal_in};
use crate::records::lesson::QuestionKind;
use crate::records::lesson_panels::{delete_lesson_now, dismiss_problem_now};
use crate::records::plugins_runtime::{PluginAnsweredInfo, PluginQuestionInfo, build_lesson_context};

impl LessonPage {
	/// A question waits for the learner's answer, not yet sent.
	pub(crate) fn waiting_question(&self) -> bool {
		matches!(&self.waits, Waits::Asking(asking) if asking.sent.is_none())
	}

	/// Esc with nothing open: stops the running reply, or asks before skipping the waiting
	/// question or discarding the open problem. False when it had nothing to do.
	pub(crate) fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
		match esc_target(self.waiting_question(), self.homework.open_problem.is_some(), self.busy()) {
			Some(EscTarget::StopReply) => self.stop(cx),
			Some(EscTarget::SkipQuestion) => self.open_dialog(LessonDialogKind::SkipQuestion, window, cx),
			Some(EscTarget::DiscardProblem) => self.open_dialog(LessonDialogKind::DiscardProblem, window, cx),
			None => return false,
		}
		true
	}

	/// Creates a `TeacherText` passage wired to the column reveal handle, source-mark clicks,
	/// enlarged diagram modal requests, and find updates.
	pub(crate) fn new_passage(&mut self, text: &str, cx: &mut Context<Self>) -> Entity<TeacherText> {
		let passage = cx.new(|cx| TeacherText::new(text, Some(reveal_in(self.column.clone())), cx));
		self.wire_passage(&passage, cx);
		passage
	}

	/// Creates a streaming `TeacherText` passage whose incomplete fences hold a placeholder until `finish()`.
	pub(crate) fn new_streaming_passage(&mut self, text: &str, cx: &mut Context<Self>) -> Entity<TeacherText> {
		let passage = cx.new(|cx| TeacherText::streaming(text, Some(reveal_in(self.column.clone())), cx));
		self.wire_passage(&passage, cx);
		passage
	}

	fn wire_passage(&mut self, passage: &Entity<TeacherText>, cx: &mut Context<Self>) {
		let opened = cx.subscribe(passage, |page, _, opened: &SourceOpened, cx| page.open_source(&opened.0, cx));
		let found = cx.subscribe(passage, |page, _, _: &FoundAgain, cx| page.refresh_find(cx));
		let diagram = cx.subscribe(passage, |_, _, opened: &DiagramOpened, cx| {
			let source = opened.source.clone();
			update_later(opened.window, cx.entity(), cx, move |page, window, cx| page.open_diagram(source, window, cx));
		});
		self._opened.push(opened);
		self._opened.push(found);
		self._opened.push(diagram);
	}

	/// True while either a Lesson More dialog or the enlarged Mermaid diagram dialog is open.
	pub(crate) fn has_open_modal(&self) -> bool {
		self.panels.dialog.is_some() || self.enlarged_diagram.is_some()
	}

	/// Opens the click-to-enlarge Mermaid diagram focus modal for `source`.
	pub(crate) fn open_diagram(&mut self, source: SharedString, window: &mut Window, cx: &mut Context<Self>) {
		let back_to = window.focused(cx).unwrap_or_else(|| cx.focus_handle());
		self.enlarged_diagram = Some((source, Open::new(back_to, window, cx), ScrollHandle::new()));
		cx.notify();
	}

	/// Closes the enlarged Mermaid diagram focus modal and restores keyboard focus.
	pub(crate) fn close_diagram(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if let Some((_, open, _)) = &mut self.enlarged_diagram {
			open.close(window, cx);
			cx.notify();
		}
	}

	/// Renders the enlarged Mermaid diagram focus modal at the `Frame` overlay layer.
	pub(crate) fn diagram_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
		if self.enlarged_diagram.as_ref().is_some_and(|(_, open, _)| open.gone(window, cx)) {
			self.enlarged_diagram = None;
		}
		let (source, open, scroll) = self.enlarged_diagram.as_ref()?;
		let this = cx.entity();
		Some(enlarged_dialog(source, open, scroll, move |window, cx| this.update(cx, |page, cx| page.close_diagram(window, cx)), window, cx))
	}

	/// Opens one of the Lesson More confirmation or Move dialogs.
	pub(crate) fn open_dialog(&mut self, kind: LessonDialogKind, window: &mut Window, cx: &mut Context<Self>) {
		let back_to = window.focused(cx).unwrap_or_else(|| cx.focus_handle());
		self.panels.dialog = Some(LessonDialogModal { open: Open::new(back_to, window, cx), kind, busy: false, error: None, _task: Task::ready(()) });
		cx.notify();
	}

	pub(crate) fn close_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if let Some(modal) = &mut self.panels.dialog
			&& !modal.busy
		{
			modal.open.close(window, cx);
			cx.notify();
		}
	}

	pub(crate) fn set_move_target(&mut self, space_id: Option<SharedString>, cx: &mut Context<Self>) {
		if let Some(modal) = &mut self.panels.dialog
			&& let LessonDialogKind::MoveSpace { picked } = &mut modal.kind
		{
			*picked = space_id;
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
			LessonDialogKind::DiscardProblem => {
				modal.open.close(window, cx);
				if self.busy() {
					self.send_stop(cx);
				}
				self.discard_open_problem(cx);
			}
			LessonDialogKind::MoveSpace { picked } => {
				let target = picked.clone();
				self.run_move_space(target, window, cx);
			}
			LessonDialogKind::DeleteLesson => self.run_delete_lesson(window, cx),
		}
	}

	fn discard_open_problem(&mut self, cx: &mut Context<Self>) {
		let Some(problem) = self.homework.open_problem.clone() else { return };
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
					page.homework.open_problem = None;
					page.homework.problem_picked.clear();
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

	fn run_move_space(&mut self, target: Option<SharedString>, window: &mut Window, cx: &mut Context<Self>) {
		let Some(modal) = &mut self.panels.dialog else { return };
		if target == self.space {
			modal.open.close(window, cx);
			cx.notify();
			return;
		}
		let Some(app) = self.app.clone() else {
			self.space = target;
			modal.open.close(window, cx);
			cx.notify();
			return;
		};
		let Some(chat_id) = self.chat_id.clone() else { return };
		modal.busy = true;
		modal.error = None;
		let (id, dst, window_handle) = (chat_id.to_string(), target.as_ref().map(ToString::to_string), window.window_handle());
		let task = bridge::run(
			cx,
			"lesson-move-space",
			async move { move_chat_to_space(&app, &id, dst.as_deref()).await.map_err(|f| f.error) },
			move |page, result, cx| match result.and_then(|r| r) {
				Ok(moved_space) => {
					page.space = moved_space.map(SharedString::from);
					page.panels.picked_sheet_id = None;
					page.panels.sheet_view = None;
					if let Some(modal) = &mut page.panels.dialog {
						modal.busy = false;
						let _ = window_handle.update(cx, |_, window, cx| modal.open.close(window, cx));
					}
					page.feed.update(cx, |feed, cx| feed.read_lessons(cx));
					page.reload_chat(chat_id.clone(), cx);
					page.reload_panels(chat_id, cx);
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
		let return_place = self.space.clone().map_or(Place::Home, |id| Place::Space { id, page: SpacePage::Progress });
		let Some(app) = self.app.clone() else {
			modal.open.close(window, cx);
			if let Some(frame) = self.frame.upgrade() {
				cx.defer(move |cx| frame.update(cx, |frame, cx| frame.go(return_place, cx)));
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
						cx.defer(move |cx| frame.update(cx, |frame, cx| frame.go(return_place, cx)));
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

	/// Exports the lesson to Markdown: reads the chat off the UI thread, copies to clipboard, and
	/// opens a folder picker via `kit::files_in::pick_paths` when running live so the learner can
	/// save `<slug>.md` off the UI thread.
	pub(crate) fn export_markdown(&mut self, cx: &mut Context<Self>) {
		let title = self.title.to_string();
		let filename = format!("{}.md", slugify(&title));
		let (Some(app), Some(chat_id)) = (self.app.clone(), self.chat_id.clone()) else {
			let markdown = format!("# {title}\n");
			cx.write_to_clipboard(ClipboardItem::new_string(markdown));
			self.push_notice("Copied lesson Markdown.".to_owned(), false, cx);
			return;
		};
		let id = chat_id.to_string();
		self.panels._export = bridge::read(
			cx,
			"lesson-export-read",
			move || app.stores.chats.get_chat(&id).map(|rec| session_markdown(rec["messages"].items(), Some(&title))).unwrap_or_else(|| format!("# {title}\n")),
			move |page, result, cx| {
				let markdown = match result {
					Ok(md) => md,
					Err(why) => {
						eprintln!("[lesson-panels] could not export {chat_id}: {why}");
						page.push_notice("Couldn't export this lesson.".to_owned(), true, cx);
						return;
					}
				};
				cx.write_to_clipboard(ClipboardItem::new_string(markdown.clone()));
				let entity = cx.entity();
				let on_pick = Rc::new(move |paths: Vec<std::path::PathBuf>, cx: &mut App| {
					let Some(dir) = paths.into_iter().next() else { return };
					let (file, md) = (filename.clone(), markdown.clone());
					entity.update(cx, |page, cx| {
						let target = dir.join(&file);
						page.panels._export = bridge::read(
							cx,
							"lesson-export-save",
							move || write_atomic(&target, md.as_bytes(), None),
							move |page, saved, cx| match saved {
								Ok(Ok(())) => page.push_notice(format!("Saved {file}."), false, cx),
								Ok(Err(err)) => {
									eprintln!("[lesson-panels] could not save {file}: {err}");
									page.push_notice(format!("Couldn't save {file}: {err}"), true, cx);
								}
								Err(err) => {
									eprintln!("[lesson-panels] could not save {file}: {err}");
									page.push_notice(format!("Couldn't save {file}."), true, cx);
								}
							},
						);
					});
				});
				page.panels._export = pick_paths(PickOptions { files: false, directories: true, multiple: false, prompt: Some("Save lesson Markdown".into()) }, on_pick, cx);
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
					Verdict::Wrong => Some(false),
					Verdict::DidntKnow => None,
				}),
			}),
			_ => None,
		});
		let teacher_msg = self.blocks.iter().rev().find_map(|b| match b {
			Block::Passage { text, .. } => Some(text.read(cx).written().to_owned()),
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

	fn push_notice(&self, words: String, error: bool, cx: &mut Context<Self>) {
		if let Some(frame) = self.frame.upgrade() {
			cx.defer(move |cx| {
				frame.update(cx, |frame, cx| {
					let _ = frame.notify_notice(NoticeSpec { space_color: None, words: words.into(), error, undo: None }, cx);
				});
			});
		}
	}
}
