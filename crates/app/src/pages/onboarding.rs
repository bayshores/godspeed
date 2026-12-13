//! First-run Onboarding state (`intro -> 1 Your teacher -> 2 Add your first space -> You're all set`).
//! Shown instead of the app shell only when `boot_info().onboarding == true`; returning learners
//! always open straight on their start page.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{App, AppContext as _, Context, Entity, ScrollHandle, SharedString, Subscription, Task, WeakEntity, Window};
use gs_json::{Json, Obj};

use crate::bridge;
use crate::derive::settings_agent::agent_ready;
use crate::frame::Frame;
use crate::kit::agent_card::AgentSetupState;
use crate::kit::files_in::{PickOptions, pick_paths};
use crate::records::files_ops::{copy_paths_into_space, link_folder_now};
use crate::records::settings_page::patch_general_now;
use crate::sound::Sound;

/// The four sequential first-run Onboarding steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OnboardingStep {
	Intro,
	Teacher,
	Space,
	Done,
}

/// Optional notes chosen in Step 2: a linked folder or files to copy into the new space.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum OnboardingPicked {
	Folder(PathBuf),
	Files(Vec<PathBuf>),
}

/// Summary line for the Step 2 notes well.
pub(crate) fn picked_summary(picked: Option<&OnboardingPicked>) -> Option<String> {
	let picked = picked?;
	match picked {
		OnboardingPicked::Folder(path) => Some(format!("Folder: {}", path.display())),
		OnboardingPicked::Files(paths) => {
			let names: Vec<String> = paths
				.iter()
				.map(|p| p.file_name().and_then(|n| n.to_str()).unwrap_or("file").to_owned())
				.collect();
			let count = names.len();
			let preview: Vec<&str> = names.iter().take(3).map(String::as_str).collect();
			let suffix = if count > 3 { ", …" } else { "" };
			let noun = if count == 1 { "file" } else { "files" };
			Some(format!("{count} {noun}: {}{suffix}", preview.join(", ")))
		}
	}
}

/// Live state for the full-window first-run Onboarding flow.
pub(crate) struct OnboardingPage {
	app: Option<Arc<gs_services::App>>,
	frame: WeakEntity<Frame>,
	pub(crate) step: OnboardingStep,
	pub(crate) agent_setup: Entity<AgentSetupState>,
	pub(crate) space_name_input: Entity<InputState>,
	pub(crate) picked: Option<OnboardingPicked>,
	/// Set when the space was created (for `activeSpace` on finish, and to let Continue proceed if
	/// some optional files failed to link/copy).
	pub(crate) made_space_id: Option<SharedString>,
	pub(crate) busy: bool,
	pub(crate) error: Option<SharedString>,
	pub(crate) save_failed: bool,
	was_agent_ready: bool,
	pub(crate) scroll: ScrollHandle,
	_action: Option<Task<()>>,
	_picker: Option<Task<()>>,
	_subs: Vec<Subscription>,
}

impl OnboardingPage {
	pub(crate) fn new(frame: WeakEntity<Frame>, app: Option<Arc<gs_services::App>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
		let agent_setup = cx.new(|cx| AgentSetupState::new(app.clone(), window, cx));
		let space_name_input = cx.new(|cx| InputState::new(window, cx).placeholder("For example, Python, System Design, or Organic Chemistry"));
		let sub_agent = cx.observe(&agent_setup, |this, _, cx| {
			let ready = this.is_agent_ready(cx);
			if ready
				&& !this.was_agent_ready
				&& this.step == OnboardingStep::Teacher
				&& let Some(frame) = this.frame.upgrade()
			{
				cx.defer(move |cx| frame.update(cx, |frame, _| frame.play_cue(Sound::Connected)));
			}
			this.was_agent_ready = ready;
			cx.notify();
		});
		let sub_space = cx.subscribe_in(&space_name_input, window, |this, _, event: &InputEvent, _, cx| match event {
			InputEvent::Change => {
				this.error = None;
				cx.notify();
			}
			InputEvent::PressEnter { .. } if this.step == OnboardingStep::Space => this.submit_space(cx),
			_ => {}
		});
		Self {
			app,
			frame,
			step: OnboardingStep::Intro,
			agent_setup,
			space_name_input,
			picked: None,
			made_space_id: None,
			busy: false,
			error: None,
			save_failed: false,
			was_agent_ready: false,
			scroll: ScrollHandle::new(),
			_action: None,
			_picker: None,
			_subs: vec![sub_agent, sub_space],
		}
	}

