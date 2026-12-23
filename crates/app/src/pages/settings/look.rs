//! Settings, Appearance: the window's background and its darkness. A tap saves one field of
//! `look`; while the darkness slider or a color strip is dragged the window follows and
//! nothing is saved until it is let go. Leaving Settings before that drops the drag.

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{Context, SharedString, Task, Window};
use gs_core::contracts::oklch::{Oklch, oklch_of, rgb_of};
use gs_core::contracts::space::SPACE_VIVID;
use gs_core::records::settings_look::BACKGROUND_MAX_LIGHTNESS;
use gs_json::{Json, json};
use gs_services::app::merge_changes;

use super::SettingsPage;
use crate::bridge::{self, SaveLine, SaveWork};
use crate::kit::files_in::{PickOptions, pick_paths};
use crate::records::Read;
use crate::records::settings_page::{AppearanceSettingsRecord, Background, BackgroundKind, choose_background_picture_now, patch_look_now, read_settings_snapshot};

/// What Appearance shows of the background beyond the saved record.
pub(crate) struct LookState {
	/// The darkness while its slider is dragged.
	pub(crate) dark_draft: Option<f32>,
	/// The fog's color or the plain color, whichever is picked, while a strip is dragged.
	pub(crate) color_draft: Option<Oklch>,
	/// Why the last picture chosen was not used: the services' sentence.
	pub(crate) picture_error: Option<SharedString>,
	/// A picture is being softened and saved.
	pub(crate) choosing: bool,
	/// Another background was picked while the picture was being softened, so the picture is only
	/// kept and that pick stays.
	picked_since: bool,
	jobs: SaveLine<LookJob>,
	/// A save was refused, so the saved look is read back once no pick waits.
	read_back: bool,
	/// Picks made so far, a picture chosen among them.
	picks: u64,
	_choose: Task<()>,
	/// The open file chooser. The notes folder's has its own, so neither drops the other's answer.
	_picker: Task<()>,
}

/// A job on the look's line: one field to save, or a read of the saved look to show. Both run on
/// one line, so a read never races a newer pick.
#[derive(Clone)]
enum LookJob {
	Save(Arc<gs_services::App>, Json),
	ReadBack(Arc<gs_services::App>),
}

const LOOK_JOBS: SaveWork<SettingsPage, LookJob, Option<AppearanceSettingsRecord>> = SaveWork {
	label: "save-look",
	line: |page| &mut page.look.jobs,
	save: |job| match job {
		LookJob::Save(app, patch) => patch_look_now(app, patch).map(|()| None),
		LookJob::ReadBack(app) => read_settings_snapshot(app).map(|snap| Some(snap.appearance)),
	},
	// One waiting save of the look holds every field picked since, each at its newest value.
	fold: |waiting, job| match (waiting, job) {
		// Merged as the services merge a patch, so one save equals the picks made in turn: a kept
		// picture or color, and a picture taken away, survive a later pick of another background.
		(LookJob::Save(_, fields), LookJob::Save(_, patch)) => {
			if let (Some(fields), Some(newer)) = (fields.as_obj_mut(), patch.as_obj()) {
				merge_changes(fields, newer);
			}
			None
		}
		(LookJob::ReadBack(_), LookJob::ReadBack(_)) => None,
		(_, job) => Some(job),
	},
	saved: |page, _, answer, more, cx| match answer {
		// A pick waits, and shows what it will save: the read-back goes after it.
		Some(_) if more => {}
		Some(saved) => {
			page.look.read_back = false;
			if let Read::Ready(snap) = &mut page.record {
				snap.appearance = saved.clone();
			}
			let _ = page.frame.update(cx, |frame, cx| frame.apply_appearance(saved, cx));
			cx.notify();
		}
		None => page.read_back_when_settled(more, cx),
	},
	failed: |page, job, why, more, cx| {
		match job {
			LookJob::Save(..) => {
				eprintln!("[settings] couldn't save the background: {why}");
				page.error = Some(why.into());
				page.look.read_back = true;
				page.read_back_when_settled(more, cx);
			}
			// The refusal stays shown; reading again would fail the same way.
			LookJob::ReadBack(_) => {
				eprintln!("[settings] couldn't read the saved background: {why}");
				page.look.read_back = false;
			}
		}
		cx.notify();
	},
};

impl LookState {
	/// What a read of all the settings needs to know, when it starts and when it lands, to tell
	/// whether a pick, a save or a read of the look overlapped it.
	pub(crate) fn mark(&self) -> (u64, bool) {
		(self.picks, self.choosing || self.jobs.busy())
	}
}

