//! State and service actions for Settings (`Place::Settings`): General, Appearance, Teacher and
//! Plugins section routing.

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{Context, Entity, SharedString, Subscription, Task, WeakEntity, Window};
use gs_base::events::EventKind;
use gs_json::{Json, json};

mod look;

pub(crate) use look::plain_start;

use super::settings_plugins::SettingsPluginsPage;
use super::settings_teacher::SettingsTeacherPage;
use super::settings_teaching::SettingsTeachingPage;
use crate::bridge;
use crate::frame::Frame;
use crate::kit::files_in::{PickOptions, pick_paths};
use crate::reading::TeacherText;
use crate::records::Read;
use crate::records::files_ops::{open_vault_path, reveal_or_open_path};
use crate::records::settings_page::{
	AppearanceSettingsRecord, SettingsSnapshot, general_bool_patch, patch_general_now, put_appearance_now, read_settings_snapshot, vault_path_body,
};

const SETTINGS_EVENTS: &[EventKind] = &[EventKind::RecordChanged, EventKind::VaultNotesChanged, EventKind::RulesChanged, EventKind::AgentNotesChanged, EventKind::SpacesChanged];

/// Settings sections in the Linear-style sidebar order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum SettingsSection {
	#[default]
	General,
	Appearance,
	Teacher,
	Plugins,
}

impl SettingsSection {
	pub(crate) const ALL: [SettingsSection; 4] = [SettingsSection::General, SettingsSection::Appearance, SettingsSection::Teacher, SettingsSection::Plugins];

	pub(crate) fn id(self) -> &'static str {
		match self {
			SettingsSection::General => "general",
			SettingsSection::Appearance => "appearance",
			SettingsSection::Teacher => "teacher",
			SettingsSection::Plugins => "plugins",
		}
	}

	pub(crate) fn label(self) -> &'static str {
		match self {
			SettingsSection::General => "General",
			SettingsSection::Appearance => "Appearance",
			SettingsSection::Teacher => "Teacher",
			SettingsSection::Plugins => "Plugins",
		}
	}
}

/// The Appearance preview's prose.
const PREVIEW: &str = "#### Why a derivative is a slope\n\nZoom in on a smooth curve and it **looks straight**.\n\nThat line's slope *is* the derivative at the point.\n\n#### Picking the line\n\nTake two points and slide one toward the other.";

pub(crate) struct SettingsPage {
	app: Option<Arc<gs_services::App>>,
	frame: WeakEntity<Frame>,
	active: bool,
	pub(crate) section: SettingsSection,
	pub(crate) record: Read<SettingsSnapshot>,
	pub(crate) error: Option<SharedString>,
	pub(crate) saving: bool,
	pub(crate) vault_busy: bool,
	pub(crate) vault_error: Option<SharedString>,
	pub(crate) vault_typing: bool,
	pub(crate) vault_path_input: Entity<InputState>,
	pub(crate) font_search_input: Entity<InputState>,
	pub(crate) font_query: String,
	/// The Text size slider's stop while its knob is dragged; the app keeps its size until it is let go.
	pub(crate) size_draft: Option<usize>,
	pub(crate) teacher: Entity<SettingsTeacherPage>,
	pub(crate) teaching: Entity<SettingsTeachingPage>,
	pub(crate) plugins: Entity<SettingsPluginsPage>,
	/// The Appearance tab's sample of teaching prose, drawn as a lesson draws it.
	pub(crate) preview: Entity<TeacherText>,
	pub(crate) look: look::LookState,
	_events: Task<()>,
	_read: Task<()>,
	_save: Task<()>,
	_vault: Task<()>,
	_picker: Task<()>,
	_subs: Vec<Subscription>,
}

