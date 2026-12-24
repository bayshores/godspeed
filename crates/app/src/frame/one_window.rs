//! One Window frame actions: the open file and the right column of a space, Find (`⌘F`), Finder
//! reveal, opening the godspeed folder, vault note launch, and native file/folder pickers.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{App, Context, Entity, Global, SharedString, Window};
use gs_base::tasks;
use gs_services::app::agent_folder::working_folder;

use super::Frame;
use super::kept_files::say_refused;
use super::window::main_window;
use crate::bridge;
use crate::kit::files_in::{PickOptions, pick_paths};
use crate::kit::notice::NoticeSpec;
use crate::kit::one_window::fits_two_columns;
use crate::look::quiet;
use crate::motion::travel::PageRenderer;
use crate::pages::progress::ProgressModel;
use crate::pages::{Place, SpacePage};
use crate::records::files_ops::{copy_paths_into_space, drop_into_space, link_first_folder_now, open_vault_path, show_folder};
use crate::view_state::{OpenRightFile, RightTab};

impl Frame {
	pub(super) fn build_progress_model(&mut self, id: &SharedString, frame: &Entity<Frame>, cx: &App) -> Rc<ProgressModel> {
		// While a chat starts from the space's page (sent from its box or a lesson started there), the
		// page keeps what it showed: the new chat must not turn it into the overview before the window
		// steps into the chat. Its box is not held, so it answers the press at once.
		let held = (self.ask_page.read(cx).sending() || self.lesson_start_busy()).then(|| self.models.progress.held(|key| key.3 == *id)).flatten();
		let ask_model = self.cached_ask_model(id.clone(), cx);
		let (feed, corner, changes, now, view) = (self.feed.read(cx), &self.corner, self.changes, self.now, self.view_state.state());
		let fv = changes.feed;
		let overview = (fv.spaces, fv.deadlines, fv.progress, fv.teacher);
		let entities = (frame.clone(), self.progress.clone(), self.files.clone());
		let extra = (fv.lessons, fv.models, changes.ask, changes.files, corner.version, self.lesson_start.version);
		self.models.progress.of((overview, changes.progress, now, id.clone(), extra), || {
			let right_gap = super::corner::right_column_gap(feed, corner, id);
			let mut model = ProgressModel::new((feed, view), id, now, entities, ask_model, right_gap, cx);
			if let Some(held) = held {
				(model.shown, model.starts) = (held.shown.clone(), held.starts.clone());
			}
			model
		})
	}

	/// A space's page. Every space draws in the same element namespace, so the large words and the
	/// panel keep their glides from one space's tab to the next.
	pub(super) fn progress_page(&mut self, id: &SharedString, frame: &Entity<Frame>, cx: &App) -> PageRenderer {
		let model = self.build_progress_model(id, frame, cx);
		Rc::new(move |room, outgoing, window, cx| quiet::progress(&model, room, outgoing, window, cx))
	}

	/// Resolves a space file's display name from `Feed`, falling back to `file_id`.
	pub(super) fn space_file_name(&self, space_id: &SharedString, file_id: &SharedString, cx: &App) -> SharedString {
		self.feed.read(cx).data().space_file_name(space_id, file_id)
	}

	/// Opens `file_id` at 1-based `page` inside `workspace_key`'s right-column `File` tab, switching
	/// to `RightTab::File` without replacing the middle sheet; the open file brings the column.
	pub(crate) fn open_right_file(
		&mut self,
		workspace_key: SharedString,
		file_id: SharedString,
		page: usize,
		opened_from_chat: bool,
		cx: &mut Context<Self>,
	) {
		let page = page.max(1);
		self.progress.update(cx, |page, _| page.file_opened());
		self.view_state.set_open_right_file(&workspace_key, Some(OpenRightFile { file_id: file_id.clone(), page, opened_from_chat }));
		self.view_state.set_right_tab(&workspace_key, RightTab::File);
		self.files.update(cx, |files, cx| files.preview_space_file_at(&workspace_key, file_id.clone(), page, cx));
		self.lesson.update(cx, |lesson, cx| lesson.file_shown(Some(&file_id), cx));
		self.progress.read(cx).file_place.ask();
		let name = self.space_file_name(&workspace_key, &file_id, cx);
		self.ask_page.update(cx, |ask, cx| ask.set_inline_file(Some((file_id, name)), cx));
		self.changes.progress += 1;
		self.changes.lesson += 1;
		cx.notify();
	}