	pub(crate) fn is_agent_ready(&self, cx: &App) -> bool {
		agent_ready(self.agent_setup.read(cx).health.as_ref())
	}

	pub(crate) fn can_submit_space(&self, cx: &App) -> bool {
		!self.busy && (!self.space_name_input.read(cx).value().trim().is_empty() || self.made_space_id.is_some())
	}

	pub(crate) fn start_teacher(&mut self, cx: &mut Context<Self>) {
		self.step = OnboardingStep::Teacher;
		self.was_agent_ready = self.is_agent_ready(cx);
		self.error = None;
		cx.notify();
	}

	pub(crate) fn next_to_space(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		self.step = OnboardingStep::Space;
		self.error = None;
		self.space_name_input.update(cx, |input, cx| input.focus(window, cx));
		cx.notify();
	}

	pub(crate) fn skip_space(&mut self, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		self.made_space_id = None;
		self.error = None;
		self.enter_done(cx);
	}

	pub(crate) fn pick_folder(&mut self, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		let entity = cx.entity().downgrade();
		self._picker = Some(pick_paths(
			PickOptions { files: false, directories: true, multiple: false, prompt: Some("Link notes folder".into()) },
			Rc::new(move |paths, cx| {
				if let Some(first) = paths.into_iter().next() {
					let _ = entity.update(cx, |this, cx| {
						this.picked = Some(OnboardingPicked::Folder(first));
						this.error = None;
						cx.notify();
					});
				}
			}),
			cx,
		));
	}

	pub(crate) fn pick_files(&mut self, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		let entity = cx.entity().downgrade();
		self._picker = Some(pick_paths(
			PickOptions { files: true, directories: false, multiple: true, prompt: Some("Add notes and slides".into()) },
			Rc::new(move |paths, cx| {
				if !paths.is_empty() {
					let _ = entity.update(cx, |this, cx| {
						this.picked = Some(OnboardingPicked::Files(paths));
						this.error = None;
						cx.notify();
					});
				}
			}),
			cx,
		));
	}

	/// Files dropped on Notes and slides, as the Tauri app takes them: a folder among them is
	/// linked, else the files are added.
	pub(crate) fn drop_notes(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		self.picked = Some(match paths.iter().find(|path| path.is_dir()) {
			Some(folder) => OnboardingPicked::Folder(folder.clone()),
			None => OnboardingPicked::Files(paths),
		});
		self.error = None;
		cx.notify();
	}

	pub(crate) fn clear_picked(&mut self, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		self.picked = None;
		self.error = None;
		cx.notify();
	}

	/// Creates the first space and optionally links its folder or copies picked files, then moves to
	/// `Done`. If the space was made earlier and new folder/files were picked, retries attaching them
	/// before advancing; otherwise advances directly to `Done`.
	pub(crate) fn submit_space(&mut self, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		if let Some(space_id) = self.made_space_id.clone() {
			let Some(picked) = self.picked.clone() else {
				self.error = None;
				self.enter_done(cx);
				return;
			};
			let Some(app) = self.app.clone() else {
				self.picked = None;
				self.error = None;
				self.enter_done(cx);
				return;
			};
			self.busy = true;
			self.error = None;
			cx.notify();
			let id = space_id.to_string();
			self._action = Some(bridge::read(
				cx,
				"onboarding-attach-space",
				move || Ok::<_, String>((id.clone(), attach_picked(&app, &id, picked))),
				Self::finish_space_attach,
			));
			return;
		}
		let name = self.space_name_input.read(cx).value().trim().to_owned();
		if name.is_empty() {
			return;
		}
		let Some(app) = self.app.clone() else {
			self.made_space_id = Some("spc_onboard".into());
			self.enter_done(cx);
			return;
		};
		let picked = self.picked.clone();
		self.busy = true;
		self.error = None;
		cx.notify();
		self._action = Some(bridge::read(
			cx,
			"onboarding-create-space",
			move || {
				let mut init = Obj::new();
				init.insert("name", name.as_str());
				let space = app.stores.spaces.create_space(&Json::Obj(init))?;
				let id = space["id"].str_or_empty().to_owned();
				if id.is_empty() {
					return Err("Couldn't create the space. Try again.".to_owned());
				}
				let attach_err = picked.and_then(|p| attach_picked(&app, &id, p));
				Ok((id, attach_err))
			},
			Self::finish_space_attach,
		));
	}

