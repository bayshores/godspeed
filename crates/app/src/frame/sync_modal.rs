//! Global "Sync files" modal state and actions on `Frame`. Owns per-file checkbox overrides,
//! single-send guards for rescanning and applying selections, and manual file picking/dropping.

use std::collections::HashSet;
use std::path::PathBuf;

use gpui_kit::{AnyElement, Context, SharedString, Task, Window};
use gs_core::spaces::sync_overview::SyncItemKind;
use gs_services::spaces::sync_all::{apply_sync_selection, scan_all_linked_folders, set_file_reminders_muted, snooze_manual_sync};

use super::Frame;
use crate::bridge;
use crate::kit::dialog::Open;
use crate::kit::files_in::{PickOptions, pick_paths};
use crate::kit::notice::NoticeSpec;
use crate::kit::sync_dialog::{SyncDialogView, sync_dialog};
use crate::later::update_later;
use crate::motion::moment::Moment;
use crate::records::files_ops::copy_paths_into_space;

/// Global Sync files modal and Home sync-band dismiss state.
#[derive(Default)]
pub(super) struct SyncState {
	modal: Option<SyncModal>,
	/// When the learner clicked "Later" on Home's sync band, so it fades out smoothly over 110 ms.
	pub(crate) home_band_dismissed: Option<Moment>,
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
	_picker: Task<()>,
}

impl Frame {
	pub(crate) fn sync_dialog_open(&self) -> bool {
		self.sync.modal.as_ref().is_some_and(|m| !m.open.closing())
	}

	/// Toggles the global Sync files dialog from the top bar.
	pub(crate) fn toggle_sync_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.sync_dialog_open() {
			self.close_sync_dialog(window, cx);
		} else {
			self.show_sync_dialog(window, cx);
		}
	}

	/// Opens the global Sync files overlay dialog from the top bar or Home's sync band.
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
			_picker: Task::ready(()),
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

	pub(crate) fn home_sync_dismissed(&self) -> Option<Moment> {
		self.sync.home_band_dismissed
	}

	pub(crate) fn dismiss_home_sync_band(&mut self, cx: &mut Context<Self>) {
		if self.sync.home_band_dismissed.is_none() {
			self.sync.home_band_dismissed = Some(Moment::now(cx));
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
		let total = retries.len() + extract.len() + keep_searchable.len();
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
							frame.sync.home_band_dismissed = None;
							frame.feed.update(cx, |feed, cx| feed.reload_sync(cx));
							update_later(frame.window, cx.entity(), cx, |frame, window, cx| frame.close_sync_dialog(window, cx));
							let word = if total == 1 { "file" } else { "files" };
							frame.notify_notice(NoticeSpec { space_color: None, words: format!("Synced {total} {word}.").into(), error: false, undo: None }, cx);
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
		let frame_entity = cx.entity();
		let sid = space_id.to_owned();
		let task = pick_paths(
			PickOptions { files: true, directories: false, multiple: true, prompt: Some("Add files".into()) },
			std::rc::Rc::new(move |paths, cx| frame_entity.update(cx, |f, cx| f.sync_copy_paths(&sid, paths, cx))),
			cx,
		);
		if let Some(modal) = &mut self.sync.modal {
			modal._picker = task;
		}
	}

	pub(crate) fn sync_copy_paths(&mut self, space_id: &str, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
		if paths.is_empty() {
			return;
		}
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
			"sync-copy-files",
			move || copy_paths_into_space(&app, &sid, &paths),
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
