//! First-run Onboarding, retired old-setup corner notice, and standalone auto-updater wiring
//! (status subscription, the update banner, and restart-while-running confirmation dialog) on `Frame`.

use std::rc::Rc;

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, Div, Entity, KeyDownEvent, SharedString, Subscription, Task, Window};

use super::Frame;
use super::corner_spot::CardModel;
use crate::later::update_later;
use crate::bridge;
use crate::kit::dialog::Open;
use crate::kit::old_setup_notice::OldSetupNoticeModel;
use crate::kit::update_banner::{UpdateBannerModel, restart_confirm_dialog};
use crate::pages::Place;
use crate::pages::onboarding::OnboardingPage;
use crate::pages::settings::SettingsSection;
use crate::records::settings_page::{BootLaunch, remove_old_setup_now};
use crate::sound::Sound;
use crate::updater::{UpdateSnapshot, UpdateStatus, UpdaterHandle};

struct OldSetupState {
	plugin: bool,
	codex: bool,
	removed: Option<(bool, bool)>,
	busy: bool,
	error: Option<SharedString>,
	dismissed: bool,
	_remove: Task<()>,
}

/// Window-scoped state for first-run Onboarding, Old-setup notice, and auto-updater UI.
pub(super) struct FirstRunState {
	/// True only in shown interactive runs (`Mode::Shown`), keeping hidden `--self-test`/`--measure`
	/// and scratch test frames unobstructed.
	pub(super) allow_onboarding: bool,
	pub(super) onboarding: Option<Entity<OnboardingPage>>,
	_onboarding_sub: Option<Subscription>,
	old_setup: Option<OldSetupState>,
	updater: Option<UpdaterHandle>,
	update_snapshot: Option<UpdateSnapshot>,
	update_later: bool,
	pub(super) restart_ask: Option<Open>,
	_updater_watch: Task<()>,
}

impl Default for FirstRunState {
	fn default() -> Self {
		Self {
			allow_onboarding: false,
			onboarding: None,
			_onboarding_sub: None,
			old_setup: None,
			updater: None,
			update_snapshot: None,
			update_later: false,
			restart_ask: None,
			_updater_watch: Task::ready(()),
		}
	}
}

impl Frame {
	/// Subscribes `Frame` to `updater` so Settings -> General and the update banner update live.
	pub(super) fn attach_updater(&mut self, updater: UpdaterHandle, cx: &mut Context<Self>) {
		let initial = updater.snapshot();
		let mut rx = updater.subscribe();
		self.first_run.updater = Some(updater);
		self.first_run.update_snapshot = Some(initial);
		self.first_run._updater_watch = cx.spawn(async move |frame, cx| {
			while rx.changed().await.is_ok() {
				let next = rx.borrow_and_update().clone();
				if frame.update(cx, |frame, cx| frame.apply_update_snapshot(next, cx)).is_err() {
					break;
				}
			}
		});
	}

	fn apply_update_snapshot(&mut self, next: UpdateSnapshot, cx: &mut Context<Self>) {
		let new_ready_version = next.status == UpdateStatus::Downloaded
			&& self.first_run.update_snapshot.as_ref().is_none_or(|prev| prev.status != UpdateStatus::Downloaded || prev.version != next.version);
		if new_ready_version {
			self.first_run.update_later = false;
		}
		self.first_run.update_snapshot = Some(next);
		self.changes.settings += 1;
		cx.notify();
	}

	/// Latest updater snapshot for Settings -> General and the floating update banner.
	pub(crate) fn update_snapshot(&self) -> Option<UpdateSnapshot> {
		self.first_run.update_snapshot.clone()
	}

	/// Triggers a manual update check from Settings -> General or the application menu.
	pub(crate) fn check_for_updates(&mut self, cx: &mut Context<Self>) {
		if let Some(updater) = &self.first_run.updater {
			updater.check_now();
			return;
		}
		let next_rev = self.first_run.update_snapshot.as_ref().map_or(1, |s| s.revision + 1);
		self.apply_update_snapshot(UpdateSnapshot { status: UpdateStatus::UpToDate, version: None, percent: None, revision: next_rev }, cx);
	}

	/// Opens Settings -> General.
	pub(super) fn open_general_settings(&mut self, cx: &mut Context<Self>) {
		self.settings.update(cx, |page, cx| page.select_section(SettingsSection::General, cx));
		self.go(Place::Settings, cx);
	}

	/// Opens Settings -> General and immediately kicks off a manual update check.
	pub(crate) fn open_settings_and_check_updates(&mut self, cx: &mut Context<Self>) {
		self.open_general_settings(cx);
		self.check_for_updates(cx);
	}