	fn finish_space_attach(&mut self, res: Result<Result<(String, Option<String>), String>, String>, cx: &mut Context<Self>) {
		self.busy = false;
		match res.and_then(|inner| inner) {
			Ok((id, None)) => {
				self.made_space_id = Some(id.into());
				self.picked = None;
				self.enter_done(cx);
			}
			Ok((id, Some(failed))) => {
				self.made_space_id = Some(id.into());
				self.picked = None;
				self.error = Some(format!("The space was made, but some files didn't go in:\n{failed}\nYou can add them later on its Files page.").into());
				cx.notify();
			}
			Err(why) => {
				self.error = Some(why.into());
				cx.notify();
			}
		}
	}

	fn enter_done(&mut self, cx: &mut Context<Self>) {
		self.step = OnboardingStep::Done;
		self.save_failed = false;
		let _ = self.frame.update(cx, |frame, cx| {
			frame.play_cue(Sound::AllSet);
			frame.focus_window(cx);
		});
		cx.notify();
	}

	/// Saves `general.onboarded = true` (and `activeSpace` when a space was created) and enters the
	/// main workspace.
	pub(crate) fn finish(&mut self, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		let space_id = self.made_space_id.clone();
		let Some(app) = self.app.clone() else {
			if let Some(frame) = self.frame.upgrade() {
				cx.defer(move |cx| frame.update(cx, |frame, cx| frame.complete_onboarding(space_id, cx)));
			}
			return;
		};
		self.save_failed = false;
		self.busy = true;
		cx.notify();
		let mut patch = Obj::new();
		patch.insert("onboarded", true);
		if let Some(id) = &space_id {
			patch.insert("activeSpace", id.as_ref());
		}
		let body = Json::Obj(patch);
		self._action = Some(bridge::read(
			cx,
			"onboarding-finish",
			move || patch_general_now(&app, &body),
			move |this, res, cx| {
				this.busy = false;
				match res.and_then(|inner| inner) {
					Ok(()) => {
						if let Some(frame) = this.frame.upgrade() {
							cx.defer(move |cx| frame.update(cx, |frame, cx| frame.complete_onboarding(space_id, cx)));
						}
					}
					Err(why) => {
						eprintln!("[onboarding] couldn't save onboarded state: {why}");
						this.save_failed = true;
						cx.notify();
					}
				}
			},
		));
	}

	/// Handles Return key outside text inputs so keyboard learners can advance cleanly.
	pub(crate) fn handle_enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		match self.step {
			OnboardingStep::Intro => self.start_teacher(cx),
			OnboardingStep::Teacher if self.is_agent_ready(cx) => self.next_to_space(window, cx),
			OnboardingStep::Done if self.is_agent_ready(cx) && !self.busy => self.finish(cx),
			_ => {}
		}
	}

	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn set_picked_fixture(&mut self, picked: Option<OnboardingPicked>, cx: &mut Context<Self>) {
		self.picked = picked;
		cx.notify();
	}
}

fn attach_picked(app: &Arc<gs_services::App>, space_id: &str, picked: OnboardingPicked) -> Option<String> {
	match picked {
		OnboardingPicked::Folder(path) => link_folder_now(app, space_id, &path.to_string_lossy()).err(),
		OnboardingPicked::Files(paths) => copy_paths_into_space(app, space_id, &paths).err(),
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn picked_summary_formats_folder_and_file_counts() {
		assert_eq!(picked_summary(None), None);
		assert_eq!(
			picked_summary(Some(&OnboardingPicked::Folder(PathBuf::from("/Users/learner/Notes")))).as_deref(),
			Some("Folder: /Users/learner/Notes")
		);
		assert_eq!(
			picked_summary(Some(&OnboardingPicked::Files(vec![PathBuf::from("/tmp/syllabus.pdf")]))).as_deref(),
			Some("1 file: syllabus.pdf")
		);
		assert_eq!(
			picked_summary(Some(&OnboardingPicked::Files(vec![
				PathBuf::from("/tmp/a.pdf"),
				PathBuf::from("/tmp/b.pdf"),
				PathBuf::from("/tmp/c.pdf"),
				PathBuf::from("/tmp/d.pdf"),
			])))
			.as_deref(),
			Some("4 files: a.pdf, b.pdf, c.pdf, …")
		);
	}
}
