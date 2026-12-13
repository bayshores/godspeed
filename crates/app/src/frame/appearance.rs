//! Boot appearance sync, the window's background, live text-size scaling, the "What's new"
//! release notes dialog, and page-owned modal collection for `Frame`.

use std::sync::Arc;

use gpui_kit::{AnyElement, Context, Entity, RenderImage, SharedString, Task, Window, WindowBackgroundAppearance};

use super::Frame;
use crate::later::update_later;
use crate::kit::deadlines::dialog::deadline_dialog_overlay;
use crate::kit::dialog::Open;
use crate::kit::files_tab::drawer::drawer_confirm_dialog;
use crate::kit::graph::all_facts::all_facts_sheet;
use crate::kit::lesson::more::lesson_dialog;
use crate::kit::mock::end_dialog as mock_end_dialog;
use crate::kit::whats_new::{ChangelogEntryRecord, WhatsNewModal, entries_since, release_notes_for, whats_new_overlay};
use crate::pages::{Place, SpacePage};
use crate::look::ActiveLook as _;
use crate::look::ground::{Backdrop, plain};
use crate::records::settings_page::{AppearanceSettingsRecord, Background, BootLaunch, background_picture};
use crate::records::spaces::Space;

impl Frame {
	pub(super) fn finish_boot(&mut self, result: Result<BootLaunch, String>, cx: &mut Context<Self>) {
		self.booted = true;
		let boot = match result {
			Ok(data) => data,
			Err(why) => {
				eprintln!("[frame] boot launch read failed: {why}");
				self.land(cx);
				return;
			}
		};
		self.apply_appearance(boot.appearance.clone(), cx);
		self.apply_boot_first_run(&boot, cx);
		// The space the last launch ended in, unless the learner has gone to one already.
		if self.last_space.is_none() {
			self.last_space = boot.active_space.clone();
		}
		self.land(cx);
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
		let (background, darkness) = (appearance.background(), appearance.darkness);
		if self.appearance.picture != appearance.picture {
			// Another picture, or none: what the read of the old one found says nothing about it.
			self.background.failed = None;
			self.background.problem = None;
			if appearance.picture.is_none() {
				self.background.reading = None;
				self.background._read = Task::ready(());
				self.background.retired.extend(self.background.picture.take().map(|(_, old)| old));
			}
		}
		self.appearance = appearance;
		let spec = self.appearance.to_spec(self.view_state.state().text_size);
		crate::look::apply_appearance(&spec, cx);
		self.show_background(&background, darkness, cx);
		cx.notify();
	}

	/// Draws `background` under the darkness `darkness`: what Appearance saved, or a value the
	/// learner is still dragging. A picture is read and decoded off the window's thread first, and
	/// the window keeps the background it has until then, so it never shows an empty frame. A change
	/// to another kind of background fades; the background of the window's first frame is simply there.
	pub(crate) fn show_background(&mut self, background: &Background, darkness: f32, cx: &mut Context<Self>) {
		let fog = Backdrop::fog(self.appearance.fog);
		let shown = match background {
			Background::Fog(color) => Backdrop::fog(*color),
			Background::SeeThrough if cfg!(target_os = "macos") => Backdrop::SeeThrough,
			// Only the Mac blurs the desktop; elsewhere a saved see-through draws the fog.
			Background::SeeThrough => fog,
			Background::Color(rgb) => Backdrop::Color(plain(*rgb)),
			Background::Picture(name) => match self.want_picture(name, cx) {
				Some(picture) => Backdrop::Picture(picture),
				None if self.background.failed.as_deref() == Some(name.as_str()) => fog,
				None => cx.look().backdrop.clone(),
			},
		};
		crate::look::show_backdrop(shown, darkness, self.background.shown, cx);
	}

	/// The learner's picture `name`, decoded, or None while it is read (a read starts if none has)
	/// and when its read failed.
	fn want_picture(&mut self, name: &str, cx: &mut Context<Self>) -> Option<Arc<RenderImage>> {
		if let Some((read, picture)) = &self.background.picture
			&& read == name
		{
			return Some(picture.clone());
		}
		if self.background.reading.as_deref() != Some(name) && self.background.failed.as_deref() != Some(name) {
			self.read_picture(name.to_owned(), cx);
		}
		None
	}

	/// Reads the picture the learner keeps, so Appearance can show it on its tile while another
	/// background is picked.
	pub(crate) fn read_kept_picture(&mut self, cx: &mut Context<Self>) {
		if let Some(name) = self.appearance.picture.clone() {
			self.want_picture(&name, cx);
		}
	}

	/// The picture the learner keeps, once it is read.
	pub(crate) fn kept_picture(&self) -> Option<Arc<RenderImage>> {
		self.background.picture.as_ref().filter(|(read, _)| self.appearance.picture.as_ref() == Some(read)).map(|(_, picture)| picture.clone())
	}

