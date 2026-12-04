//! State and service actions for Settings (`Place::Settings`): General, Appearance, Teacher,
//! Teaching, and Plugins section routing.

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{Context, Entity, SharedString, Subscription, Task, WeakEntity, Window};
use gs_base::events::EventKind;
use gs_core::records::settings::is_hex_color;
use gs_json::{Json, json};

use super::settings_plugins::SettingsPluginsPage;
use super::settings_teacher::SettingsTeacherPage;
use super::settings_teaching::SettingsTeachingPage;
use crate::bridge;
use crate::frame::Frame;
use crate::kit::files_in::{PickOptions, pick_paths};
use crate::kit::notice::NoticeSpec;
use crate::reading::TeacherText;
use crate::records::Read;
use crate::records::files_ops::reveal_or_open_path;
use crate::records::settings_page::{
	AppearanceSettingsRecord, SettingsSnapshot, change_vault_now, general_bool_patch, patch_general_now, put_appearance_now, read_settings_snapshot, retry_vault_now, vault_path_body,
};

const SETTINGS_EVENTS: &[EventKind] = &[EventKind::RecordChanged, EventKind::VaultNotesChanged, EventKind::RulesChanged];

/// Settings sections in the Linear-style sidebar order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum SettingsSection {
	#[default]
	General,
	Appearance,
	Teacher,
	Teaching,
	Plugins,
}

impl SettingsSection {
	pub(crate) const ALL: [SettingsSection; 5] = [
		SettingsSection::General,
		SettingsSection::Appearance,
		SettingsSection::Teacher,
		SettingsSection::Teaching,
		SettingsSection::Plugins,
	];

	pub(crate) fn id(self) -> &'static str {
		match self {
			SettingsSection::General => "general",
			SettingsSection::Appearance => "appearance",
			SettingsSection::Teacher => "teacher",
			SettingsSection::Teaching => "teaching",
			SettingsSection::Plugins => "plugins",
		}
	}

	pub(crate) fn label(self) -> &'static str {
		match self {
			SettingsSection::General => "General",
			SettingsSection::Appearance => "Appearance",
			SettingsSection::Teacher => "Teacher",
			SettingsSection::Teaching => "Teaching",
			SettingsSection::Plugins => "Plugins",
		}
	}
}