	/// Navigates to `space_id`'s Space overview (when outside that space) and opens `file_id` at
	/// the 1-based `page` in its right-column `File` tab. Used by external links such as Graph,
	/// Deadline covers and a step of Follow's slip.
	pub(crate) fn open_space_file(&mut self, space_id: SharedString, file_id: SharedString, page: usize, cx: &mut Context<Self>) {
		let target_place = Place::Space { id: space_id.clone(), page: SpacePage::Progress };
		if *self.place.shown() != target_place {
			self.go(target_place, cx);
		}
		self.open_right_file(space_id, file_id, page, false, cx);
	}

	/// Closes the right-column `File` tab for `workspace_key`. With that tab picked, it goes to
	/// `Plan` if active or `Deadlines` otherwise; another tab the learner picked stays.
	pub(crate) fn close_right_file(&mut self, workspace_key: SharedString, has_active_plan: bool, cx: &mut Context<Self>) {
		self.view_state.set_open_right_file(&workspace_key, None);
		self.lesson.update(cx, |lesson, cx| lesson.file_shown(None, cx));
		if self.view_state.state().right_tab(&workspace_key) == RightTab::File {
			self.view_state.set_right_tab(&workspace_key, if has_active_plan { RightTab::Plan } else { RightTab::Deadlines });
		}
		self.ask_page.update(cx, |ask, cx| ask.set_inline_file(None, cx));
		self.changes.progress += 1;
		self.changes.lesson += 1;
		cx.notify();
	}

	/// Whether `file_id` has left `space`, as one moved to the Trash has. The space's own record is
	/// asked too, since the feed can be behind on a file just added. A space the feed has not read
	/// says nothing about its files.
	pub(super) fn file_gone(&self, space: &SharedString, file_id: &SharedString, cx: &App) -> bool {
		let Some(progress) = self.feed.read(cx).data().progress.get(space).and_then(|read| read.ready()) else { return false };
		if progress.space_files.iter().any(|file| file.id == *file_id) {
			return false;
		}
		let in_record = self.app.as_ref().is_some_and(|app| {
			let record = app.stores.spaces.get_space(space);
			record.is_none_or(|record| record["files"].items().iter().any(|file| file["id"].as_str() == Some(&**file_id)))
		});
		!in_record
	}

	/// Closes the file open in the space on show once it has left the space.
	pub(super) fn close_gone_file(&mut self, cx: &mut Context<Self>) {
		let Some(space) = self.shown_space(cx) else { return };
		let Some(file_id) = self.view_state.state().open_right_file(&space).map(|open| open.file_id.clone()) else { return };
		if self.file_gone(&space, &file_id, cx) {
			self.close_right_file(space, self.lesson_plan_active.2, cx);
		}
	}

	/// Switches the active right-column mode (`Plan`, `File`, or `Deadlines`) for `workspace_key`.
	pub(crate) fn select_right_tab(&mut self, workspace_key: SharedString, tab: RightTab, cx: &mut Context<Self>) {
		self.view_state.set_right_tab(&workspace_key, tab);
		self.changes.progress += 1;
		self.changes.lesson += 1;
		cx.notify();
	}

	/// Updates the current 1-based PDF page in `workspace_key`'s right-column `File` tab.
	pub(crate) fn set_right_file_page(&mut self, workspace_key: SharedString, page: usize, cx: &mut Context<Self>) {
		let page = page.max(1);
		if let Some(mut open) = self.view_state.state().open_right_file(&workspace_key).cloned() {
			open.page = page;
			self.view_state.set_open_right_file(&workspace_key, Some(open));
		}
		self.files.update(cx, |files, cx| files.set_preview_pdf_page(page, cx));
		self.progress.read(cx).file_place.ask();
		self.changes.progress += 1;
		self.changes.lesson += 1;
		cx.notify();
	}

	/// Whether the bar offers to link a folder on the space's page shown: not to a space that has a
	/// folder or files, nor to one that holds nothing, whose page is only its question and Ask box.
	pub(crate) fn offer_folder(&self, cx: &App) -> bool {
		let Place::Space { id, page: SpacePage::Progress } = self.place.shown() else {
			return false;
		};
		let data = self.feed.read(cx).data();
		!data.space_has_folder_or_files(id) && !data.space_is_empty(id)
	}

