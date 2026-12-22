//! Global "Sync files" modal state and actions on `Frame`. Owns per-file checkbox overrides,
//! single-send guards for rescanning and applying selections, and manual file picking/dropping.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::{AnyElement, App, Context, SharedString, Task, Window};
use gs_core::spaces::sync_overview::SyncItemKind;
use gs_services::spaces::sync_all::{apply_sync_selection, scan_all_linked_folders, set_file_reminders_muted, snooze_manual_sync};

use super::Frame;
use super::one_window::{add_files, say_if_refused};
use super::window::main_window;
use crate::bridge;
use crate::kit::dialog::Open;
use crate::kit::files_in::PickOptions;
use crate::kit::notice::NoticeSpec;
use crate::kit::sync_dialog::{SyncDialogView, file_noun, sync_dialog};
use crate::later::update_later;

/// Global Sync files modal state.
#[derive(Default)]
pub(super) struct SyncState {
	modal: Option<SyncModal>,
}

/// The Sync files dialog while open or leaving.
struct SyncModal {
	open: Open,
	/// `(space_id, file_id)` pairs the learner unchecked; newly arrived items default to checked.
	unchecked: HashSet<(String, String)>,
	busy: bool,
	scanning: bool,
	error: Option<SharedString>,
	_task: Task<()>,
}

impl Frame {
	pub(crate) fn sync_dialog_open(&self) -> bool {
		self.sync.modal.as_ref().is_some_and(|m| !m.open.closing())
	}

