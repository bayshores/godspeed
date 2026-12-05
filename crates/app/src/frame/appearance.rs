//! Boot appearance sync, live text-size scaling, the "What's new" release notes dialog, and
//! page-owned modal collection for `Frame`.

use gpui_kit::{AnyElement, Context, Entity, SharedString, Window};

use super::Frame;
use crate::later::update_later;
use crate::kit::deadlines::dialog::deadline_dialog_overlay;
use crate::kit::dialog::Open;
use crate::kit::files_tab::cards::files_confirm_dialog;
use crate::kit::files_tab::drawer::drawer_confirm_dialog;
use crate::kit::graph::graph_dialog;
use crate::kit::lesson::more::lesson_dialog;
use crate::kit::mock::end_dialog as mock_end_dialog;
use crate::kit::whats_new::{ChangelogEntryRecord, WhatsNewModal, entries_since, release_notes_for, whats_new_overlay};
use crate::pages::{Place, SpacePage};
use crate::records::settings_page::{AppearanceSettingsRecord, BootLaunch};
use crate::records::spaces::Space;

impl Frame {
	pub(super) fn finish_boot(&mut self, result: Result<BootLaunch, String>, cx: &mut Context<Self>) {
		let boot = match result {
			Ok(data) => data,
			Err(why) => {
				eprintln!("[frame] boot launch read failed: {why}");
				return;
			}
		};
		self.apply_appearance(boot.appearance.clone(), cx);
		self.apply_boot_first_run(&boot, cx);
		// The space the last launch ended in, unless the learner has gone to one already.
		if self.last_space.is_none() {
			self.last_space = boot.active_space.clone();
		}
		if boot.onboarding && self.first_run.allow_onboarding {
			return;
		}
		let Some(since) = boot.whats_new_since else { return };
		let entries = entries_since(&since, gs_base::config::VERSION);
		if entries.is_empty() {
			return;
		}
		update_later(self.window, cx.entity(), cx, move |frame, window, cx| frame.open_whats_new_entries(entries, window, cx));
	}

	/// Applies saved appearance choices alongside the current `view_state.text_size` to Quiet's look.
	pub(crate) fn apply_appearance(&mut self, appearance: AppearanceSettingsRecord, cx: &mut Context<Self>) {
		self.appearance = appearance;
		let spec = self.appearance.to_spec(self.view_state.state().text_size);
		crate::look::apply_appearance(&spec, cx);
		cx.notify();
	}

	/// Persists a new text size rung in `view_state` and re-derives Quiet's look live.
	pub(crate) fn set_text_size(&mut self, size: f32, cx: &mut Context<Self>) {
		self.view_state.set_text_size(size);
		let spec = self.appearance.to_spec(self.view_state.state().text_size);
		crate::look::apply_appearance(&spec, cx);
		self.changes.settings += 1;
		cx.notify();
	}

	/// Opens the "What's new" dialog for entries since `since`, or this version's release notes.
	pub(crate) fn show_whats_new(&mut self, since: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
		let entries = match since {
			Some(s) => entries_since(&s, gs_base::config::VERSION),
			None => release_notes_for(gs_base::config::VERSION),
		};
		if !entries.is_empty() {
			self.open_whats_new_entries(entries, window, cx);
		}
	}

	fn open_whats_new_entries(&mut self, entries: Vec<ChangelogEntryRecord>, window: &mut Window, cx: &mut Context<Self>) {
		if self.whats_new.as_ref().is_some_and(|m| m.open.as_ref().is_some_and(|o| !o.closing())) {
			return;
		}
		let back_to = window.focused(cx).unwrap_or_else(|| self.focus.clone());
		self.whats_new = Some(WhatsNewModal { open: Some(Open::new(back_to, window, cx)), entries });
		cx.notify();
	}

	/// Collects all active page-owned and release-notes modal overlays to mount over the frame.
	pub(super) fn page_modals_drawn(&mut self, frame: &Entity<Self>, all_spaces: &[Space], teacher: &SharedString, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
		let shown = self.place.shown().clone();
		let deadlines_modal = if matches!(shown, Place::Space { page: SpacePage::Deadlines, .. }) {
			let mut dl_tab_dialog = self.deadlines.read(cx).dialog.clone();
			let rendered = deadline_dialog_overlay(&mut dl_tab_dialog, window, cx);
			if dl_tab_dialog.is_none() && self.deadlines.read(cx).dialog.is_some() {
				self.deadlines.update(cx, |p, _| p.dialog = None);
			}
			rendered
		} else {
			None
		};
		let deadline_detail_modal = if matches!(shown, Place::Deadline(_)) {
			let mut dl_detail_dialog = self.deadline_detail.read(cx).dialog.clone();
			let rendered = deadline_dialog_overlay(&mut dl_detail_dialog, window, cx);
			if dl_detail_dialog.is_none() && self.deadline_detail.read(cx).dialog.is_some() {
				self.deadline_detail.update(cx, |p, _| p.dialog = None);
			}
			rendered
		} else {
			None
		};
		let frame_wn = frame.clone();
		let whats_new_modal = whats_new_overlay(
			&mut self.whats_new,
			move |window, cx| {
				frame_wn.update(cx, |frame, cx| {
					if let Some(modal) = &mut frame.whats_new
						&& let Some(open) = &mut modal.open
					{
						open.close(window, cx);
					}
					cx.notify();
				});
			},
			window,
			cx,
		);
		[
			self.space_dialog_drawn(teacher, window, cx),
			matches!(shown, Place::Study(_) | Place::SavedLesson(_)).then(|| crate::look::quiet::study_modals(&self.ask_page, all_spaces, window, cx)).flatten(),
			matches!(shown, Place::SavedLesson(_)).then(|| lesson_dialog(&self.lesson, all_spaces, teacher, window, cx)).flatten(),
			matches!(shown, Place::SavedLesson(_)).then(|| {
				let color = self.lesson.read(cx).space.as_deref().and_then(|id| all_spaces.iter().find(|s| s.id.as_ref() == id)).map(|s| s.color_index);
				self.lesson.update(cx, |page, cx| page.enlarged_view(color, window, cx))
			}).flatten(),
			matches!(shown, Place::Space { page: SpacePage::Files, .. }).then(|| files_confirm_dialog(&self.files, window, cx)).flatten(),
			drawer_confirm_dialog(&self.file_tree, window, cx),
			matches!(shown, Place::Mock { .. }).then(|| mock_end_dialog(&self.mock, teacher, window, cx)).flatten(),
			deadlines_modal,
			deadline_detail_modal,
			matches!(shown, Place::Space { page: SpacePage::Graph, .. } | Place::Graph).then(|| graph_dialog(&self.graph, window, cx)).flatten(),
			whats_new_modal,
			self.restart_confirm_drawn(teacher, window, cx),
		]
		.into_iter()
		.flatten()
		.collect()
	}
}