	/// Resolves the owning space id of a saved chat/lesson, or `None` for a chat in no space.
	pub(super) fn lesson_space_id(&self, lesson_id: &SharedString, cx: &App) -> Option<SharedString> {
		let lesson = self.lesson.read(cx);
		if lesson.chat_id.as_ref() == Some(lesson_id) {
			if let Some(space) = lesson.space() {
				return Some(space.clone());
			}
			if lesson.is_record_loaded() {
				return None;
			}
		}
		let feed_data = self.feed.read(cx).data();
		self.lesson_space_hint
			.as_ref()
			.or_else(|| feed_data.lessons.ready()?.iter().find(|row| row.id == *lesson_id)?.space_id.as_ref())
			.cloned()
	}

	/// Resolves the owning space id used by `motion::travel::place_coord` for `place`.
	pub(super) fn travel_space_for(&self, place: &Place, cx: &App) -> Option<SharedString> {
		match place {
			Place::NewSpace => None,
			Place::SavedLesson(id) => self.lesson_space_id(id, cx),
			_ => place.space().cloned().or_else(|| self.last_space.clone()),
		}
	}

	/// Whether the page shown is a chat in a space, the one page with a right column.
	pub(super) fn chat_in_space(&self, cx: &App) -> bool {
		matches!(self.place.shown(), Place::SavedLesson(id) if self.lesson_space_id(id, cx).is_some())
	}

	/// Whether the page shown has room for a right column once it rests: a chat in a space, its page
	/// wide enough. What a key does is decided by this; what a frame draws, by
	/// `FrameParts::has_right_column`.
	pub(crate) fn has_right_column(&self, window: &Window, cx: &App) -> bool {
		self.chat_in_space(cx) && fits_two_columns(self.page_width(window, cx), cx)
	}

	/// Finds in the sidebar on a space's page, or opens the Search sheet otherwise.
	pub(crate) fn open_one_window_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		match self.place.shown() {
			Place::Space { page: SpacePage::Progress, .. } => self.find_in_sidebar(window, cx),
			_ => self.show_search(window, cx),
		}
	}

	/// Reveals `space_id`'s linked folder in Finder / OS file explorer.
	pub(crate) fn show_space_in_finder(&mut self, space_id: &SharedString, cx: &mut Context<Self>) {
		let folder = self
			.feed
			.read(cx)
			.data()
			.spaces
			.ready()
			.and_then(|spaces| spaces.iter().find(|s| &s.id == space_id))
			.and_then(|s| s.linked_folder.as_ref())
			.cloned();
		if let Some(path) = folder
			&& let Err(why) = show_folder(&path)
		{
			eprintln!("[frame] couldn't show space folder {path}: {why}");
			self.notify_notice(NoticeSpec { space_color: None, words: why.into(), error: true, key: None }, cx);
		}
	}

	/// Opens the godspeed folder in the system file browser. A folder no session has opened yet is
	/// set up first, so the menu item always has something to show.
	pub(crate) fn open_godspeed_folder(&mut self, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		bridge::read(
			cx,
			"open-godspeed-folder",
			move || working_folder(&app).and_then(|folder| crate::os::open::open_path(&folder.to_string_lossy())),
			|frame, result, cx| {
				if let Err(why) = result.and_then(|opened| opened) {
					eprintln!("[frame] couldn't open the godspeed folder: {why}");
					frame.notify_notice(NoticeSpec { space_color: None, words: "Couldn't open the godspeed folder.".into(), error: true, key: None }, cx);
				}
			},
		)
		.detach();
	}

	/// Opens a resolved vault note in Obsidian or the system file browser.
	pub(crate) fn open_vault_note(&mut self, path: &str, obsidian: bool, cx: &mut Context<Self>) {
		if let Err(why) = open_vault_path(path, obsidian) {
			eprintln!("[frame] couldn't open note {path}: {why}");
			self.notify_notice(NoticeSpec { space_color: None, words: why.into(), error: true, key: None }, cx);
		}
	}

	/// Opens the native file picker and copies selected files into `space_id`.
	pub(crate) fn add_files_to_space(&mut self, space_id: SharedString, cx: &mut Context<Self>) {
		let options = PickOptions { files: true, directories: false, multiple: true, prompt: Some("Add files".into()) };
		self.pick_for_space(space_id, options, |app, space, paths, cx| add_files(app, space, paths, say_if_refused, cx), cx);
	}

	/// Opens the native folder picker and links the chosen folder to `space_id`.
	pub(crate) fn link_folder_to_space(&mut self, space_id: SharedString, cx: &mut Context<Self>) {
		let options = PickOptions { files: false, directories: true, multiple: false, prompt: Some("Link a folder".into()) };
		self.pick_for_space(space_id, options, link_folder, cx);
	}

	/// Opens a picker for `space_id` and hands what is picked to `take`. The Mac's picker leaves the
	/// window free, so each picker answers for itself, also once the window has closed, and a new
	/// space the learner left meanwhile is kept until it has.
	pub(super) fn pick_for_space(&mut self, space_id: SharedString, options: PickOptions, take: fn(&Arc<gs_services::App>, SharedString, Vec<PathBuf>, &mut App), cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		cx.default_global::<Filling>().0.push(space_id.clone());
		let (failed, space) = (cx.weak_entity(), space_id.clone());
		let picking = pick_paths(
			options,
			Rc::new(move |paths, cx| take(&app, space.clone(), paths, cx)),
			move |why, cx| {
				let _ = failed.update(cx, |frame, cx| frame.say_no_picker(why, cx));
			},
			cx,
		);
		cx.spawn(async move |_, cx| {
			picking.await;
			cx.update(|cx| done_filling(&space_id, cx));
		})
		.detach();
	}

	/// Files and folders dropped on the sidebar's Files.
	pub(crate) fn drop_paths_into_space(&mut self, space_id: SharedString, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
		let Some(app) = &self.app else { return };
		fill_space(app, "one-window-drop", space_id, move |app, space| drop_into_space(app, space, &paths), say_if_refused, cx);
	}
}