	/// Opens the global Sync files overlay dialog.
	pub(crate) fn show_sync_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.sync_dialog_open() {
			return;
		}
		self.feed.update(cx, |feed, cx| feed.reload_sync(cx));
		let back_to = window.focused(cx).unwrap_or_else(|| self.focus.clone());
		let open = Open::new(back_to, window, cx);
		self.sync.modal = Some(SyncModal {
			open,
			unchecked: HashSet::new(),
			busy: false,
			scanning: false,
			error: None,
			_task: Task::ready(()),
		});
		cx.notify();
	}

	pub(crate) fn close_sync_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if let Some(modal) = &mut self.sync.modal
			&& !modal.busy
		{
			modal.open.close(window, cx);
			cx.notify();
		}
	}

	pub(crate) fn sync_toggle_file(&mut self, space_id: &str, file_id: &str, cx: &mut Context<Self>) {
		let Some(modal) = &mut self.sync.modal else { return };
		let key = (space_id.to_owned(), file_id.to_owned());
		if !modal.unchecked.remove(&key) {
			modal.unchecked.insert(key);
		}
		cx.notify();
	}

	pub(crate) fn sync_toggle_space(&mut self, space_id: &str, file_ids: &[String], check: bool, cx: &mut Context<Self>) {
		let Some(modal) = &mut self.sync.modal else { return };
		for fid in file_ids {
			let key = (space_id.to_owned(), fid.clone());
			if check {
				modal.unchecked.remove(&key);
			} else {
				modal.unchecked.insert(key);
			}
		}
		cx.notify();
	}

	pub(crate) fn sync_rescan_all(&mut self, cx: &mut Context<Self>) {
		let Some(modal) = &mut self.sync.modal else { return };
		if modal.busy || modal.scanning {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		modal.scanning = true;
		modal.error = None;
		modal._task = bridge::read(
			cx,
			"scan-all-folders",
			move || scan_all_linked_folders(&app),
			|frame, result, cx| {
				if let Some(modal) = &mut frame.sync.modal {
					modal.scanning = false;
					if let Err(why) = result {
						modal.error = Some(format!("Couldn't scan folders: {why}").into());
					}
				}
				frame.feed.update(cx, |feed, cx| {
					let _ = feed.reread_spaces(cx);
					feed.reload_sync(cx);
				});
				cx.notify();
			},
		);
		cx.notify();
	}

	pub(crate) fn sync_apply_selected(&mut self, keep_only: bool, window: &mut Window, cx: &mut Context<Self>) {
		let Some(modal) = &self.sync.modal else { return };
		if modal.busy || modal.scanning {
			return;
		}
		let overview = self.feed.read(cx).sync_overview().to_vec();
		let mut retries = Vec::new();
		let mut extract = Vec::new();
		let mut keep_searchable = Vec::new();
		for space in &overview {
			for item in &space.items {
				if modal.unchecked.contains(&(space.space_id.clone(), item.file_id.clone())) {
					continue;
				}
				match item.kind {
					SyncItemKind::FailedRead => retries.push((space.space_id.clone(), item.file_id.clone())),
					SyncItemKind::WaitingApproval => {
						if keep_only {
							keep_searchable.push((space.space_id.clone(), item.file_id.clone()));
						} else {
							extract.push((space.space_id.clone(), item.file_id.clone()));
						}
					}
				}
			}
		}
		let n_extract = extract.len();
		let n_keep = keep_searchable.len();
		let n_retry = retries.len();
		let total = n_retry + n_extract + n_keep;
		if total == 0 {
			return;
		}
		let Some(app) = self.app.clone() else {
			self.close_sync_dialog(window, cx);
			return;
		};
		if let Some(modal) = &mut self.sync.modal {
			modal.busy = true;
			modal.error = None;
			modal._task = bridge::read(
				cx,
				"apply-sync-selection",
				move || apply_sync_selection(&app, &retries, &extract, &keep_searchable),
				move |frame, result, cx| {
					match result.and_then(|inner| inner) {
						Ok(()) => {
							if let Some(modal) = &mut frame.sync.modal {
								modal.busy = false;
							}
							frame.feed.update(cx, |feed, cx| feed.reload_sync(cx));
							update_later(frame.window, cx.entity(), cx, |frame, window, cx| frame.close_sync_dialog(window, cx));
							let notice = sync_applied_notice(n_extract, n_keep, n_retry);
							frame.notify_notice(NoticeSpec { space_color: None, words: notice, error: false, key: None }, cx);
						}
						Err(why) => {
							if let Some(modal) = &mut frame.sync.modal {
								modal.busy = false;
								modal.error = Some(why.into());
							}
						}
					}
					cx.notify();
				},
			);
		}
		cx.notify();
	}

	pub(crate) fn sync_snooze_space(&mut self, space_id: &str, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		let Some(modal) = &mut self.sync.modal else { return };
		if modal.busy || modal.scanning {
			return;
		}
		modal.busy = true;
		modal.error = None;
		let sid = space_id.to_owned();
		modal._task = bridge::read(
			cx,
			"snooze-manual-sync",
			move || snooze_manual_sync(&app, &sid),
			|frame, result, cx| {
				if let Some(modal) = &mut frame.sync.modal {
					modal.busy = false;
					if let Err(why) = result.and_then(|r| r) {
						modal.error = Some(why.into());
					}
				}
				frame.feed.update(cx, |feed, cx| feed.reload_sync(cx));
				cx.notify();
			},
		);
		cx.notify();
	}

	pub(crate) fn sync_toggle_mute(&mut self, space_id: &str, muted: bool, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		let Some(modal) = &mut self.sync.modal else { return };
		if modal.busy || modal.scanning {
			return;
		}
		modal.busy = true;
		modal.error = None;
		let sid = space_id.to_owned();
		modal._task = bridge::read(
			cx,
			"mute-file-reminders",
			move || set_file_reminders_muted(&app, &sid, muted),
			|frame, result, cx| {
				if let Some(modal) = &mut frame.sync.modal {
					modal.busy = false;
					if let Err(why) = result.and_then(|r| r) {
						modal.error = Some(why.into());
					}
				}
				frame.feed.update(cx, |feed, cx| feed.reload_sync(cx));
				cx.notify();
			},
		);
		cx.notify();
	}

	pub(crate) fn sync_add_files(&mut self, space_id: &str, cx: &mut Context<Self>) {
		let Some(modal) = &self.sync.modal else { return };
		if modal.busy || modal.scanning {
			return;
		}
		let options = PickOptions { files: true, directories: false, multiple: true, prompt: Some("Add files".into()) };
		self.pick_for_space(space_id.to_owned().into(), options, take_picked, cx);
	}

	/// Says why no picker opened: in the dialog while it is up, as it covers the notices.
	pub(super) fn say_no_picker(&mut self, why: SharedString, cx: &mut Context<Self>) {
		if let Some(modal) = self.sync.modal.as_mut().filter(|m| !m.open.closing()) {
			modal.error = Some(why);
			cx.notify();
		} else {
			self.notify_notice(NoticeSpec { space_color: None, words: why, error: true, key: None }, cx);
		}
	}

	pub(crate) fn sync_copy_paths(&mut self, space_id: &str, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
		if paths.is_empty() {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		// The file picker can stay open past the dialog: the files still go in, and a notice says
		// what was refused.
		if !self.sync_dialog_open() {
			add_files(&app, space_id.to_owned().into(), paths, say_if_refused, cx);
			return;
		}
		let Some(modal) = &mut self.sync.modal else { return };
		// The file picker can stay open while a scan or a save begins.
		if modal.busy || modal.scanning {
			let running = if modal.scanning { "scan" } else { "last change" };
			modal.error = Some(format!("Wait for the {running} to finish, then add the files again.").into());
			cx.notify();
			return;
		}
		modal.busy = true;
		modal.error = None;
		let frame = cx.weak_entity();
		let show = move |result: Result<(), String>, cx: &mut App| {
			// The window can close while the dialog is still busy.
			let Some(frame) = frame.upgrade() else { return say_if_refused(result, cx) };
			frame.update(cx, |frame, cx| {
				if let Some(modal) = &mut frame.sync.modal {
					modal.busy = false;
					modal.error = result.err().map(SharedString::from);
				}
				frame.feed.update(cx, |feed, cx| feed.reload_sync(cx));
				cx.notify();
			});
		};
		add_files(&app, space_id.to_owned().into(), paths, show, cx);
		cx.notify();
	}

	pub(super) fn render_sync_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
		if self.sync.modal.as_ref().is_some_and(|m| m.open.gone(window, cx)) {
			self.sync.modal = None;
		}
		let modal = self.sync.modal.as_ref()?;
		let open = modal.open.clone();
		let overview = self.feed.read(cx).sync_overview().to_vec();
		let frame = cx.entity();
		let close_frame = frame.clone();
		Some(sync_dialog(
			&open,
			SyncDialogView {
				overview: &overview,
				unchecked: &modal.unchecked,
				busy: modal.busy,
				scanning: modal.scanning,
				error: modal.error.as_ref(),
				frame: &frame,
			},
			move |window, cx| close_frame.update(cx, |f, cx| f.close_sync_dialog(window, cx)),
			window,
			cx,
		))
	}
}