impl SettingsPage {
	pub(crate) fn new(frame: WeakEntity<Frame>, app: Option<Arc<gs_services::App>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
		let events = app
			.as_ref()
			.map(|app| {
				bridge::on_event(&app.events, SETTINGS_EVENTS, cx, |page, _, cx| {
					if page.active {
						page.refresh_on_event(cx);
					}
				})
			})
			.unwrap_or_else(|| Task::ready(()));
		let vault_path_input = cx.new(|cx| InputState::new(window, cx).placeholder("/Users/you/Notes"));
		let font_search_input = cx.new(|cx| InputState::new(window, cx).placeholder("Search fonts…"));
		let sub_font = cx.subscribe_in(&font_search_input, window, |this, input, event, _, cx| {
			if matches!(event, InputEvent::Change) {
				this.font_query = input.read(cx).value().to_string();
				cx.notify();
			}
		});
		let sub_vault = cx.subscribe_in(&vault_path_input, window, |this, _, event, _, cx| match event {
			InputEvent::Change => {
				this.vault_error = None;
				cx.notify();
			}
			InputEvent::PressEnter { .. } => this.submit_vault_field(cx),
			_ => {}
		});
		let teacher = cx.new(|cx| SettingsTeacherPage::new(app.clone(), window, cx));
		let teaching = cx.new(|cx| SettingsTeachingPage::new(app.clone(), window, cx));
		let plugins = cx.new(|cx| SettingsPluginsPage::new(app.clone(), cx));
		let preview = cx.new(|cx| TeacherText::new(PREVIEW, None, cx));
		let sub_teacher = cx.observe(&teacher, |_, _, cx| cx.notify());
		let sub_teaching = cx.observe(&teaching, |_, _, cx| cx.notify());
		let sub_plugins = cx.observe(&plugins, |_, _, cx| cx.notify());
		Self {
			app,
			frame,
			active: false,
			section: SettingsSection::General,
			record: Read::Waiting { since: cx.background_executor().now() },
			error: None,
			saving: false,
			vault_busy: false,
			vault_error: None,
			vault_typing: false,
			vault_path_input,
			font_search_input,
			font_query: String::new(),
			size_draft: None,
			teacher,
			teaching,
			plugins,
			preview,
			look: look::LookState::default(),
			_events: events,
			_read: Task::ready(()),
			_save: Task::ready(()),
			_vault: Task::ready(()),
			_picker: Task::ready(()),
			_subs: vec![sub_font, sub_vault, sub_teacher, sub_teaching, sub_plugins],
		}
	}

	pub(crate) fn open(&mut self, cx: &mut Context<Self>) {
		self.active = true;
		self.error = None;
		self.vault_error = None;
		let teacher_active = self.section == SettingsSection::Teacher;
		self.teacher.update(cx, |t, cx| t.set_active(teacher_active, cx));
		if self.app.is_some() {
			if !matches!(self.record, Read::Ready(_)) {
				self.record = Read::Waiting { since: cx.background_executor().now() };
			}
			self.reload(cx);
			if teacher_active {
				self.teaching.update(cx, SettingsTeachingPage::reload);
			} else {
				self.reload_section(self.section, true, cx);
			}
		}
		cx.notify();
	}

	/// Pauses Settings event refreshes when navigating away from `Place::Settings`, and drops a drag
	/// that was not let go. Returns whether that drag had the window showing a look nobody saved.
	pub(crate) fn leave_settings(&mut self, cx: &mut Context<Self>) -> bool {
		self.active = false;
		self._read = Task::ready(());
		self.teacher.update(cx, |t, cx| t.set_active(false, cx));
		self.size_draft = None;
		let (dark, color) = (self.look.dark_draft.take(), self.look.color_draft.take());
		dark.is_some() || color.is_some()
	}

	fn refresh_on_event(&mut self, cx: &mut Context<Self>) {
		self.reload(cx);
		self.reload_section(self.section, false, cx);
	}

	fn reload_section(&mut self, section: SettingsSection, include_remote: bool, cx: &mut Context<Self>) {
		match section {
			SettingsSection::General | SettingsSection::Appearance => {}
			// The tab's opening starts its own reads, the web search's among them.
			SettingsSection::Teacher => {
				self.teacher.update(cx, SettingsTeacherPage::reload);
				self.teaching.update(cx, SettingsTeachingPage::reload_local);
			}
			SettingsSection::Plugins => self.plugins.update(cx, |p, cx| {
				if include_remote { p.reload(cx) } else { p.reload_installed(cx) }
			}),
		}
	}