impl Default for LookState {
	fn default() -> Self {
		Self {
			dark_draft: None,
			color_draft: None,
			picture_error: None,
			choosing: false,
			picked_since: false,
			jobs: SaveLine::default(),
			read_back: false,
			picks: 0,
			_choose: Task::ready(()),
			_picker: Task::ready(()),
		}
	}
}

/// The color a plain background starts from: the first space color's hue and strength (Blue, the
/// window's color outside a space), as dark as a plain background is held.
pub(crate) fn plain_start() -> u32 {
	rgb_of(Oklch { lightness: BACKGROUND_MAX_LIGHTNESS, ..oklch_of(SPACE_VIVID[0]) })
}


/// The `look` patch for the darkness at the stop `stop`, a whole percent.
fn darkness_patch(stop: usize) -> Json {
	json!({ "darkLayer": stop as f64 / 100. })
}

impl SettingsPage {
	fn appearance_now(&self) -> AppearanceSettingsRecord {
		self.record.ready().map(|snap| snap.appearance.clone()).unwrap_or_default()
	}

	/// A tap on a Background tile: the kind is saved at once, and the picture or the color kept from
	/// before comes back with it. Your picture with none kept opens the file chooser, and Plain color
	/// with none kept starts from blue.
	pub(crate) fn pick_background(&mut self, kind: BackgroundKind, window: &mut Window, cx: &mut Context<Self>) {
		let now = self.appearance_now();
		// The background already picked counts too: pressing it says to stay on it.
		self.look.picked_since = kind != BackgroundKind::Picture;
		if now.kind == kind {
			return;
		}
		self.look.picture_error = None;
		let color = match kind {
			BackgroundKind::Picture if now.picture.is_none() || self.picture_missing(cx) => return self.choose_picture(window, cx),
			BackgroundKind::Color if now.color.is_none() => Some(plain_start()),
			_ => None,
		};
		let mut patch = json!({ "kind": kind.stored() });
		let mut next = AppearanceSettingsRecord { kind, ..now };
		if let (Some(rgb), Some(fields)) = (color, patch.as_obj_mut()) {
			fields.insert("color", format!("#{rgb:06x}"));
			next.color = color;
		}
		self.save_look(next, json!({ "backdrop": patch }), cx);
	}

	/// Whether the picture the learner keeps could not be read, so its tile offers to choose one.
	pub(crate) fn picture_missing(&self, cx: &gpui_kit::App) -> bool {
		self.frame.read_with(cx, |frame, _| frame.picture_failed()).unwrap_or(false)
	}

	/// Opens the file chooser; the chosen picture is softened and saved by the services.
	pub(crate) fn choose_picture(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
		if self.look.choosing {
			return;
		}
		let (page, failed) = (cx.weak_entity(), cx.weak_entity());
		self.look._picker = pick_paths(
			PickOptions { files: true, directories: false, multiple: false, prompt: Some("Use as background".into()) },
			Rc::new(move |paths, cx| {
				if let Some(path) = paths.into_iter().next() {
					let _ = page.update(cx, |page, cx| page.use_picture(path, cx));
				}
			}),
			move |why, cx| {
				let _ = failed.update(cx, |page, cx| {
					page.look.picture_error = Some(why);
					cx.notify();
				});
			},
			cx,
		);
	}

	pub(crate) fn use_picture(&mut self, path: std::path::PathBuf, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		self.look.picks += 1;
		self.look.choosing = true;
		self.look.picked_since = false;
		self.look.picture_error = None;
		cx.notify();
		self.look._choose = bridge::run(cx, "choose-background-picture", async move { choose_background_picture_now(&app, path).await }, |page, result, cx| {
			page.look.choosing = false;
			match result.and_then(|chosen| chosen) {
				// The saved look is read on the saves' own line, after any pick still waiting there.
				Ok(()) => {
					let _ = page.frame.update(cx, |frame, _| frame.read_picture_again());
					// The services saved the picture as the background on their own, before or after a
					// pick made meanwhile, so the newest one is saved again behind both.
					if let Some(app) = page.app.clone() {
						let kind = if page.look.picked_since { page.appearance_now().kind } else { BackgroundKind::Picture };
						page.look.jobs.push(LookJob::Save(app, json!({ "backdrop": { "kind": kind.stored() } })), LOOK_JOBS, cx);
					}
					page.look.read_back = true;
					page.read_back_when_settled(false, cx);
				}
				Err(why) => {
					eprintln!("[settings] the background picture was not used: {why}");
					page.look.picture_error = Some(why.into());
				}
			}
			cx.notify();
		});
	}

	/// Remove picture: the fog takes its place, and the services remove the kept file.
	pub(crate) fn remove_picture(&mut self, cx: &mut Context<Self>) {
		self.look.picture_error = None;
		let next = AppearanceSettingsRecord { kind: BackgroundKind::Fog, picture: None, ..self.appearance_now() };
		self.save_look(next, json!({ "backdrop": { "kind": BackgroundKind::Fog.stored(), "picture": null } }), cx);
	}