	/// Applies boot-time first-run onboarding and retired old-setup detection.
	pub(super) fn apply_boot_first_run(&mut self, boot: &BootLaunch, cx: &mut Context<Self>) {
		if boot.old_setup_plugin || boot.old_setup_codex {
			self.first_run.old_setup = Some(OldSetupState {
				plugin: boot.old_setup_plugin,
				codex: boot.old_setup_codex,
				removed: None,
				busy: false,
				error: None,
				dismissed: false,
				_remove: Task::ready(()),
			});
		}
		if boot.onboarding && self.first_run.allow_onboarding {
			update_later(self.window, cx.entity(), cx, Frame::open_onboarding);
		}
		cx.notify();
	}

	/// Mounts the full-window first-run Onboarding flow and plays the Intro sound cue.
	pub(crate) fn open_onboarding(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.first_run.onboarding.is_some() {
			return;
		}
		let this = cx.weak_entity();
		let app = self.app.clone();
		let page = cx.new(|cx| OnboardingPage::new(this, app, window, cx));
		let sub = cx.observe(&page, |_, _, cx| cx.notify());
		self.first_run.onboarding = Some(page);
		self.first_run._onboarding_sub = Some(sub);
		window.focus(&self.focus, cx);
		self.play_cue(Sound::Intro);
		cx.notify();
	}

	/// Restores keyboard focus to the window root (used when an overlay unmounts a text field).
	pub(crate) fn focus_window(&self, cx: &mut Context<Self>) {
		let (focus, window) = (self.focus.clone(), self.window);
		cx.defer(move |cx| {
			let _ = window.update(cx, |_, window, cx| window.focus(&focus, cx));
		});
	}

	/// Closes first-run Onboarding after `general.onboarded = true` saves, landing on the newly
	/// created space (if any) or the start place.
	pub(crate) fn complete_onboarding(&mut self, space_id: Option<SharedString>, cx: &mut Context<Self>) {
		self.first_run.onboarding = None;
		self.first_run._onboarding_sub = None;
		self.restart_notices(cx);
		if let Some(id) = space_id
			&& self.app.is_some()
		{
			self.open_when_space_ready(id, cx);
		} else {
			self.go_start(cx);
		}
		cx.notify();
	}

	pub(super) fn onboarding_drawn(&self, teacher: &SharedString, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
		let page = self.first_run.onboarding.as_ref()?;
		Some(crate::kit::onboarding::draw(page, teacher, window, cx))
	}

	/// `root` answering first-run setup's keys: the window's own, and Return, which goes on to the
	/// next step while no control, field or dialog has the keys. A held Return goes on only once,
	/// and the press ends here, so the name field it may give the keys to does not hear it too.
	pub(super) fn answering_setup_keys(root: Div, cx: &mut Context<Self>) -> Div {
		Frame::answering_window_keys(root, cx).on_key_down(cx.listener(|frame, event: &KeyDownEvent, window, cx| {
			let key = &event.keystroke;
			if key.key != "enter" || key.modifiers.modified() || event.is_held || !frame.focus.is_focused(window) {
				return;
			}
			if let Some(page) = &frame.first_run.onboarding {
				page.update(cx, |page, cx| page.handle_enter(window, cx));
				cx.stop_propagation();
			}
		}))
	}