/// The space of each open picker and of each pick or drop still at work: its files are not in the
/// space's record yet, so a new space looks left as it was made until then. The app holds them, as
/// both can outlive the window they began in.
#[derive(Default)]
pub(super) struct Filling(pub(super) Vec<SharedString>);

impl Global for Filling {}

/// One picker, pick or drop of `space_id` has ended: a new space nothing came into may go.
fn done_filling(space_id: &SharedString, cx: &mut App) {
	let filling = &mut cx.default_global::<Filling>().0;
	if let Some(at) = filling.iter().position(|id| id == space_id) {
		filling.swap_remove(at);
	}
	if let Some((_, frame)) = main_window(cx) {
		frame.update(cx, |frame, cx| frame.drop_untouched_spaces(cx));
	}
}

/// Copies the picked files `paths` into `space_id` and hands `show` how it went.
pub(super) fn add_files(
	app: &Arc<gs_services::App>,
	space_id: SharedString,
	paths: Vec<PathBuf>,
	show: impl FnOnce(Result<(), String>, &mut App) + 'static,
	cx: &mut App,
) {
	fill_space(app, "one-window-add-files", space_id, move |app, space| copy_paths_into_space(app, space, &paths), show, cx);
}

fn link_folder(app: &Arc<gs_services::App>, space_id: SharedString, paths: Vec<PathBuf>, cx: &mut App) {
	let Some(folder) = paths.first().map(|path| path.to_string_lossy().into_owned()) else { return };
	fill_space(app, "one-window-link-folder", space_id, move |app, space| link_first_folder_now(app, space, &folder), say_if_refused, cx);
}

/// Puts what a pick's or a drop's work refused in a notice.
pub(crate) fn say_if_refused(result: Result<(), String>, cx: &mut App) {
	if let Err(why) = result {
		say_refused(why.into(), cx);
	}
}

