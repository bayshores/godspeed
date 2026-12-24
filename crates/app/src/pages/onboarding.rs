//! First-run Onboarding state (`intro -> 1 Your teacher -> 2 Add your first space -> You're all set`).
//! Shown instead of the app shell only when `boot_info().onboarding == true`; returning learners
//! always open straight on their start page.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{App, AppContext as _, Context, Entity, ScrollHandle, SharedString, Subscription, Task, WeakEntity, Window, px};
use gs_json::{Json, Obj, json};

use crate::bridge;
use crate::derive::settings_agent::agent_ready;
use crate::frame::kept_files::say_refused;
use crate::frame::{Frame, fill_space, say_if_refused};
use crate::kit::agent_card::AgentSetupState;
use crate::kit::files_in::{OnPaths, PickOptions, pick_paths};
use crate::motion::scroll;
use crate::records::files_ops::drop_into_space;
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

/// Optional notes chosen in Step 2: a folder to link, files to copy into the new space, or a drop
/// of a folder among other things, `folder` being the one of `paths` to link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum OnboardingPicked {
	Folder(PathBuf),
	Files(Vec<PathBuf>),
	Mixed { folder: PathBuf, paths: Vec<PathBuf> },
}

impl OnboardingPicked {
	fn into_paths(self) -> Vec<PathBuf> {
		match self {
			OnboardingPicked::Folder(folder) => vec![folder],
			OnboardingPicked::Files(paths) | OnboardingPicked::Mixed { paths, .. } => paths,
		}
	}
}

/// Summary line for the Step 2 notes well.
pub(crate) fn picked_summary(picked: Option<&OnboardingPicked>) -> Option<String> {
	Some(match picked? {
		OnboardingPicked::Folder(path) => format!("Folder: {}", path.display()),
		OnboardingPicked::Files(paths) => {
			let noun = if paths.len() == 1 { "file" } else { "files" };
			format!("{} {noun}: {}", paths.len(), first_names(paths.iter()))
		}
		OnboardingPicked::Mixed { folder, paths } => {
			let others = || paths.iter().filter(|path| *path != folder);
			format!("Folder: {}, and {} more: {}", folder.display(), others().count(), first_names(others()))
		}
	})
}

/// The names of the first three of `paths`, and a sign that there are more.
fn first_names<'a>(paths: impl Iterator<Item = &'a PathBuf>) -> String {
	let names: Vec<&str> = paths.map(|path| path.file_name().and_then(|name| name.to_str()).unwrap_or("file")).collect();
	let more = if names.len() > 3 { ", …" } else { "" };
	format!("{}{more}", names[..names.len().min(3)].join(", "))
}