	pub(crate) fn reload(&mut self, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		let (picks, busy) = self.look.mark();
		self._read = bridge::read(cx, "read-settings", move || read_settings_snapshot(&app), move |page, result, cx| {
			match result.and_then(|r| r) {
				Ok(mut snap) => {
					// The look's own line keeps the page's look: a read that a pick, a save or a read
					// of the look overlapped may hold an older one, so it keeps the page's.
					let (picks_now, busy_now) = page.look.mark();
					if (busy || busy_now || picks_now != picks)
						&& let Read::Ready(shown) = &page.record
					{
						snap.appearance = shown.appearance.clone();
					}
					page.record = Read::Ready(snap);
					// Appearance shows the kept picture on its tile whichever background is picked.
					let _ = page.frame.update(cx, |frame, cx| frame.read_kept_picture(cx));
				}
				Err(why) => {
					eprintln!("[settings] couldn't read settings: {why}");
					page.record = Read::Failed(why);
				}
			}
			cx.notify();
		});
	}

	pub(crate) fn select_section(&mut self, section: SettingsSection, cx: &mut Context<Self>) {
		if self.section == section {
			return;
		}
		self.section = section;
		self.error = None;
		let teacher_active = self.active && section == SettingsSection::Teacher;
		self.teacher.update(cx, |t, cx| t.set_active(teacher_active, cx));
		if self.active && self.app.is_some() {
			if matches!(section, SettingsSection::General | SettingsSection::Appearance) {
				self.reload(cx);
			} else if teacher_active {
				self.teaching.update(cx, SettingsTeachingPage::reload);
			} else {
				self.reload_section(section, true, cx);
			}
		}
		cx.notify();
	}

	pub(crate) fn toggle_general_bool(&mut self, field: &'static str, value: bool, cx: &mut Context<Self>) {
		if self.saving {
			return;
		}
		let prev = self.record.ready().cloned();
		if let Read::Ready(snap) = &mut self.record {
			match field {
				"sounds" => snap.general.sounds = value,
				"startupSound" => snap.general.startup_sound = value,
				"deadlineReminders" => snap.general.deadline_reminders = value,
				"menuBarCountdown" => snap.general.menu_bar_countdown = value,
				"autoUpdate" => snap.general.auto_update = value,
				_ => {}
			}
			let sounds = snap.general.sound_settings();
			let _ = self.frame.update(cx, |frame, cx| {
				frame.sync_sound_settings(sounds);
				cx.notify();
			});
		}
		let Some(app) = self.app.clone() else {
			cx.notify();
			return;
		};
		let patch = general_bool_patch(field, value);
		self.saving = true;
		self.error = None;
		cx.notify();
		self._save = bridge::read(cx, "patch-general-settings", move || patch_general_now(&app, &patch), move |page, result, cx| {
			page.saving = false;
			match result.and_then(|r| r) {
				Ok(()) => page.reload(cx),
				Err(why) => {
					eprintln!("[settings] couldn't patch general.{field}: {why}");
					if let Some(old) = prev {
						let sounds = old.general.sound_settings();
						let _ = page.frame.update(cx, |frame, _| frame.sync_sound_settings(sounds));
						page.record = Read::Ready(old);
					}
					page.error = Some(why.into());
				}
			}
			cx.notify();
		});
	}

	pub(crate) fn save_appearance(&mut self, next: AppearanceSettingsRecord, cx: &mut Context<Self>) {
		if self.saving {
			return;
		}
		let prev = self.record.ready().cloned();
		if let Read::Ready(snap) = &mut self.record {
			snap.appearance = next.clone();
		}
		let _ = self.frame.update(cx, |frame, cx| frame.apply_appearance(next.clone(), cx));
		let Some(app) = self.app.clone() else {
			cx.notify();
			return;
		};
		self.saving = true;
		self.error = None;
		cx.notify();
		let saved_next = next.clone();
		self._save = bridge::read(cx, "put-appearance-settings", move || put_appearance_now(&app, &saved_next), move |page, result, cx| {
			page.saving = false;
			match result.and_then(|r| r) {
				Ok(()) => page.reload(cx),
				Err(why) => {
					eprintln!("[settings] couldn't save appearance: {why}");
					if let Some(old) = prev {
						let _ = page.frame.update(cx, |frame, cx| frame.apply_appearance(old.appearance.clone(), cx));
						page.record = Read::Ready(old);
					}
					page.error = Some(why.into());
				}
			}
			cx.notify();
		});
	}

