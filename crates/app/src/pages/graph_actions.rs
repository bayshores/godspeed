//! Actions on `GraphPage`: Find toggle & Escape cascade, Study topic / fact starts, fact source
//! opening, and No-space notes import via `kit::files_in`. All facts and deleting live in
//! `graph_all_facts.rs`.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{App, AppContext as _, Context, Entity, SharedString, WeakEntity, Window};
use gs_base::tasks;

use super::graph::GraphPage;
use super::space_files::tell;
use crate::bridge;
use crate::derive::graph::zoomed;
use crate::derive::space_sky::Teach;
use crate::frame::kept_files::say_refused;
use crate::frame::window::main_window;
use crate::kit::files_in::{self, PickOptions};
use crate::kit::notice::NoticeSpec;
use crate::pages::Place;
use crate::reading::TeacherText;
#[cfg(all(test, target_os = "macos"))]
use crate::records::Read;
#[cfg(all(test, target_os = "macos"))]
use crate::records::graph::GraphData;
use crate::records::graph::{NotesImportResult, import_notes_files, resolve_fact_file, show_file_on_disk};

/// Reads the notes files `paths` into Unsorted's Graph, and hands `page` the answer. With its window
/// gone, a notice names the files that failed, in the window open now or in the next one.
fn import_notes(app: Arc<gs_services::App>, paths: Vec<PathBuf>, page: WeakEntity<GraphPage>, cx: &mut App) {
	let answer = tasks::spawn("import-notes", import_notes_files(app, paths));
	cx.spawn(async move |cx| {
		let result = answer.await.map_err(|err| format!("[import-notes] {err}"));
		cx.update(|cx| {
			if let Some(page) = page.upgrade() {
				page.update(cx, |page, cx| page.finish_import(result, cx));
				return;
			}
			let failed = failures(result);
			if !failed.is_empty() {
				let words = not_added(&failed);
				eprintln!("[graph] {words}");
				say_refused(words.into(), cx);
			}
		});
	})
	.detach();
}

/// The files an import could not take, each with why.
fn failures(result: Result<Vec<NotesImportResult>, String>) -> Vec<String> {
	match result {
		Ok(outcomes) => outcomes.into_iter().filter_map(|file| file.error.map(|why| format!("{}: {why}", file.file_name))).collect(),
		Err(why) => vec![why],
	}
}

fn not_added(failed: &[String]) -> String {
	format!("Couldn't add notes to the Graph. {}", failed.join(" "))
}