/// The space made on the space step, with the name it was last saved under.
#[derive(Clone)]
pub(crate) struct MadeSpace {
	id: SharedString,
	name: String,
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
	pub(crate) made_space: Option<MadeSpace>,
	pub(crate) busy: bool,
	pub(crate) error: Option<SharedString>,
	pub(crate) save_failed: bool,
	/// Setup has ended, though a picker opened in it may still answer.
	over: bool,
	was_agent_ready: bool,
	pub(crate) scroll: ScrollHandle,
	_action: Option<Task<()>>,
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
			made_space: None,
			busy: false,
			error: None,
			save_failed: false,
			over: false,
			was_agent_ready: false,
			scroll: ScrollHandle::new(),
			_action: None,
			_subs: vec![sub_agent, sub_space],
		}
	}

	pub(crate) fn is_agent_ready(&self, cx: &App) -> bool {
		agent_ready(self.agent_setup.read(cx).health.as_ref())
	}

	pub(crate) fn can_submit_space(&self, cx: &App) -> bool {
		!self.busy && (!self.space_name_input.read(cx).value().trim().is_empty() || self.made_space.is_some())
	}

	/// Shows `step` from its top, wherever the last one was scrolled to.
	fn show_step(&mut self, step: OnboardingStep) {
		self.step = step;
		scroll::place(&self.scroll, px(0.));
	}

	pub(crate) fn start_teacher(&mut self, cx: &mut Context<Self>) {
		self.show_step(OnboardingStep::Teacher);
		self.was_agent_ready = self.is_agent_ready(cx);
		self.error = None;
		cx.notify();
	}

	pub(crate) fn next_to_space(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		self.show_step(OnboardingStep::Space);
		self.error = None;
		self.space_name_input.update(cx, |input, cx| input.focus(window, cx));
		cx.notify();
	}

	pub(crate) fn skip_space(&mut self, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		self.made_space = None;
		self.error = None;
		self.enter_done(cx);
	}

	pub(crate) fn pick_folder(&mut self, cx: &mut Context<Self>) {
		let options = PickOptions { files: false, directories: true, multiple: false, prompt: Some("Link notes folder".into()) };
		self.open_picker(options, |paths| paths.into_iter().next().map(OnboardingPicked::Folder), cx);
	}

	pub(crate) fn pick_files(&mut self, cx: &mut Context<Self>) {
		let options = PickOptions { files: true, directories: false, multiple: true, prompt: Some("Add notes and slides".into()) };
		self.open_picker(options, |paths| Some(OnboardingPicked::Files(paths)), cx);
	}

	/// The keys behind an open picker still work, so its answer holds the page: it lands whatever
	/// step setup is on by then, and after setup has ended.
	fn open_picker(&self, options: PickOptions, read: fn(Vec<PathBuf>) -> Option<OnboardingPicked>, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		let page = cx.entity();
		let land: OnPaths = Rc::new(move |paths, cx| {
			if let Some(picked) = read(paths) {
				page.update(cx, |page, cx| page.land_pick(picked, cx));
			}
		});
		pick_paths(options, land, Self::show_failed_pick(cx), cx).detach();
	}

	/// Puts a picker's answer where the learner is by now: on the space step, else into the space it
	/// made. With no space made, the step comes back for it until setup ends.
	fn land_pick(&mut self, picked: OnboardingPicked, cx: &mut Context<Self>) {
		if self.step != OnboardingStep::Done {
			self.show_picked(picked, cx);
			return;
		}
		if let Some(made) = &self.made_space {
			let Some(app) = &self.app else { return };
			let paths = picked.into_paths();
			fill_space(app, "onboarding-late-pick", made.id.clone(), move |app, space| drop_into_space(app, space, &paths), say_if_refused, cx);
		} else if self.over || self.busy {
			say_refused("Your notes weren't added, because setup ended without a space. Add them under Files in a space's sidebar.".into(), cx);
		} else {
			self.show_step(OnboardingStep::Space);
			self.show_picked(picked, cx);
		}
	}

	fn show_picked(&mut self, picked: OnboardingPicked, cx: &mut Context<Self>) {
		self.picked = Some(picked);
		self.error = None;
		cx.notify();
	}

	/// Says on the page why no picker opened.
	fn show_failed_pick(cx: &Context<Self>) -> impl FnOnce(SharedString, &mut App) + 'static + use<> {
		let page = cx.weak_entity();
		move |why, cx| {
			let _ = page.update(cx, |this, cx| {
				this.error = Some(why);
				cx.notify();
			});
		}
	}

	/// Things dropped on Notes and slides, taken as a space's Files take a drop: the first folder
	/// among them is linked, and the files are added.
	pub(crate) fn drop_notes(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		let picked = match paths.iter().find(|path| path.is_dir()) {
			Some(folder) if paths.len() == 1 => OnboardingPicked::Folder(folder.clone()),
			Some(folder) => OnboardingPicked::Mixed { folder: folder.clone(), paths },
			None => OnboardingPicked::Files(paths),
		};
		self.show_picked(picked, cx);
	}

	pub(crate) fn clear_picked(&mut self, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		self.picked = None;
		self.error = None;
		cx.notify();
	}

	/// Creates the first space, or saves a new name on the one already made, and adds the picked
	/// folder or files, then moves to `Done`. With nothing new to save it goes straight there.
	pub(crate) fn submit_space(&mut self, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		let made = self.made_space.clone();
		let typed = self.space_name_input.read(cx).value().trim().to_owned();
		let name = match &made {
			// An emptied field keeps the name the space has.
			Some(made) if typed.is_empty() => made.name.clone(),
			_ => typed,
		};
		if name.is_empty() {
			return;
		}
		self.error = None;
		let Some(app) = self.app.clone() else {
			self.made_space = Some(MadeSpace { id: "spc_onboard".into(), name });
			self.enter_done(cx);
			return;
		};
		let picked = self.picked.clone();
		let sent = picked.clone();
		if picked.is_none() && made.as_ref().is_some_and(|made| made.name == name) {
			self.enter_done(cx);
			return;
		}
		self.busy = true;
		cx.notify();
		self._action = Some(bridge::read(
			cx,
			"onboarding-save-space",
			move || {
				let id = match made {
					Some(made) => {
						if made.name != name {
							gs_services::spaces::update_space(&app, &made.id, &json!({ "name": name.as_str() })).map_err(|failure| failure.error)?;
						}
						made.id
					}
					None => create_first_space(&app, &name)?,
				};
				let failed = picked.and_then(|picked| drop_into_space(&app, &id, &picked.into_paths()).err());
				Ok((MadeSpace { id, name }, failed))
			},
			move |this, res, cx| this.finish_space_save(sent.as_ref(), res, cx),
		));
	}

	/// An `Err` leaves `made_space` as it was, so Continue tries the same step again. `sent` is what
	/// was added: something picked meanwhile goes in next.
	fn finish_space_save(&mut self, sent: Option<&OnboardingPicked>, res: Result<Result<(MadeSpace, Option<String>), String>, String>, cx: &mut Context<Self>) {
		self.busy = false;
		match res.and_then(|inner| inner) {
			Ok((made, failed)) => {
				self.made_space = Some(made);
				if self.picked.as_ref() == sent {
					self.picked = None;
				}
				match failed {
					None if self.picked.is_some() => self.submit_space(cx),
					None => self.enter_done(cx),
					Some(failed) => {
						self.error = Some(format!("The space was made, but not everything went in:\n{failed}\nYou can add files or a folder later, under Files in its sidebar.").into());
						cx.notify();
					}
				}
			}
			Err(why) => {
				self.error = Some(why.into());
				cx.notify();
			}
		}
	}

	fn enter_done(&mut self, cx: &mut Context<Self>) {
		self.show_step(OnboardingStep::Done);
		self.save_failed = false;
		let _ = self.frame.update(cx, |frame, cx| {
			frame.play_cue(Sound::AllSet);
			frame.focus_window(cx);
		});
		cx.notify();
	}

	/// Saves that first-run setup is over and enters the main workspace.
	pub(crate) fn finish(&mut self, cx: &mut Context<Self>) {
		if self.busy {
			return;
		}
		let space_id = self.made_space.as_ref().map(|made| made.id.clone());
		let Some(app) = self.app.clone() else {
			self.over = true;
			if let Some(frame) = self.frame.upgrade() {
				cx.defer(move |cx| frame.update(cx, |frame, cx| frame.complete_onboarding(space_id, cx)));
			}
			return;
		};
		self.save_failed = false;
		self.busy = true;
		cx.notify();
		let active = space_id.clone();
		self._action = Some(bridge::read(
			cx,
			"onboarding-finish",
			move || save_onboarded(&app, active.as_deref()),
			move |this, res, cx| {
				this.busy = false;
				match res.and_then(|inner| inner) {
					Ok(()) => {
						this.over = true;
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

	/// Return pressed while no control has the keys goes on as the step's main button does.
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

/// Saves `general.onboarded = true`, and `space_id` as the space the next launch opens.
fn save_onboarded(app: &Arc<gs_services::App>, space_id: Option<&str>) -> Result<(), String> {
	let mut patch = Obj::new();
	patch.insert("onboarded", true);
	if let Some(id) = space_id {
		patch.insert("activeSpace", id);
	}
	patch_general_now(app, &Json::Obj(patch))
}

/// Makes the first space and gives its id. Setup counts as over from here, so a learner who quits
/// before the last step comes back to this space and is not asked to make another.
fn create_first_space(app: &Arc<gs_services::App>, name: &str) -> Result<SharedString, String> {
	let space = app.stores.spaces.create_space(&json!({ "name": name }))?;
	let id = space["id"].str_or_empty();
	if id.is_empty() {
		return Err("Couldn't create the space. Try again.".to_owned());
	}
	// The space is made all the same, and Start learning saves this again.
	if let Err(why) = save_onboarded(app, Some(id)) {
		eprintln!("[onboarding] couldn't save onboarded state with the new space: {why}");
	}
	Ok(id.to_owned().into())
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
		let course = PathBuf::from("/tmp/course");
		let paths = vec![PathBuf::from("/tmp/syllabus.pdf"), course.clone()];
		assert_eq!(
			picked_summary(Some(&OnboardingPicked::Mixed { folder: course, paths })).as_deref(),
			Some("Folder: /tmp/course, and 1 more: syllabus.pdf")
		);
	}
}