	fn read_picture(&mut self, name: String, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		self.background.reading = Some(name.clone());
		let wanted = name.clone();
		let read = move || background_picture(&app, &wanted).and_then(|path| crate::kit::backdrop::load_picture(&path).map_err(|err| (None, err)));
		self.background._read = crate::bridge::read(cx, "background-picture", read, move |frame, result, cx| {
			frame.background.reading = None;
			// The learner chose another picture or removed this one while it was read.
			if frame.appearance.picture.as_ref() != Some(&name) {
				return;
			}
			let picture = match result {
				Ok(Ok(picture)) => {
					frame.background.problem = None;
					Some(picture)
				}
				Ok(Err((sentence, why))) => {
					eprintln!("[frame] the background picture {name} is not drawn, so the window shows the fog: {why}");
					frame.background.problem = sentence.map(SharedString::from);
					None
				}
				Err(why) => {
					eprintln!("[frame] reading the background picture {name} failed, so the window shows the fog: {why}");
					None
				}
			};
			if let Some((_, old)) = frame.background.picture.take() {
				frame.background.retired.push(old);
			}
			frame.background.failed = picture.is_none().then(|| name.clone());
			frame.background.picture = picture.map(|picture| (name.clone(), picture));
			let (background, darkness) = (frame.appearance.background(), frame.appearance.darkness);
			frame.show_background(&background, darkness, cx);
			// Appearance's tile shows the picture whichever background is picked.
			cx.refresh_windows();
		});
	}

	/// Tells the window whether it is see-through, and lets go of pictures no longer drawn. Runs
	/// each frame, before the page is drawn. While one background fades into another the window is
	/// see-through if either is, and the one that leaves is still drawn.
	pub(super) fn follow_background(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		self.background.shown = true;
		let fading = crate::look::follow_leaving(window, cx);
		let see_through = matches!(cx.look().backdrop, Backdrop::SeeThrough) || cx.look().leaving.as_ref().is_some_and(|leaving| matches!(leaving.backdrop, Backdrop::SeeThrough));
		if see_through != self.background.see_through {
			self.background.see_through = see_through;
			window.set_background_appearance(if see_through { WindowBackgroundAppearance::Blurred } else { WindowBackgroundAppearance::Opaque });
		}
		if fading {
			return;
		}
		for picture in self.background.retired.drain(..) {
			if let Err(err) = window.drop_image(picture) {
				eprintln!("[frame] an old background picture stayed in the window's atlas: {err}");
			}
		}
	}

	/// Shows the learner's picture `name` as if the services had read it: `picture` when it was
	/// decoded, or the fog with `problem` when it was not.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn show_read_picture(&mut self, name: &str, picture: Option<Arc<RenderImage>>, problem: Option<&'static str>, cx: &mut Context<Self>) {
		let failed = picture.is_none().then(|| name.to_owned());
		self.background.picture = picture.map(|picture| (name.to_owned(), picture));
		self.apply_appearance(self.appearance.clone().showing(Background::Picture(name.to_owned())), cx);
		(self.background.failed, self.background.problem) = (failed, problem.map(SharedString::from));
		let darkness = self.appearance.darkness;
		self.show_background(&Background::Picture(name.to_owned()), darkness, cx);
	}

	/// Reads the learner's picture again at the next look change, after the learner chose one.
	pub(crate) fn read_picture_again(&mut self) {
		self.background.failed = None;
	}

	/// Whether a read of the learner's picture is under way.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn reading_picture(&self) -> bool {
		self.background.reading.is_some()
	}

	/// Whether the picture the learner keeps could not be read.
	pub(crate) fn picture_failed(&self) -> bool {
		self.background.failed.is_some() && self.background.failed == self.appearance.picture
	}

	/// Why the learner's picture shows as the fog, the services' sentence, while it does.
	pub(crate) fn picture_problem(&self) -> Option<SharedString> {
		self.background.problem.clone()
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
		let add_deadline_modal = deadline_dialog_overlay(&mut self.deadline_dialog, window, cx);
		if self.deadline_dialog.is_none() {
			self._deadline_dialog_sub = None;
		}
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
			matches!(shown, Place::SavedLesson(_)).then(|| lesson_dialog(&self.lesson, all_spaces, teacher, window, cx)).flatten(),
			matches!(shown, Place::SavedLesson(_)).then(|| {
				let color = self.lesson.read(cx).space.as_deref().and_then(|id| all_spaces.iter().find(|s| s.id.as_ref() == id)).map(|s| s.color_index);
				self.lesson.update(cx, |page, cx| page.enlarged_view(color, window, cx))
			}).flatten(),
			drawer_confirm_dialog(&self.file_tree, window, cx),
			matches!(shown, Place::Mock { .. }).then(|| mock_end_dialog(&self.mock, teacher, window, cx)).flatten(),
			add_deadline_modal,
			deadline_detail_modal,
			matches!(shown, Place::Space { page: SpacePage::Graph, .. } | Place::Graph).then(|| all_facts_sheet(&self.graph, window, cx)).flatten(),
			whats_new_modal,
			self.space_color_part(frame, window, cx),
			self.restart_confirm_drawn(teacher, window, cx),
		]
		.into_iter()
		.flatten()
		.collect()
	}
}

/// The learner's picture as read for the window, and whether the window is see-through.
pub(super) struct BackgroundState {
	/// The picture decoded last, by its file name, so a change of darkness, text size or
	/// background does not read it again.
	picture: Option<(String, Arc<RenderImage>)>,
	/// The picture being read now.
	reading: Option<String>,
	/// The picture whose read failed, not read again until the learner chooses a picture again.
	failed: Option<String>,
	/// The services' sentence for a missing or damaged picture, which Appearance shows.
	problem: Option<SharedString>,
	/// Pictures replaced since the last frame, which the window lets go of.
	retired: Vec<Arc<RenderImage>>,
	see_through: bool,
	/// The window has drawn a frame, so the next change to another kind of background fades.
	shown: bool,
	_read: Task<()>,
}

impl Default for BackgroundState {
	fn default() -> Self {
		Self { picture: None, reading: None, failed: None, problem: None, retired: Vec::new(), see_through: false, shown: false, _read: Task::ready(()) }
	}
}