impl GraphPage {
	/// Opens or focuses the foot's Find field (`⌘F` or clicking Find).
	pub(crate) fn toggle_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let has_facts = self.data.ready().is_some_and(|d| !d.facts.is_empty());
		if !has_facts || self.all_facts_open() {
			return;
		}
		if !self.find_open && self.find_query.is_empty() && !self.find_input.read(cx).value().is_empty() {
			self.find_input.update(cx, |input, cx| input.set_value("", window, cx));
		}
		self.find_open = true;
		self.find_input.update(cx, |input, cx| input.focus(window, cx));
		cx.notify();
	}

	/// Clears the Find query, closes the foot's Find field, and returns focus to the Find key.
	pub(crate) fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		self.find_open = false;
		self.find_query.clear();
		self.find_input.update(cx, |input, cx| input.set_value("", window, cx));
		self.find_key_focus.focus(window, cx);
		cx.notify();
	}

	/// Tiered Escape handler for the Graph page:
	/// 1. Close Find (keeping any open panel)
	/// 2. Close All facts, or the question in it
	/// 3. Drop the question in the fact's panel
	/// 4. Fact panel -> back to Topic panel (or close if standalone)
	/// 5. Topic panel -> close panel and fly back
	/// 6. Zoomed canvas -> fly to whole space
	pub(crate) fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
		if self.find_open {
			self.close_find(window, cx);
			return true;
		}
		if self.all_facts_open() {
			self.all_facts_back(window, cx);
			return true;
		}
		if self.delete_ask.as_ref().is_some_and(|ask| !ask.busy) {
			self.cancel_delete(cx);
			return true;
		}
		if self.selected_fact.is_some() && self.selected_topic.is_some() {
			self.back_to_topic(cx);
			return true;
		}
		if self.selected_fact.is_some() || self.selected_topic.is_some() {
			self.close_panel(cx);
			return true;
		}
		if self.cam.is_some_and(zoomed) {
			self.fly_whole(cx);
			return true;
		}
		if self.spaces == super::graph_spaces::Spaces::All {
			self.set_all_spaces(false, cx);
			return true;
		}
		false
	}

	/// Expands all folded link chips in the open Topic or Fact panel.
	pub(crate) fn expand_links(&mut self, cx: &mut Context<Self>) {
		self.links_expanded = true;
		cx.notify();
	}

	/// The space the topic or fact `id` belongs to: the open one, or its own in All spaces.
	pub(super) fn home_of(&self, id: &str) -> Option<SharedString> {
		self.data.ready().map_or_else(|| self.scope.clone(), |data| data.home(id))
	}

	/// Starts a lesson for `topic_id`: on its real Graph topic when one exists, or on its
	/// sketched path topic via `Frame::start_path_lesson` when it has none.
	pub(crate) fn study_topic(&mut self, topic_id: String, cx: &mut Context<Self>) {
		let scope = self.home_of(&topic_id);
		let teach = self.data.ready().map_or_else(|| Teach::Topic(topic_id.clone().into()), |data| data.teach_for(&topic_id));
		if let Some(frame) = self.frame.upgrade() {
			cx.defer(move |cx| {
				frame.update(cx, |frame, cx| match teach {
					Teach::Topic(id) => frame.start_topics_lesson(scope, vec![id.to_string()], cx),
					Teach::PathTopic(id) => {
						if let Some(space) = scope {
							frame.start_path_lesson(space, id.to_string(), cx);
						}
					}
				});
			});
		}
	}

	/// Starts a Study lesson focused on one fact via `Frame::start_fact_lesson`.
	pub(crate) fn study_fact(&mut self, fact_id: String, name: String, statement: String, cx: &mut Context<Self>) {
		let scope = self.home_of(&fact_id);
		if let Some(frame) = self.frame.upgrade() {
			cx.defer(move |cx| frame.update(cx, |frame, cx| frame.start_fact_lesson(scope, (fact_id, name, statement), cx)));
		}
	}

	/// Opens a topic's vault note in Obsidian or reveals it in the system file browser.
	pub(crate) fn open_topic_note(&mut self, path: SharedString, obsidian: bool, cx: &mut Context<Self>) {
		match crate::records::files_ops::open_vault_path(path.as_ref(), obsidian) {
			Ok(()) => self.source_error = None,
			Err(err) => self.source_error = Some(err.into()),
		}
		cx.notify();
	}

	/// Jumps from a linked file chip of `topic_id`'s panel straight to that file on its space's Files tab.
	pub(crate) fn open_linked_file(&mut self, topic_id: &str, file_id: SharedString, cx: &mut Context<Self>) {
		let Some(space_id) = self.home_of(topic_id) else { return };
		if let Some(frame) = self.frame.upgrade() {
			cx.defer(move |cx| frame.update(cx, |frame, cx| frame.open_space_file(space_id, file_id, 1, cx)));
		}
	}

	/// Starts AI fact extraction on `topic_id`'s locally linked searchable study files.
	pub(crate) fn build_topic_files(&mut self, topic_id: &str, file_ids: Vec<SharedString>, cx: &mut Context<Self>) {
		let (Some(app), Some(space_id)) = (self.app.clone(), self.home_of(topic_id)) else { return };
		if file_ids.is_empty() {
			return;
		}
		let count = file_ids.len();
		let ids: Vec<String> = file_ids.into_iter().map(|id| id.to_string()).collect();
		let space = space_id.to_string();
		self.source_error = None;
		self._source = bridge::read(
			cx,
			"build-topic-files",
			move || {
				for id in &ids {
					crate::records::files_ops::build_facts_now(&app, &space, id)?;
				}
				Ok::<(), String>(())
			},
			move |page, result, cx| {
				match result.and_then(|r| r) {
					Ok(()) => {
						let word = if count == 1 { "file" } else { "files" };
						let msg: SharedString = format!("Building facts for {count} {word}.").into();
						if let Some(frame) = page.frame.upgrade() {
							let notice = NoticeSpec { space_color: None, words: msg, error: false, key: None };
							cx.defer(move |cx| _ = frame.update(cx, |f, cx| f.notify_notice(notice, cx)));
						}
						page.reload(cx);
					}
					Err(why) => page.source_error = Some(why.into()),
				}
				cx.notify();
			},
		);
	}

	/// Opens `fact_id`'s originating lesson in-app, or opens/reveals its source file on disk.
	pub(crate) fn open_fact_source(&mut self, fact_id: &str, born: String, file_path: Option<String>, is_lesson: bool, cx: &mut Context<Self>) {
		self.source_error = None;
		if is_lesson {
			if let Some(frame) = self.frame.upgrade() {
				cx.defer(move |cx| frame.update(cx, |frame, cx| frame.go(Place::SavedLesson(SharedString::from(born)), cx)));
			}
			return;
		}
		let Some(path_str) = file_path else { return };
		let Some(app) = self.app.clone() else { return };
		let scope = self.scope.clone();
		let scope_owned = self.home_of(fact_id).map(|s| s.to_string());
		self._source = bridge::read(
			cx,
			"open-fact-source",
			move || {
				let (resolved, opens) = resolve_fact_file(&app, scope_owned.as_deref(), &born, &path_str)?;
				show_file_on_disk(&resolved, opens)
			},
			move |page, result, cx| {
				if page.scope != scope {
					return;
				}
				match result {
					Ok(Ok(())) => page.source_error = None,
					Ok(Err(why)) | Err(why) => page.source_error = Some(why.into()),
				}
				cx.notify();
			},
		);
	}

	/// Opens the native file picker to import notes files into the No-space graph.
	pub(crate) fn pick_import_notes(&mut self, cx: &mut Context<Self>) {
		if self.importing || self.scope.is_some() {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		let (page, failed) = (cx.weak_entity(), cx.weak_entity());
		let options = PickOptions { files: true, directories: false, multiple: true, prompt: Some("Add notes files".into()) };
		let on_pick = Rc::new(move |paths: Vec<PathBuf>, cx: &mut App| {
			// The Mac's picker outlives its window: the Graph of the window open now takes the notes.
			match page.upgrade().or_else(|| main_window(cx).map(|(_, frame)| frame.read(cx).graph().clone())) {
				Some(page) => page.update(cx, |p, cx| p.import_notes_paths(paths, cx)),
				None => import_notes(app.clone(), paths, page.clone(), cx),
			}
		});
		let on_fail = move |why: SharedString, cx: &mut App| {
			let _ = failed.update(cx, |p, cx| p.say_error(why.to_string(), cx));
		};
		files_in::pick_paths(options, on_pick, on_fail, cx).detach();
	}

	/// Runs notes import on `paths` for the No-space graph.
	pub(crate) fn import_notes_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
		if paths.is_empty() {
			return;
		}
		// A second picker can answer while the notes of the first are still being read.
		if self.importing {
			self.say_error("Wait for the last notes to finish, then add the files again.".to_owned(), cx);
			return;
		}
		let Some(app) = self.app.clone() else { return };
		self.importing = true;
		self.import_errors.clear();
		cx.notify();
		import_notes(app, paths, cx.weak_entity(), cx);
	}

	/// An import's answer. The learner may have left Unsorted's Graph, whose lines name the files
	/// that failed, so away from it they are named in a notice.
	pub(crate) fn finish_import(&mut self, result: Result<Vec<NotesImportResult>, String>, cx: &mut Context<Self>) {
		self.importing = false;
		let failed = failures(result);
		if self.active && self.scope.is_none() {
			self.import_errors = failed.into_iter().map(SharedString::from).collect();
		} else if !failed.is_empty() {
			self.say_error(not_added(&failed), cx);
		}
		self.reload(cx);
		cx.notify();
	}

	/// Says in a notice what failed once the place that would show it is gone.
	pub(super) fn say_error(&self, words: String, cx: &mut Context<Self>) {
		eprintln!("[graph] {words}");
		tell(&self.frame, words.into(), true, cx);
	}

	/// Returns or creates a cached `TeacherText` entity for rendering a fact's statement with math.
	pub(crate) fn fact_statement_text(&mut self, fact_id: &str, statement: &str, cx: &mut Context<Self>) -> Entity<TeacherText> {
		let key = format!("{fact_id}:{statement}");
		if let Some(existing) = self.fact_texts.get(&key) {
			return existing.clone();
		}
		if self.fact_texts.len() >= 32 {
			self.fact_texts.clear();
		}
		let entity = cx.new(|cx| TeacherText::new(statement, None, cx));
		self.fact_texts.insert(key, entity.clone());
		entity
	}

	/// A read landing with `data` and the spaces it could not read, in headless Mac tests, which
	/// have no services to read.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn land_fixture(&mut self, data: GraphData, unread: Vec<Option<SharedString>>, cx: &mut Context<Self>) {
		self.landed(data, unread, cx);
	}

	/// Injects a fixed `GraphData` fixture in headless Mac tests.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn set_fixture(&mut self, scope: Option<SharedString>, data: GraphData, cx: &mut Context<Self>) {
		self.scope = scope;
		self.active = true;
		self.ambient = false;
		self.last_seed = None;
		self.reset_view_state();
		self.data = Read::Ready(Rc::new(data));
		self.data_version = self.data_version.wrapping_add(1);
		*self.scene_cache.borrow_mut() = None;
		cx.notify();
	}
}
