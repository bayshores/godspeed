//! Actions on `GraphPage`: Find toggle & Escape cascade, All-facts chain table toggles,
//! Study topic / fact starts, fact source opening, Delete fact confirmation & service mutation,
//! and No-space notes import via `kit::files_in`.

use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::{AnyWindowHandle, AppContext as _, Context, Entity, SharedString, Window};

use super::graph::{DeleteNodesModal, GraphPage};
use crate::later::update_later;
use crate::bridge;
use crate::derive::graph::zoomed;
use crate::derive::graph_chain::{ChainSortCol, next_sort};
use crate::kit::dialog;
use crate::kit::files_in::{self, PickOptions};
use crate::pages::Place;
use crate::reading::TeacherText;
#[cfg(all(test, target_os = "macos"))]
use crate::records::Read;
#[cfg(all(test, target_os = "macos"))]
use crate::records::graph::GraphData;
use crate::records::graph::{delete_graph_nodes, import_notes_files, resolve_fact_file, show_file_on_disk};

impl GraphPage {
	/// Opens or focuses the top-bar Find field (`⌘F` or clicking Find).
	pub(crate) fn toggle_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let has_facts = self.data.ready().is_some_and(|d| !d.facts.is_empty());
		if !has_facts || self.chains_open {
			return;
		}
		if !self.find_open && self.find_query.is_empty() && !self.find_input.read(cx).value().is_empty() {
			self.find_input.update(cx, |input, cx| input.set_value("", window, cx));
		}
		self.find_open = true;
		self.find_input.update(cx, |input, cx| input.focus(window, cx));
		cx.notify();
	}

	/// Clears the Find query and closes the Find field.
	pub(crate) fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		self.find_open = false;
		self.find_query.clear();
		self.find_input.update(cx, |input, cx| input.set_value("", window, cx));
		cx.notify();
	}

	/// Tiered Escape handler for the Graph page:
	/// 1. Close Find (keeping any open panel)
	/// 2. Close All-facts chain table
	/// 3. Fact panel -> back to Topic panel (or close if standalone)
	/// 4. Topic panel -> close panel and fly back
	/// 5. Zoomed canvas -> fly to whole space
	pub(crate) fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
		if self.find_open {
			self.close_find(window, cx);
			return true;
		}
		if self.chains_open {
			self.close_chains(window, cx);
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
		false
	}

	/// Opens the All-facts chain table overlay.
	pub(crate) fn open_chains(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.data.ready().is_some_and(|d| d.snapshot.is_some() && !d.facts.is_empty()) {
			if self.chain_query.is_empty() && !self.chain_search.read(cx).value().is_empty() {
				self.chain_search.update(cx, |input, cx| input.set_value("", window, cx));
			}
			self.chains_open = true;
			cx.notify();
		}
	}

	/// Closes the All-facts chain table overlay and clears its search query.
	pub(crate) fn close_chains(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		self.chains_open = false;
		self.chain_query.clear();
		self.chain_search.update(cx, |input, cx| input.set_value("", window, cx));
		cx.notify();
	}

	/// Toggles expand/collapse on one birth-source cluster in All-facts.
	pub(crate) fn toggle_cluster(&mut self, key: String, cx: &mut Context<Self>) {
		if !self.expanded_clusters.remove(&key) {
			self.expanded_clusters.insert(key);
		}
		cx.notify();
	}

	/// Toggles expand/collapse on one reasoning chain row in All-facts.
	pub(crate) fn toggle_chain(&mut self, id: String, cx: &mut Context<Self>) {
		if !self.expanded_chains.remove(&id) {
			self.expanded_chains.insert(id);
		}
		cx.notify();
	}

	/// Adds or removes `ids` from the All-facts selection set.
	pub(crate) fn toggle_chain_nodes(&mut self, ids: Vec<String>, select: bool, cx: &mut Context<Self>) {
		for id in ids {
			if select {
				self.chain_selection.insert(id);
			} else {
				self.chain_selection.remove(&id);
			}
		}
		cx.notify();
	}

	/// Clears all selected facts in the All-facts chain table.
	pub(crate) fn clear_chain_selection(&mut self, cx: &mut Context<Self>) {
		self.chain_selection.clear();
		cx.notify();
	}

	/// Expands all folded link chips in the open Topic or Fact panel.
	pub(crate) fn expand_links(&mut self, cx: &mut Context<Self>) {
		self.links_expanded = true;
		cx.notify();
	}

	/// Starts a Study lesson for `topic_id` via `Frame::start_topics_lesson`.
	pub(crate) fn study_topic(&mut self, topic_id: String, cx: &mut Context<Self>) {
		let scope = self.scope.clone();
		if let Some(frame) = self.frame.upgrade() {
			cx.defer(move |cx| frame.update(cx, |frame, cx| frame.start_topics_lesson(scope, vec![topic_id], cx)));
		}
	}

	/// Starts a Study lesson focused on one fact via `Frame::start_fact_lesson`.
	pub(crate) fn study_fact(&mut self, fact_id: String, name: String, statement: String, cx: &mut Context<Self>) {
		let scope = self.scope.clone();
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

	/// Jumps from a linked file chip inside `topic_pane` straight to that file on the space's Files tab.
	pub(crate) fn open_linked_file(&mut self, file_id: SharedString, cx: &mut Context<Self>) {
		let Some(space_id) = self.scope.clone() else { return };
		if let Some(frame) = self.frame.upgrade() {
			cx.defer(move |cx| frame.update(cx, |frame, cx| frame.open_inline_file(space_id, file_id, cx)));
		}
	}

	/// Starts AI fact extraction on locally linked searchable study files for the current topic.
	pub(crate) fn build_topic_files(&mut self, file_ids: Vec<SharedString>, cx: &mut Context<Self>) {
		let (Some(app), Some(space_id)) = (self.app.clone(), self.scope.clone()) else { return };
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
							let notice = crate::kit::notice::NoticeSpec { space_color: None, words: msg, error: false, undo: None };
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

	/// Opens a fact's originating lesson in-app, or opens/reveals its source file on disk.
	pub(crate) fn open_fact_source(&mut self, born: String, file_path: Option<String>, is_lesson: bool, cx: &mut Context<Self>) {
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
		let scope_owned = scope.as_ref().map(|s| s.to_string());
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

	/// Opens the `"Delete fact?"` confirmation dialog for `nodes` (`(id, name)` pairs).
	pub(crate) fn ask_delete_nodes(&mut self, nodes: Vec<(String, String)>, window: &mut Window, cx: &mut Context<Self>) {
		if nodes.is_empty() {
			return;
		}
		let back_to = window.focused(cx).unwrap_or_else(|| cx.focus_handle());
		let open = dialog::Open::new(back_to, window, cx);
		self.delete_modal = Some(DeleteNodesModal { open: Some(open), nodes, busy: false, error: None });
		cx.notify();
	}

	/// Opens the delete confirmation dialog for all facts currently selected in All-facts.
	pub(crate) fn ask_delete_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let Some(data) = self.data.ready() else { return };
		let nodes: Vec<(String, String)> = data
			.facts
			.iter()
			.filter(|f| self.chain_selection.contains(f.id.as_ref()))
			.map(|f| (f.id.to_string(), f.name.to_string()))
			.collect();
		self.ask_delete_nodes(nodes, window, cx);
	}

	/// Closes the delete confirmation dialog (unless a delete save is in flight).
	pub(crate) fn cancel_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if let Some(modal) = &mut self.delete_modal
			&& !modal.busy
		{
			if let Some(open) = &mut modal.open {
				open.close(window, cx);
			}
			cx.notify();
		}
	}

	/// Confirms deleting the nodes listed in `delete_modal` via `gs_services::graph::graph::delete_graph_node`.
	pub(crate) fn confirm_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let Some(modal) = &mut self.delete_modal else { return };
		if modal.busy {
			return;
		}
		let ids: Vec<String> = modal.nodes.iter().map(|(id, _)| id.clone()).collect();
		let Some(app) = self.app.clone() else {
			// Fixed test fixture: apply deletion in memory so layout tests verify the full flow.
			if let Some(data) = self.data.ready().cloned() {
				let dead: std::collections::HashSet<&str> = ids.iter().map(String::as_str).collect();
				let mut next = data;
				next.facts.retain(|f| !dead.contains(f.id.as_ref()));
				for t in &mut next.topics {
					t.members.retain(|m| !dead.contains(m.as_ref()));
				}
				next.topics.retain(|t| !t.members.is_empty());
				if let Some(snap) = &mut next.snapshot {
					snap.propositions.retain(|p| !dead.contains(p.id.as_ref()));
					snap.chains.retain(|c| !dead.contains(c.conclusion.as_ref()) && !c.premises.iter().any(|p| dead.contains(p.as_ref())));
				}
				self.apply_data(next, cx);
			}
			if let Some(modal) = &mut self.delete_modal
				&& let Some(open) = &mut modal.open
			{
				open.close(window, cx);
			}
			cx.notify();
			return;
		};
		modal.busy = true;
		modal.error = None;
		cx.notify();

		let scope = self.scope.clone();
		let scope_owned = scope.as_ref().map(|s| s.to_string());
		let window_handle = window.window_handle();
		self._delete = bridge::read(
			cx,
			"delete-graph-nodes",
			move || delete_graph_nodes(&app, scope_owned.as_deref(), &ids),
			move |page, result, cx| {
				if page.scope != scope {
					return;
				}
				page.finish_delete(result, window_handle, cx);
			},
		);
	}

	fn finish_delete(&mut self, result: Result<crate::records::graph::DeleteNodesOutcome, String>, window_handle: AnyWindowHandle, cx: &mut Context<Self>) {
		match result {
			Ok(outcome) => {
				for id in &outcome.deleted {
					self.chain_selection.remove(id);
					if self.selected_fact.as_deref() == Some(id.as_str()) {
						self.selected_fact = None;
					}
				}
				if !outcome.deleted.is_empty() {
					self.reload(cx);
				}
				self.settle_delete_modal(outcome.error, window_handle, cx);
			}
			Err(why) => self.settle_delete_modal(Some(why), window_handle, cx),
		}
		cx.notify();
	}

	fn settle_delete_modal(&mut self, error: Option<String>, window_handle: AnyWindowHandle, cx: &mut Context<Self>) {
		let Some(modal) = &mut self.delete_modal else { return };
		modal.busy = false;
		if let Some(err) = error {
			modal.error = Some(err.into());
			return;
		}
		update_later(window_handle, cx.entity(), cx, Self::cancel_delete);
	}

	/// Opens the native file picker to import notes files into the No-space graph.
	pub(crate) fn pick_import_notes(&mut self, cx: &mut Context<Self>) {
		if self.importing || self.scope.is_some() {
			return;
		}
		let page = cx.entity();
		let options = PickOptions { files: true, directories: false, multiple: true, prompt: Some("Add notes files".into()) };
		let on_pick = Rc::new(move |paths: Vec<PathBuf>, cx: &mut gpui_kit::App| {
			page.update(cx, |p, cx| p.import_notes_paths(paths, cx));
		});
		self._import = files_in::pick_paths(options, on_pick, cx);
	}

	/// Runs notes import on `paths` for the No-space graph.
	pub(crate) fn import_notes_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
		if paths.is_empty() || self.importing || self.scope.is_some() {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		self.importing = true;
		self.import_errors.clear();
		cx.notify();
		let scope = self.scope.clone();
		self._import = bridge::run(
			cx,
			"import-notes",
			async move { import_notes_files(app, paths).await },
			move |page, result, cx| {
				if page.scope != scope {
					return;
				}
				page.importing = false;
				match result {
					Ok(outcomes) => {
						page.import_errors = outcomes
							.into_iter()
							.filter_map(|r| r.error.map(|e| SharedString::from(format!("{}: {e}", r.file_name))))
							.collect();
						page.reload(cx);
					}
					Err(why) => {
						page.import_errors = vec![SharedString::from(why)];
					}
				}
				cx.notify();
			},
		);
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

	/// Toggles a sort column in the All-facts chain table.
	pub(crate) fn toggle_chain_sort(&mut self, col: ChainSortCol, cx: &mut Context<Self>) {
		self.chain_sort = next_sort(self.chain_sort, col);
		cx.notify();
	}

	/// Injects a fixed `GraphData` fixture in headless Mac tests.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn set_fixture(&mut self, scope: Option<SharedString>, data: Read<GraphData>, cx: &mut Context<Self>) {
		self.scope = scope;
		self.active = true;
		self.reset_view_state();
		self.data = data;
		self.data_version = self.data_version.wrapping_add(1);
		*self.scene_cache.borrow_mut() = None;
		cx.notify();
	}

	/// Closes the delete modal if its leave animation has finished.
	pub(crate) fn sweep_delete_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.delete_modal.as_ref().is_some_and(|m| m.open.as_ref().is_some_and(|o| o.gone(window, cx))) {
			self.delete_modal = None;
			cx.notify();
		}
	}
}