	/// The window follows a strip being dragged: the fog's color or the plain color, as `of` makes it.
	pub(crate) fn slide_color(&mut self, of: fn(u32) -> Background, pick: Oklch, cx: &mut Context<Self>) {
		if !self.active {
			return;
		}
		self.look.color_draft = Some(pick);
		let dark = self.appearance_now().darkness;
		let _ = self.frame.update(cx, |frame, cx| frame.show_background(&of(rgb_of(pick)), dark, cx));
		cx.notify();
	}

	/// Saves the color a strip was let go at, with its background as the one picked.
	pub(crate) fn pick_color(&mut self, of: fn(u32) -> Background, pick: Oklch, cx: &mut Context<Self>) {
		self.look.color_draft = None;
		self.look.picked_since = true;
		let rgb = rgb_of(pick);
		let next = self.appearance_now().showing(of(rgb));
		let field = if next.kind == BackgroundKind::Fog { "fog" } else { "color" };
		let mut backdrop = json!({ "kind": next.kind.stored() });
		if let Some(fields) = backdrop.as_obj_mut() {
			fields.insert(field, format!("#{rgb:06x}"));
		}
		self.save_look(next, json!({ "backdrop": backdrop }), cx);
	}

	/// The window follows the darkness slider while it is dragged.
	pub(crate) fn slide_darkness(&mut self, dark: f32, cx: &mut Context<Self>) {
		if !self.active {
			return;
		}
		self.look.dark_draft = Some(dark);
		let background = self.appearance_now().background();
		let _ = self.frame.update(cx, |frame, cx| frame.show_background(&background, dark, cx));
		cx.notify();
	}

	/// Saves the darkness at the slider's stop `stop`, a whole percent.
	pub(crate) fn pick_darkness(&mut self, stop: usize, cx: &mut Context<Self>) {
		self.look.dark_draft = None;
		let mut next = self.appearance_now();
		next.darkness = stop as f32 / 100.;
		self.save_look(next, darkness_patch(stop), cx);
	}

	/// Shows `next` at once and saves the one field in `patch` after any job still on the line. A
	/// refused save shows why, and once no pick waits the saved look is read back and shown.
	fn save_look(&mut self, next: AppearanceSettingsRecord, patch: Json, cx: &mut Context<Self>) {
		self.look.picks += 1;
		if let Read::Ready(snap) = &mut self.record {
			snap.appearance = next.clone();
		}
		let _ = self.frame.update(cx, |frame, cx| frame.apply_appearance(next, cx));
		self.error = None;
		cx.notify();
		let Some(app) = self.app.clone() else { return };
		self.look.jobs.push(LookJob::Save(app, patch), LOOK_JOBS, cx);
	}

	/// Reads the saved look back, to show it, once a refusal is owed one and no pick waits.
	fn read_back_when_settled(&mut self, more: bool, cx: &mut Context<Self>) {
		if more || !self.look.read_back {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		self.look.jobs.push(LookJob::ReadBack(app), LOOK_JOBS, cx);
	}

}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::records::settings_page::patch_look_now;

	/// Every stop of the darkness, the top one and the least too, is saved as the exact percent.
	#[test]
	fn every_darkness_stop_is_saved_exactly() {
		use gs_core::records::settings_look::{DARKNESS_LEAST, DARKNESS_MAX};

		let root = std::env::temp_dir().join(format!("gs-darkness-{}-{}", std::process::id(), gs_base::clock::now_ms()));
		let app = gs_services::App::new(gs_base::config::Paths::new(root.join("data"), root.join("home"), root.join("tmp"), root.clone()), None);
		for stop in [DARKNESS_MAX, DARKNESS_LEAST].map(|share| (share * 100.).round() as usize) {
			patch_look_now(&app, &darkness_patch(stop)).unwrap_or_else(|why| panic!("stop {stop} was refused: {why}"));
			let saved = app.stores.settings.read_settings().unwrap().expect("saved settings")["look"]["darkLayer"].as_f64();
			assert_eq!(saved, Some(stop as f64 / 100.), "stop {stop}");
		}
		let _ = std::fs::remove_dir_all(&root);
	}

	#[test]
	fn a_plain_color_starts_from_blues_hue_held_dark() {
		let start = oklch_of(plain_start());
		assert!((start.lightness - BACKGROUND_MAX_LIGHTNESS).abs() < 0.01, "{start:?}");
		assert!((start.hue - oklch_of(SPACE_VIVID[0]).hue).abs() < 3., "{start:?}");
	}
}