/// Files picked with the dialog's Add files: the window open now takes them, whose dialog may show,
/// and with none open they go in all the same.
fn take_picked(app: &Arc<gs_services::App>, space_id: SharedString, paths: Vec<PathBuf>, cx: &mut App) {
	match main_window(cx) {
		Some((_, frame)) => frame.update(cx, |frame, cx| frame.sync_copy_paths(&space_id, paths, cx)),
		None => add_files(app, space_id, paths, say_if_refused, cx),
	}
}

/// Accurate toast text matching what the user actually chose in the Sync modal.
fn sync_applied_notice(extracted: usize, kept_searchable: usize, retried: usize) -> SharedString {
	let mut parts = Vec::new();
	if kept_searchable > 0 {
		parts.push(format!("Kept {kept_searchable} {} searchable", file_noun(kept_searchable)));
	}
	if extracted > 0 {
		parts.push(format!("Building facts for {extracted} {}", file_noun(extracted)));
	}
	if retried > 0 {
		let verb = if parts.is_empty() { "Retrying" } else { "retrying" };
		parts.push(format!("{verb} {retried} {}", file_noun(retried)));
	}
	if parts.is_empty() {
		return "Files updated.".into();
	}
	format!("{}.", parts.join(", ")).into()
}

#[cfg(test)]
mod tests {
	use super::sync_applied_notice;

	#[test]
	fn sync_applied_notice_reports_exact_action_taken() {
		assert_eq!(sync_applied_notice(0, 1, 0), "Kept 1 file searchable.");
		assert_eq!(sync_applied_notice(0, 10, 0), "Kept 10 files searchable.");
		assert_eq!(sync_applied_notice(3, 0, 0), "Building facts for 3 files.");
		assert_eq!(sync_applied_notice(0, 0, 2), "Retrying 2 files.");
		assert_eq!(sync_applied_notice(2, 0, 1), "Building facts for 2 files, retrying 1 file.");
		assert_eq!(sync_applied_notice(0, 4, 1), "Kept 4 files searchable, retrying 1 file.");
	}
}