/// The Appearance preview's prose (`appearance-section.tsx` Preview).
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
	pub(crate) custom_hex_input: Entity<InputState>,
	pub(crate) custom_hex_open: bool,
	pub(crate) custom_hex_error: Option<SharedString>,
	pub(crate) font_search_input: Entity<InputState>,
	pub(crate) font_query: String,
	pub(crate) font_menu_open: bool,
	pub(crate) teacher: Entity<SettingsTeacherPage>,
	pub(crate) teaching: Entity<SettingsTeachingPage>,
	pub(crate) plugins: Entity<SettingsPluginsPage>,
	/// The Appearance tab's sample of teaching prose, drawn as a lesson draws it.
	pub(crate) preview: Entity<TeacherText>,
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
		let custom_hex_input = cx.new(|cx| InputState::new(window, cx).placeholder("#182230"));
		let font_search_input = cx.new(|cx| InputState::new(window, cx).placeholder("Search fonts..."));
		let sub_font = cx.subscribe_in(&font_search_input, window, |this, input, event, _, cx| {
			if matches!(event, InputEvent::Change) {
				this.font_query = input.read(cx).value().to_string();
				cx.notify();
			}
		});
		let sub_hex = cx.subscribe_in(&custom_hex_input, window, |this, _, event, _, cx| match event {
			InputEvent::Change => {
				this.custom_hex_error = None;
				cx.notify();
			}
			InputEvent::PressEnter { .. } => this.apply_custom_hex(cx),
			_ => {}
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
			custom_hex_input,
			custom_hex_open: false,
			custom_hex_error: None,
			font_search_input,
			font_query: String::new(),
			font_menu_open: false,
			teacher,
			teaching,
			plugins,
			preview,
			_events: events,
			_read: Task::ready(()),
			_save: Task::ready(()),
			_vault: Task::ready(()),
			_picker: Task::ready(()),
			_subs: vec![sub_font, sub_hex, sub_vault, sub_teacher, sub_teaching, sub_plugins],
		}
	}

	pub(crate) fn open(&mut self, cx: &mut Context<Self>) {
		self.active = true;
		self.error = None;
		self.vault_error = None;
		self.font_menu_open = false;
		let teacher_active = self.section == SettingsSection::Teacher;
		self.teacher.update(cx, |t, cx| t.set_active(teacher_active, cx));
		if self.app.is_some() {
			if !matches!(self.record, Read::Ready(_)) {
				self.record = Read::Waiting { since: cx.background_executor().now() };
			}
			self.reload(cx);
			if !teacher_active {
				self.reload_section(self.section, true, cx);
			}
		}
		cx.notify();
	}

	/// Pauses Settings event refreshes when navigating away from `Place::Settings`.
	pub(crate) fn leave_settings(&mut self, cx: &mut Context<Self>) {
		self.active = false;
		self._read = Task::ready(());
		self.teacher.update(cx, |t, cx| t.set_active(false, cx));
	}

	fn refresh_on_event(&mut self, cx: &mut Context<Self>) {
		self.reload(cx);
		self.reload_section(self.section, false, cx);
	}

	fn reload_section(&mut self, section: SettingsSection, include_remote: bool, cx: &mut Context<Self>) {
		match section {
			SettingsSection::General | SettingsSection::Appearance => {}
			SettingsSection::Teacher => self.teacher.update(cx, SettingsTeacherPage::reload),
			SettingsSection::Teaching => self.teaching.update(cx, |t, cx| {
				if include_remote { t.reload(cx) } else { t.reload_local(cx) }
			}),
			SettingsSection::Plugins => self.plugins.update(cx, |p, cx| {
				if include_remote { p.reload(cx) } else { p.reload_installed(cx) }
			}),
		}
	}

	pub(crate) fn reload(&mut self, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		self._read = bridge::read(cx, "read-settings", move || read_settings_snapshot(&app), |page, result, cx| {
			match result.and_then(|r| r) {
				Ok(snap) => page.record = Read::Ready(snap),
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
		self.font_menu_open = false;
		self.error = None;
		let teacher_active = self.active && section == SettingsSection::Teacher;
		self.teacher.update(cx, |t, cx| t.set_active(teacher_active, cx));
		if self.active && self.app.is_some() {
			if matches!(section, SettingsSection::General | SettingsSection::Appearance) {
				self.reload(cx);
			} else if !teacher_active {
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
		let icon_changed = prev.as_ref().is_some_and(|p| p.appearance.app_icon != next.app_icon);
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
		let settings_file = app.paths.settings_file.clone();
		self._save = bridge::read(cx, "put-appearance-settings", move || put_appearance_now(&app, &saved_next), move |page, result, cx| {
			page.saving = false;
			match result.and_then(|r| r) {
				Ok(()) => {
					if icon_changed {
						page.finish_app_icon_save(&settings_file, cx);
					}
					page.reload(cx);
				}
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

	fn finish_app_icon_save(&mut self, settings_file: &std::path::Path, cx: &mut Context<Self>) {
		#[cfg(target_os = "macos")]
		let icon_err = crate::os::mac::app_icon::apply(settings_file).err();
		#[cfg(not(target_os = "macos"))]
		let icon_err: Option<String> = {
			let _ = settings_file;
			None
		};
		if let Some(why) = icon_err {
			eprintln!("[settings] app icon apply failed: {why}");
			self.error = Some(why.into());
		} else {
			let _ = self.frame.update(cx, |frame, cx| {
				frame.notify_notice(NoticeSpec { space_color: None, words: "App icon saved.".into(), error: false, undo: None }, cx);
			});
		}
	}

	pub(crate) fn toggle_custom_hex(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		self.custom_hex_open = !self.custom_hex_open;
		self.custom_hex_error = None;
		if self.custom_hex_open {
			let current = self.record.ready().and_then(|s| s.appearance.background.clone()).unwrap_or_else(|| "#182230".to_owned());
			self.custom_hex_input.update(cx, |input, cx| {
				input.set_value(current, window, cx);
				input.focus(window, cx);
			});
		}
		cx.notify();
	}

	pub(crate) fn apply_custom_hex(&mut self, cx: &mut Context<Self>) {
		let raw = self.custom_hex_input.read(cx).value().trim().to_owned();
		let normalized = if raw.starts_with('#') { raw } else { format!("#{raw}") };
		if !is_hex_color(&normalized) {
			self.custom_hex_error = Some("Enter a hex color like #182230.".into());
			cx.notify();
			return;
		}
		self.custom_hex_error = None;
		self.custom_hex_open = false;
		let mut next = self.record.ready().map(|s| s.appearance.clone()).unwrap_or_default();
		next.background = Some(normalized.to_lowercase());
		self.save_appearance(next, cx);
	}

	pub(crate) fn toggle_font_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		self.font_menu_open = !self.font_menu_open;
		if self.font_menu_open {
			self.font_query.clear();
			self.font_search_input.update(cx, |input, cx| {
				input.set_value(String::new(), window, cx);
				input.focus(window, cx);
			});
		}
		cx.notify();
	}

	pub(crate) fn pick_font(&mut self, family: Option<String>, cx: &mut Context<Self>) {
		self.font_menu_open = false;
		let mut next = self.record.ready().map(|s| s.appearance.clone()).unwrap_or_default();
		next.font_family = family.map(|f| f.trim().to_owned()).filter(|f| !f.is_empty());
		self.save_appearance(next, cx);
	}

	pub(crate) fn set_text_size(&mut self, size: f32, cx: &mut Context<Self>) {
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
		let page = cx.entity().downgrade();
		self._picker = pick_paths(
			PickOptions { files: false, directories: true, multiple: false, prompt: Some("Pick a notes folder".into()) },
			Rc::new(move |paths, cx| {
				if let Some(path) = paths.into_iter().next() {
					let path_str = path.to_string_lossy().into_owned();
					let _ = page.update(cx, |page, cx| page.change_vault_field(vault_path_body(Some(&path_str)), cx));
				}
			}),
			cx,
		);
	}

	pub(crate) fn open_vault_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let initial = self.record.ready().and_then(|s| s.vault.as_ref()?.folder.as_ref()).map(|f| f.path.to_string()).unwrap_or_default();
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

	pub(crate) fn link_vault(&mut self, path: SharedString, cx: &mut Context<Self>) {
		self.change_vault_field(vault_path_body(Some(path.as_ref())), cx);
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
					vault.words = words.to_owned().into();
				}
				if body.get("path").is_some_and(Json::is_null) {
					vault.folder = None;
					vault.state = crate::records::settings_page::VaultState::None;
				}
			}
			self.vault_typing = false;
			cx.notify();
			return;
		};
		self.vault_busy = true;
		self.vault_error = None;
		cx.notify();
		self._vault = bridge::read(cx, "change-vault", move || change_vault_now(&app, &body), |page, result, cx| {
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
		self._vault = bridge::read(cx, "retry-vault", move || retry_vault_now(&app), |page, result, cx| {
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
		if let Err(err) = reveal_or_open_path(path.as_ref(), true) {
			self.error = Some(err.into());
			cx.notify();
		}
	}

	pub(crate) fn open_vault_folder(&mut self, cx: &mut Context<Self>) {
		let Some(vault) = self.record.ready().and_then(|s| s.vault.as_ref()) else { return };
		let Some(folder) = &vault.folder else { return };
		let path = folder.path.as_ref();
		let res = if vault.obsidian { crate::os::open::open_in_obsidian(path) } else { reveal_or_open_path(path, true) };
		if let Err(err) = res {
			self.vault_error = Some(err.into());
			cx.notify();
		}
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

	pub(crate) fn close_popovers(&mut self, cx: &mut Context<Self>) -> bool {
		if self.font_menu_open {
			self.font_menu_open = false;
			cx.notify();
			return true;
		}
		if self.custom_hex_open {
			self.custom_hex_open = false;
			self.custom_hex_error = None;
			cx.notify();
			return true;
		}
		if self.vault_typing {
			self.vault_typing = false;
			self.vault_error = None;
			cx.notify();
			return true;
		}
		false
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
		self.custom_hex_open = false;
		self.custom_hex_error = None;
		self.font_menu_open = false;
		cx.notify();
	}
}