	/// Restarts to install the downloaded update, asking first if a teacher turn is currently running.
	pub(crate) fn request_restart_to_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.any_turn_running(cx) {
			if self.first_run.restart_ask.as_ref().is_none_or(Open::closing) {
				let back_to = window.focused(cx).unwrap_or_else(|| self.focus.clone());
				self.first_run.restart_ask = Some(Open::new(back_to, window, cx));
				cx.notify();
			}
			return;
		}
		self.confirm_restart_to_update(window, cx);
	}

	fn confirm_restart_to_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if let Some(open) = &mut self.first_run.restart_ask {
			open.close(window, cx);
		}
		if let Some(updater) = &self.first_run.updater {
			updater.request_restart_install();
			cx.quit();
		} else {
			self.first_run.update_later = true;
			cx.notify();
		}
	}

	fn dismiss_update_banner(&mut self, cx: &mut Context<Self>) {
		self.first_run.update_later = true;
		cx.notify();
	}

	fn remove_old_setup(&mut self, cx: &mut Context<Self>) {
		let Some(state) = &mut self.first_run.old_setup else { return };
		if state.busy {
			return;
		}
		let (plugin, codex) = (state.plugin, state.codex);
		let Some(app) = self.app.clone() else {
			state.removed = Some((plugin, codex));
			state.plugin = false;
			state.codex = false;
			state.error = None;
			cx.notify();
			return;
		};
		state.busy = true;
		state.error = None;
		state._remove = bridge::read(
			cx,
			"remove-old-setup",
			move || remove_old_setup_now(&app),
			move |frame, res, cx| {
				let Some(state) = &mut frame.first_run.old_setup else { return };
				state.busy = false;
				match res.and_then(|inner| inner) {
					Ok(()) => {
						state.removed = Some((plugin, codex));
						state.plugin = false;
						state.codex = false;
						state.error = None;
					}
					Err(why) => {
						eprintln!("[old-setup] couldn't remove old setup: {why}");
						state.error = Some(why.into());
					}
				}
				cx.notify();
			},
		);
		cx.notify();
	}

	fn dismiss_old_setup(&mut self, cx: &mut Context<Self>) {
		if let Some(state) = &mut self.first_run.old_setup {
			state.dismissed = true;
			cx.notify();
		}
	}

	/// The app's own cards that want the corner: the update on its way or ready, and an old setup
	/// found on the computer.
	pub(super) fn app_cards(&self, cx: &Context<Self>) -> Vec<CardModel> {
		let mut cards = Vec::new();
		if let Some(snap) = &self.first_run.update_snapshot
			&& (snap.status == UpdateStatus::Downloading || (snap.status == UpdateStatus::Downloaded && !self.first_run.update_later))
		{
			let (f_later, f_restart) = (cx.entity(), cx.entity());
			cards.push(CardModel::Update(UpdateBannerModel {
				snapshot: snap.clone(),
				on_later: Rc::new(move |_, cx| f_later.update(cx, Frame::dismiss_update_banner)),
				on_restart: Rc::new(move |window, cx| f_restart.update(cx, |frame, cx| frame.request_restart_to_update(window, cx))),
			}));
		}
		if let Some(old) = &self.first_run.old_setup
			&& !old.dismissed
		{
			let (f_remove, f_dismiss) = (cx.entity(), cx.entity());
			cards.push(CardModel::OldSetup(OldSetupNoticeModel {
				plugin: old.plugin,
				codex: old.codex,
				removed: old.removed,
				busy: old.busy,
				error: old.error.clone(),
				on_remove: Rc::new(move |_, cx| f_remove.update(cx, Frame::remove_old_setup)),
				on_dismiss: Rc::new(move |_, cx| f_dismiss.update(cx, Frame::dismiss_old_setup)),
			}));
		}
		cards
	}

	/// Draws the restart-while-running confirmation dialog while open or leaving.
	pub(super) fn restart_confirm_drawn(&mut self, teacher: &SharedString, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
		if self.first_run.restart_ask.as_ref().is_some_and(|open| open.gone(window, cx)) {
			self.first_run.restart_ask = None;
		}
		let open = self.first_run.restart_ask.as_ref()?;
		let f_later = cx.entity();
		let f_now = cx.entity();
		Some(restart_confirm_dialog(
			open,
			teacher.as_ref(),
			Rc::new(move |window, cx| {
				f_later.update(cx, |frame, cx| {
					if let Some(open) = &mut frame.first_run.restart_ask {
						open.close(window, cx);
					}
					cx.notify();
				});
			}),
			Rc::new(move |window, cx| f_now.update(cx, |frame, cx| frame.confirm_restart_to_update(window, cx))),
			window,
			cx,
		))
	}

	/// Seeds first-run onboarding in headless layout checks and returns its page entity.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn open_onboarding_fixture(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<OnboardingPage> {
		self.open_onboarding(window, cx);
		self.first_run.onboarding.clone().expect("onboarding opened")
	}

	/// Seeds an old-setup notice in headless layout checks.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn set_old_setup_fixture(&mut self, plugin: bool, codex: bool, cx: &mut Context<Self>) {
		self.first_run.old_setup = if plugin || codex {
			Some(OldSetupState {
				plugin,
				codex,
				removed: None,
				busy: false,
				error: None,
				dismissed: false,
				_remove: Task::ready(()),
			})
		} else {
			None
		};
		cx.notify();
	}

	/// Seeds an updater snapshot in headless layout checks.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn set_update_snapshot_fixture(&mut self, snapshot: Option<UpdateSnapshot>, cx: &mut Context<Self>) {
		self.first_run.update_later = false;
		self.first_run.update_snapshot = snapshot;
		self.changes.settings += 1;
		cx.notify();
	}
}