/// Runs a pick's or a drop's work on `space_id` and hands `show` how it went. Each runs to its end
/// with no page or window held, so a newer drop never drops an older one's answer and a closed
/// window drops none. A new space the learner left meanwhile is kept for it, and removed here when
/// nothing came in.
pub(crate) fn fill_space(
	app: &Arc<gs_services::App>,
	label: &'static str,
	space_id: SharedString,
	work: impl FnOnce(&Arc<gs_services::App>, &str) -> Result<(), String> + Send + 'static,
	show: impl FnOnce(Result<(), String>, &mut App) + 'static,
	cx: &mut App,
) {
	let (app, space) = (app.clone(), space_id.to_string());
	cx.default_global::<Filling>().0.push(space_id.clone());
	let answer = tasks::spawn_blocking(label, move || work(&app, &space));
	cx.spawn(async move |cx| {
		let result = answer.await.map_err(|err| format!("[{label}] {err}")).and_then(|done| done);
		if let Err(why) = &result {
			eprintln!("[frame] {label} on space {space_id}: {why}");
		}
		cx.update(|cx| {
			show(result, cx);
			done_filling(&space_id, cx);
		});
	})
	.detach();
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
	use std::sync::mpsc::channel;

	use gpui_kit::{AppContext as _, HeadlessAppContext, px, size};
	use gs_json::json;
	use gs_services::spaces::{add_copied_file, add_new_space, drop_untouched_spaces};

	use super::*;
	use crate::frame::day_clock::tests::until;
	use crate::headless;
	use crate::kit::files_in::tests::{Answer, answer_picker};
	use crate::records::Read;
	use crate::records::feed::{
		Snapshot,
		tests::{Scratch, scratch_app},
	};
	use crate::records::spaces::Space;

	#[test]
	fn a_linked_folder_or_note_that_is_gone_raises_a_notice() {
		let gone = std::env::temp_dir().join(format!("gs-gone-{}", gs_base::ids::uuid())).to_string_lossy().into_owned();
		let mut cx = headless::context();
		let (_window, frame) = headless::open(&mut cx, size(px(1440.), px(900.)), |window, cx| {
			let mut data = Snapshot::waiting(cx.background_executor().now());
			data.spaces = Read::Ready(vec![Space::from_summary(&json!({ "id": "spc_1", "name": "Physics", "linkedFolder": gone.clone() }))]);
			cx.new(|cx| Frame::fixed(data, window, cx))
		});
		cx.update(|cx| {
			frame.update(cx, |frame, cx| {
				frame.show_space_in_finder(&"spc_1".into(), cx);
				assert_eq!(frame.notice_words(), ["Can't find this folder on your computer."]);
				frame.open_vault_note(&gone, true, cx);
				assert!(frame.notice_words().iter().any(|words| words == "Can't find this on your computer."), "{:?}", frame.notice_words());
			});
		});
	}

	/// The menu item sets up a folder no session has opened yet, and says when it cannot.
	#[test]
	fn opening_the_godspeed_folder_makes_it_first_or_says_it_cannot() {
		for blocked in [false, true] {
			let (_scratch, app) = scratch_app();
			let folder = app.paths.default_agent_folder.clone();
			if blocked {
				gs_base::fsx::write_atomic(&folder, b"a file where the folder goes", None).unwrap();
			}
			let mut cx = headless::context();
			cx.allow_parking();
			let (_window, frame) = headless::open(&mut cx, size(px(1440.), px(900.)), |window, cx| cx.new(|cx| Frame::new(app.clone(), window, cx)));
			cx.update(|cx| frame.update(cx, |frame, cx| frame.open_godspeed_folder(cx)));
			if blocked {
				until(&mut cx, "the notice", |cx| frame.read(cx).notice_words().iter().any(|words| words == "Couldn't open the godspeed folder."));
			} else {
				let shown = folder.to_string_lossy();
				until(&mut cx, "the folder to open", |_| crate::os::open::started().iter().any(|line| line.contains(&*shown)));
				assert!(folder.is_dir());
			}
		}
	}

	/// The spaces with a picker open or work still on its way in.
	fn filling_now(cx: &App) -> Vec<SharedString> {
		cx.try_global::<Filling>().map(|filling| filling.0.clone()).unwrap_or_default()
	}

	fn page(id: &SharedString) -> Place {
		Place::Space { id: id.clone(), page: SpacePage::Progress }
	}

	/// The window on the page of a new space, `filling`, beside a named space and `left`, another
	/// new one.
	struct OnNewSpace {
		frame: Entity<Frame>,
		cx: HeadlessAppContext,
		app: Arc<gs_services::App>,
		named: SharedString,
		filling: SharedString,
		left: SharedString,
		_scratch: Scratch,
	}

	fn open_on_new_space() -> OnNewSpace {
		let (scratch, app) = scratch_app();
		let id_of = |space: gs_json::Json| SharedString::from(space["id"].str_or_empty().to_owned());
		let named = id_of(app.stores.spaces.create_space(&json!({ "name": "Wave Optics" })).unwrap());
		let (filling, left) = (id_of(add_new_space(&app).unwrap()), id_of(add_new_space(&app).unwrap()));
		let mut cx = headless::context();
		cx.allow_parking();
		let (_window, frame) = headless::open(&mut cx, size(px(1440.), px(900.)), |window, cx| {
			cx.new(|cx| {
				let mut frame = Frame::new(app.clone(), window, cx);
				frame.open_at(page(&filling), cx);
				frame
			})
		});
		until(&mut cx, "the spaces", |cx| frame.read(cx).feed.read(cx).data().spaces.ready().is_some());
		OnNewSpace { frame, cx, app, named, filling, left, _scratch: scratch }
	}

	fn notes_file() -> PathBuf {
		let dir = std::env::temp_dir().join(format!("gs-pick-{}", gs_base::ids::uuid()));
		std::fs::create_dir_all(&dir).unwrap();
		let notes = dir.join("notes.md");
		gs_base::fsx::write_atomic(&notes, b"# Waves\n", None).unwrap();
		notes
	}

	/// A new space the learner leaves while its picker is open waits for the answer, and takes the
	/// files even when another picker was opened since.
	#[test]
	fn a_new_space_left_early_waits_for_its_open_picker() {
		let notes = notes_file();
		let answers: [Answer; 3] = [Ok(Some(vec![notes.clone()])), Ok(None), Err(std::io::Error::other("no file chooser").into())];
		for answer in answers {
			let (picked, failed) = (matches!(answer, Ok(Some(_))), answer.is_err());
			let OnNewSpace { _scratch, app, mut cx, frame, named, filling, left } = open_on_new_space();
			let there = |id: &str| app.stores.spaces.get_space(id).is_some();
			cx.update(|cx| {
				frame.update(cx, |frame, cx| {
					frame.add_files_to_space(filling.clone(), cx);
					frame.go(page(&named), cx);
					frame.add_files_to_space(named.clone(), cx);
				});
			});
			until(&mut cx, "the other new space to go", |_| !there(&left));
			// One removal runs at a time: once this one has, the window's is over.
			drop_untouched_spaces(&app, &[filling.to_string()]).unwrap();
			assert!(there(&filling), "the space went while its picker was open");

			cx.update(|cx| answer_picker("Add files", answer, cx));
			cx.run_until_parked();
			let said = cx.update(|cx| frame.read(cx).notice_words());
			assert_eq!(said.iter().any(|words| words == "Couldn't open the file picker."), failed, "{said:?}");
			if picked {
				until(&mut cx, "the file's work to end", |cx| !filling_now(cx).contains(&filling));
				assert_eq!(app.stores.spaces.get_space(&filling).unwrap()["files"].items().len(), 1, "the file was lost");
			} else {
				until(&mut cx, "the space nothing came into to go", |_| !there(&filling));
			}
		}
		let _ = std::fs::remove_dir_all(notes.parent().unwrap());
	}

	#[test]
	fn files_picked_after_the_sync_dialog_closed_still_go_into_the_space() {
		let notes = notes_file();
		let OnNewSpace { _scratch, app, mut cx, frame, named, .. } = open_on_new_space();
		cx.update(|cx| frame.update(cx, |frame, cx| frame.sync_copy_paths(&named, vec![notes.clone()], cx)));
		until(&mut cx, "the file's work to end", |cx| filling_now(cx).is_empty());
		assert_eq!(app.stores.spaces.get_space(&named).unwrap()["files"].items().len(), 1, "the file was lost");
		let _ = std::fs::remove_dir_all(notes.parent().unwrap());
	}

	/// A new space the learner leaves while a file is on its way into it stays with the file, and
	/// goes when the file was refused.
	#[test]
	fn a_new_space_left_early_waits_for_its_file() {
		for refused in [false, true] {
			let OnNewSpace { _scratch, app, mut cx, frame, named, filling, left } = open_on_new_space();
			let there = |id: &str| app.stores.spaces.get_space(id).is_some();

			let (arrive, arrived) = channel::<()>();
			let work = move |app: &Arc<gs_services::App>, space: &str| {
				arrived.recv().map_err(|err| err.to_string())?;
				if refused {
					return Err("That file is too large.".to_owned());
				}
				add_copied_file(app, space, "notes.md", b"# Waves\n").map(drop).map_err(|failure| failure.error)
			};
			cx.update(|cx| {
				frame.update(cx, |frame, cx| {
					fill_space(&app, "test-add", filling.clone(), work, say_if_refused, cx);
					frame.go(page(&named), cx);
				});
			});
			until(&mut cx, "the other new space to go", |_| !there(&left));
			// One removal runs at a time: once this one has, the window's is over.
			drop_untouched_spaces(&app, &[filling.to_string()]).unwrap();
			assert!(there(&filling), "the space went before its file was in");

			arrive.send(()).unwrap();
			if refused {
				until(&mut cx, "the space nothing came into to go", |_| !there(&filling));
			} else {
				until(&mut cx, "the file's work to end", |cx| filling_now(cx).is_empty());
				assert_eq!(drop_untouched_spaces(&app, &[]).unwrap(), Vec::<String>::new());
				assert_eq!(app.stores.spaces.get_space(&filling).unwrap()["files"].items().len(), 1, "the file was lost");
			}
		}
	}
}