	pub(crate) fn open_font_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		self.font_query.clear();
		self.font_search_input.update(cx, |input, cx| {
			input.set_value(String::new(), window, cx);
			input.focus(window, cx);
		});
		cx.notify();
	}

	pub(crate) fn pick_font(&mut self, family: Option<String>, cx: &mut Context<Self>) {
		let mut next = self.record.ready().map(|s| s.appearance.clone()).unwrap_or_default();
		next.font_family = family.map(|f| f.trim().to_owned()).filter(|f| !f.is_empty());
		self.save_appearance(next, cx);
	}

	/// The Text size slider's stop while its knob is dragged: only the number follows.
	pub(crate) fn slide_text_size(&mut self, stop: usize, cx: &mut Context<Self>) {
		// The sliders hear the pointer until the next frame is drawn, also once Settings was left.
		if !self.active {
			return;
		}
		self.size_draft = Some(stop);
		cx.notify();
	}

	/// The whole app takes `size`: the knob was let go, clicked or stepped with a key.
	pub(crate) fn set_text_size(&mut self, size: f32, cx: &mut Context<Self>) {
		self.size_draft = None;
		let _ = self.frame.update(cx, |frame, cx| frame.set_text_size(size, cx));
		cx.notify();
	}

	pub(crate) fn pick_vault_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.vault_busy {
			return;
		}
		if self.app.is_none() {
			self.open_vault_field(window, cx);
			return;
		}
		let (page, failed) = (cx.weak_entity(), cx.weak_entity());
		self._picker = pick_paths(
			PickOptions { files: false, directories: true, multiple: false, prompt: Some("Pick a notes folder".into()) },
			Rc::new(move |paths, cx| {
				if let Some(path) = paths.into_iter().next() {
					let _ = page.update(cx, |page, cx| page.land_picked_folder(&path.to_string_lossy(), cx));
				}
			}),
			move |why, cx| {
				let _ = failed.update(cx, |page, cx| {
					page.vault_error = Some(why);
					cx.notify();
				});
			},
			cx,
		);
	}

	/// The folder chosen in the picker, which stays open while the keys behind it still work: one
	/// chosen while another change runs is not taken, and the card says so.
	pub(crate) fn land_picked_folder(&mut self, path: &str, cx: &mut Context<Self>) {
		if self.vault_busy {
			self.vault_error = Some("Wait for the last change to finish, then pick the folder again.".into());
			cx.notify();
			return;
		}
		self.link_vault(path, cx);
	}

	pub(crate) fn open_vault_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let initial = self.record.ready().and_then(|s| s.vault.as_ref()?.folder.as_ref()).map(|f| f.path.clone()).unwrap_or_default();
		self.vault_typing = true;
		self.vault_error = None;
		self.vault_path_input.update(cx, |input, cx| {
			input.set_value(initial, window, cx);
			input.focus(window, cx);
		});
		cx.notify();
	}

	pub(crate) fn cancel_vault_field(&mut self, cx: &mut Context<Self>) {
		self.vault_typing = false;
		self.vault_error = None;
		cx.notify();
	}

	pub(crate) fn submit_vault_field(&mut self, cx: &mut Context<Self>) {
		let path = self.vault_path_input.read(cx).value().trim().to_owned();
		if path.is_empty() {
			self.vault_error = Some("Enter a folder path.".into());
			cx.notify();
			return;
		}
		self.change_vault_field(vault_path_body(Some(&path)), cx);
	}

	pub(crate) fn link_vault(&mut self, path: &str, cx: &mut Context<Self>) {
		self.change_vault_field(vault_path_body(Some(path)), cx);
	}

	pub(crate) fn unlink_vault(&mut self, cx: &mut Context<Self>) {
		self.change_vault_field(vault_path_body(None), cx);
	}

	pub(crate) fn set_vault_words(&mut self, words: &'static str, cx: &mut Context<Self>) {
		self.change_vault_field(json!({ "words": words }), cx);
	}

	fn change_vault_field(&mut self, body: Json, cx: &mut Context<Self>) {
		if self.vault_busy {
			return;
		}
		let Some(app) = self.app.clone() else {
			if let Read::Ready(snap) = &mut self.record
				&& let Some(vault) = &mut snap.vault
			{
				if let Some(words) = body["words"].as_str() {
					vault.words = words.to_owned();
				}
				if body.get("path").is_some_and(Json::is_null) {
					vault.folder = None;
					vault.state = gs_services::vault::VaultHealth::None;
				}
			}
			self.vault_typing = false;
			cx.notify();
			return;
		};
		self.vault_busy = true;
		self.vault_error = None;
		cx.notify();
		self._vault = bridge::read(cx, "change-vault", move || gs_services::vault::change_vault(&app, &body), |page, result, cx| {
			page.vault_busy = false;
			match result.and_then(|r| r) {
				Ok(next) => {
					page.vault_typing = false;
					if let Read::Ready(snap) = &mut page.record {
						snap.vault = Some(next);
					}
				}
				Err(why) => page.vault_error = Some(why.into()),
			}
			cx.notify();
		});
	}

	pub(crate) fn retry_vault(&mut self, cx: &mut Context<Self>) {
		if self.vault_busy {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		self.vault_busy = true;
		self.vault_error = None;
		cx.notify();
		self._vault = bridge::read(cx, "retry-vault", move || gs_services::vault::retry_vault(&app), |page, result, cx| {
			page.vault_busy = false;
			match result.and_then(|r| r) {
				Ok(next) => {
					if let Read::Ready(snap) = &mut page.record {
						snap.vault = Some(next);
					}
				}
				Err(why) => page.vault_error = Some(why.into()),
			}
			cx.notify();
		});
	}

	pub(crate) fn reveal_folder(&mut self, path: SharedString, cx: &mut Context<Self>) {
		self.error = reveal_or_open_path(path.as_ref(), true).err().map(SharedString::from);
		cx.notify();
	}

	pub(crate) fn open_vault_folder(&mut self, cx: &mut Context<Self>) {
		let Some(vault) = self.record.ready().and_then(|s| s.vault.as_ref()) else { return };
		let Some(folder) = &vault.folder else { return };
		self.vault_error = open_vault_path(&folder.path, vault.obsidian).err().map(SharedString::from);
		cx.notify();
	}

	pub(crate) fn open_release_notes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let _ = self.frame.update(cx, |frame, cx| frame.show_whats_new(None, window, cx));
	}

	pub(crate) fn check_updates(&mut self, cx: &mut Context<Self>) {
		let _ = self.frame.update(cx, |frame, cx| frame.check_for_updates(cx));
	}

	pub(crate) fn restart_to_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let _ = self.frame.update(cx, |frame, cx| frame.request_restart_to_update(window, cx));
	}

	pub(crate) fn report_bug(&mut self, _cx: &mut Context<Self>) {
		crate::os::bug_report::open();
	}

	/// Closes the top open inline editor, confirmation, or sub-view inside the active Settings tab.
	/// Returns `false` when nothing inside Settings is open so Esc leaves Settings.
	pub(crate) fn escape(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
		match self.section {
			SettingsSection::General if self.vault_typing => {
				self.cancel_vault_field(cx);
				true
			}
			SettingsSection::General | SettingsSection::Appearance => false,
			SettingsSection::Teacher => self.teaching.update(cx, |teaching, cx| teaching.escape(window, cx)) || self.teacher.update(cx, SettingsTeacherPage::escape),
			SettingsSection::Plugins => self.plugins.update(cx, SettingsPluginsPage::escape),
		}
	}

	/// Seeds deterministic Settings state for Mac headless layout checks and screenshots.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn set_fixture(&mut self, snap: SettingsSnapshot, section: SettingsSection, cx: &mut Context<Self>) {
		self.section = section;
		self.record = Read::Ready(snap);
		self.error = None;
		self.saving = false;
		self.vault_busy = false;
		self.vault_error = None;
		self.vault_typing = false;
		cx.notify();
	}
}
