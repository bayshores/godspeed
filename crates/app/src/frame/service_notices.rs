//! What the services did or could not do that the learner must hear on any page, each as one notice
//! at the window's foot: a rule the teacher saved (Undo), files gone from a linked folder, and notes
//! that could not be written (Try again, or Settings when their folder is gone). A space check that
//! ended is heard here too, and told in `check_offer`.

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{App, Context, SharedString, Task};
use gs_base::events::{Event, EventKind};
use gs_json::Json;
use gs_services::app::agent_rules::remove_rule;
use gs_services::vault::{VaultHealth, VaultStatus, VaultWaiting, retry_vault, vault_status};

use super::Frame;
use crate::bridge;
use crate::kit::notice::{NoticeKey, NoticeSpec};
use crate::kit::popup::OnAction;
use crate::kit::settings::waiting_line;
use crate::records::Read;

const EVENTS: &[EventKind] = &[EventKind::RulesChanged, EventKind::FilesRemoved, EventKind::SpaceChecked, EventKind::VaultNotesChanged];

pub(super) struct ServiceNotices {
	_events: Task<()>,
	/// What came while a window that just opened was still reading the names it is told with.
	pub(super) held: Vec<Event>,
	/// The newest read of the notes folder. A newer one replaces it, so an older answer never lands.
	_vault_read: Task<()>,
	/// The unwritten notes last told, and the notice that told them: the services look again every
	/// minute, and the same trouble is told once.
	vault_said: Option<(VaultWaiting, u64)>,
	/// While Try again writes, its own answer is the one to tell: a read between two notes would
	/// find the old failure of the second.
	retrying: bool,
}

impl Default for ServiceNotices {
	fn default() -> Self {
		Self { _events: Task::ready(()), held: Vec::new(), _vault_read: Task::ready(()), vault_said: None, retrying: false }
	}
}

impl Frame {
	pub(super) fn watch_service_notices(&mut self, app: &Arc<gs_services::App>, cx: &mut Context<Self>) {
		self.service_notices._events = bridge::on_event(&app.events, EVENTS, cx, Frame::service_event);
		// Notes that could not be written before this window opened send no event of their own.
		self.read_vault(vault_status, cx);
	}

	pub(super) fn service_event(&mut self, event: Event, cx: &mut Context<Self>) {
		if self.names_waiting(cx) {
			self.service_notices.held.push(event);
			return;
		}
		match event.kind {
			EventKind::RulesChanged => self.say_rule_saved(&event.payload["saved"], cx),
			EventKind::FilesRemoved => self.say_files_gone(&event.payload, cx),
			EventKind::SpaceChecked => self.space_checked(&event.payload, cx),
			_ if self.service_notices.retrying => {}
			_ => self.read_vault(vault_status, cx),
		}
	}

	/// Whether the teacher's name or the spaces are still being read for the first time. A read that
	/// failed counts as ended, so what is held is told all the same.
	pub(super) fn names_waiting(&self, cx: &App) -> bool {
		let data = self.feed.read(cx).data();
		matches!(data.teacher, Read::Waiting { .. }) || matches!(data.spaces, Read::Waiting { .. })
	}

	/// Tells what was held, once the names are read.
	pub(super) fn tell_held(&mut self, cx: &mut Context<Self>) {
		for event in std::mem::take(&mut self.service_notices.held) {
			self.service_event(event, cx);
		}
	}

	fn color_of_space(&self, space_id: &Json, cx: &App) -> Option<usize> {
		let id = space_id.as_str()?;
		self.feed.read(cx).data().spaces.ready()?.iter().find(|space| space.id.as_ref() == id).map(|space| space.color_index)
	}

	/// Names the rule the teacher just saved. A change of the learner's own carries none.
	fn say_rule_saved(&mut self, saved: &Json, cx: &mut Context<Self>) {
		let Some(rule) = saved["text"].as_str().map(str::to_owned) else { return };
		let place = saved["where"].clone();
		let space_color = self.color_of_space(&place["spaceId"], cx);
		let words = format!("{} saved a rule: {rule}", self.feed.read(cx).data().teacher_name());
		let frame = cx.entity();
		let undo: OnAction = Rc::new(move |_, cx| {
			frame.update(cx, |frame, cx| frame.undo_rule(place.clone(), rule.clone(), cx));
		});
		self.notify_notice(NoticeSpec { space_color, words: words.into(), error: false, key: Some(NoticeKey { label: "Undo".into(), act: undo }) }, cx);
	}

	fn undo_rule(&mut self, place: Json, rule: String, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		let words = if place["spaceId"].is_null() { "Couldn't undo that rule. Remove it in Settings, Teacher." } else { "Couldn't undo that rule. Remove it in Edit space." };
		// Detached, so the undo of one rule does not drop the answer of another.
		bridge::read(cx, "undo-saved-rule", move || remove_rule(&app, &place, &rule), move |frame: &mut Frame, result, cx| {
			// A rule that is already gone needs no words.
			if let Err(why) = result.and_then(|removed| removed) {
				eprintln!("[saved-rule] couldn't undo a rule: {why}");
				frame.notify_notice(NoticeSpec { space_color: None, words: words.into(), error: true, key: None }, cx);
			}
		})
		.detach();
	}

	/// One notice for all the files one look at a linked folder found gone.
	fn say_files_gone(&mut self, gone: &Json, cx: &mut Context<Self>) {
		let words = match gone["files"].items() {
			[] => return,
			[file] => format!("{} is no longer in the linked folder, so it and its facts were removed.", file["name"].str_or_empty()),
			files => format!("{} files are no longer in the linked folder, so they and their facts were removed.", files.len()),
		};
		let space_color = self.color_of_space(&gone["spaceId"], cx);
		self.notify_notice(NoticeSpec { space_color, words: words.into(), error: false, key: None }, cx);
	}

	/// Reads the notes folder's state with `work`, off the window's thread: it walks the folder.
	fn read_vault(&mut self, work: fn(&gs_services::App) -> Result<VaultStatus, String>, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		self.service_notices._vault_read = bridge::read(cx, "unwritten-notes", move || work(&app), |frame: &mut Frame, result, cx| {
			frame.service_notices.retrying = false;
			match result.and_then(|status| status) {
				Ok(status) => frame.say_unwritten(status, cx),
				Err(why) => eprintln!("[unwritten-notes] couldn't read the notes folder's state: {why}"),
			}
		});
	}

	/// Says which notes could not be written and why, again only when the names or the reason
	/// change, and takes the notice away once they are written.
	fn say_unwritten(&mut self, status: VaultStatus, cx: &mut Context<Self>) {
		if self.service_notices.vault_said.as_ref().map(|(said, _)| said) == status.waiting.as_ref() {
			return;
		}
		if let Some((_, notice)) = self.service_notices.vault_said.take() {
			self.dismiss_notice(notice, cx);
		}
		let Some(waiting) = status.waiting else { return };
		let folder_gone = status.state == VaultHealth::Missing;
		let label: SharedString = if folder_gone { "Settings".into() } else { "Try again".into() };
		let frame = cx.entity();
		let act: OnAction = Rc::new(move |_, cx| {
			frame.update(cx, |frame, cx| if folder_gone { frame.open_general_settings(cx) } else { frame.retry_unwritten(cx) });
		});
		let words = waiting_line(&waiting, status.obsidian).into();
		let notice = self.notify_notice(NoticeSpec { space_color: None, words, error: true, key: Some(NoticeKey { label, act }) }, cx);
		self.service_notices.vault_said = Some((waiting, notice));
	}

	/// Writes the waiting notes now. The learner asked, so a second failure is said again.
	fn retry_unwritten(&mut self, cx: &mut Context<Self>) {
		self.service_notices.vault_said = None;
		self.service_notices.retrying = true;
		self.read_vault(retry_vault, cx);
	}
}

#[cfg(all(test, target_os = "macos"))]
pub(super) mod tests {
	use std::time::Duration;

	use gpui_kit::prelude::*;
	use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
	use gpui_kit::{AnyWindowHandle, ElementId, Entity, HeadlessAppContext, px, size};
	use gs_json::json;
	use gs_services::app::agent_rules::{agent_saved_rules, save_rule_by_agent};
	use gs_services::vault::change_vault;

	use super::*;
	use crate::derive::space_dialog::SpaceCheckCard;
	use crate::frame::day_clock::tests::until;
	use crate::headless;
	use crate::kit::space_check::SpaceCheckMode;
	use crate::os::menus::CloseWindow;
	use crate::pages::Place;
	use crate::records::feed::tests::{Scratch, scratch_app};

	const DISK_FULL: &str = "The disk is full, so the note was not written.";

	pub(in crate::frame) fn open_window() -> (Scratch, Arc<gs_services::App>, HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
		let (scratch, app) = scratch_app();
		let mut cx = headless::context();
		cx.allow_parking();
		let shown = app.clone();
		let (window, frame) = headless::open(&mut cx, size(px(1440.), px(900.)), |window, cx| cx.new(|cx| Frame::new(shown, window, cx)));
		until(&mut cx, "the window to open on its first place", |cx| !frame.read(cx).opening);
		(scratch, app, cx, window, frame)
	}

	fn words(cx: &mut HeadlessAppContext, frame: &Entity<Frame>) -> Vec<String> {
		cx.update(|cx| frame.read(cx).notice_words().iter().map(ToString::to_string).collect())
	}

	/// On the Mac the app runs on with its window closed, and the teacher may be working. The next
	/// window tells it all under the names the learner gave, and shows the results of space checks
	/// again that the learner had not answered.
	#[test]
	fn what_happened_with_no_window_open_is_told_in_the_next_one() {
		let (_scratch, app, mut cx, window, frame) = open_window();
		app.stores.settings.write_settings(&json!({ "version": 4, "general": { "teacherName": "Quigley" } })).unwrap();
		let space = app.stores.spaces.create_space(&json!({ "name": "Calculus" })).unwrap()["id"].str_or_empty().to_owned();
		let refused = SpaceCheckMode::Error("Couldn't undo that.".into());
		let undone = SpaceCheckMode::Undone { title: "Undone".into(), left: None };
		cx.update(|cx| {
			frame.update(cx, |frame, cx| {
				for (run, mode) in [("ready", SpaceCheckMode::Ready), ("refused", refused.clone()), ("busy", SpaceCheckMode::Busy), ("undone", undone)] {
					let card = SpaceCheckCard { run: run.into(), space_id: format!("space-{run}").into(), lines: vec!["Added Quiz 5".into()], said: None };
					frame.push_space_check(card, cx);
					frame.corner.space_checks.last_mut().unwrap().1 = mode;
				}
				// One this window still held when it closed.
				let payload = json!({ "spaceId": "s1", "files": [{ "id": "f0", "name": "Week 0.pdf" }] });
				frame.service_notices.held.push(Event { kind: EventKind::FilesRemoved, payload });
			});
		});
		drop(frame);
		cx.update_window(window, |_, window, cx| window.dispatch_action(Box::new(CloseWindow), cx)).unwrap();
		assert!(cx.update(|cx| cx.windows().is_empty()), "the window stayed open");
		save_rule_by_agent(&app, "Keep it short", &json!({ "area": "teaching" })).unwrap();
		app.events.emit(EventKind::FilesRemoved, json!({ "spaceId": "s1", "files": [{ "id": "f1", "name": "Week 1.pdf" }] }));
		app.events.emit(EventKind::SpaceChecked, json!({ "run": "late", "spaceId": space, "lines": ["Moved Quiz 4 to Friday"] }));
		for checked in [space.as_str(), "deleted"] {
			app.events.emit(EventKind::SpaceChecked, json!({ "spaceId": checked, "failed": true }));
		}
		cx.run_until_parked();

		let shown = app.clone();
		let (_, frame) = headless::open(&mut cx, size(px(1440.), px(900.)), |window, cx| cx.new(|cx| Frame::new(shown, window, cx)));
		until(&mut cx, "the notices in the next window", |cx| !frame.read(cx).notice_words().is_empty());
		assert_eq!(
			words(&mut cx, &frame),
			[
				"Week 0.pdf is no longer in the linked folder, so it and its facts were removed.",
				"Quigley saved a rule: Keep it short",
				"Week 1.pdf is no longer in the linked folder, so it and its facts were removed.",
				"Quigley couldn't finish checking Calculus.",
			]
		);
		let kept: Vec<(String, SpaceCheckMode)> = cx.update(|cx| frame.read(cx).corner.space_checks.iter().map(|(check, mode)| (check.run.to_string(), mode.clone())).collect());
		assert_eq!(kept, [("ready".to_owned(), SpaceCheckMode::Ready), ("refused".to_owned(), refused), ("late".to_owned(), SpaceCheckMode::Ready)]);
	}

	/// Draws until the notices have come in and the dismissed ones have left.
	fn come_to_rest(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
		for _ in 0..2 {
			cx.background_executor.advance_clock(Duration::from_millis(500));
			cx.update_window(window, |_, window, cx| {
				window.render_frame(cx);
				window.render_frame(cx);
			})
			.unwrap();
		}
	}

	/// Presses the key of the only notice on screen.
	fn press_the_key(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
		come_to_rest(cx, window);
		cx.update_window(window, |_, window, cx| {
			let mut keys: Vec<ElementId> = window
				.elements()
				.into_iter()
				.filter_map(|element| match element.path().last() {
					Some(ElementId::Name(name)) if name.starts_with("ctl:notice:key-") => Some(ElementId::Name(name.clone())),
					_ => None,
				})
				.collect();
			keys.dedup();
			let [key] = keys.as_slice() else { panic!("one notice with a key was expected, found {keys:?}") };
			window.click(key.clone(), cx);
		})
		.unwrap();
	}

	fn status(state: VaultHealth, waiting: Option<(&str, &[&str])>) -> VaultStatus {
		let waiting = waiting.map(|(why, names)| VaultWaiting { why: why.to_owned(), names: names.iter().map(|name| (*name).to_owned()).collect() });
		VaultStatus { folder: None, words: "teacher".into(), obsidian: true, vaults: Vec::new(), notes: 0, capped: false, state, message: None, waiting }
	}

	#[test]
	fn a_rule_the_teacher_saved_is_named_and_undo_takes_out_that_rule() {
		let (_scratch, app, mut cx, window, frame) = open_window();
		let area = json!({ "area": "teaching" });
		save_rule_by_agent(&app, "Keep it short", &area).unwrap();
		until(&mut cx, "the notice about the rule", |cx| frame.read(cx).notice_words().iter().any(|words| words.ends_with(" saved a rule: Keep it short")));
		assert_eq!(words(&mut cx, &frame).len(), 1);
		press_the_key(&mut cx, window);
		until(&mut cx, "the rule to go", |_| agent_saved_rules(&app).unwrap().is_empty());
	}

	#[test]
	fn files_gone_from_a_linked_folder_are_told_in_one_notice() {
		let (_scratch, app, mut cx, _window, frame) = open_window();
		let gone = |names: &[&str]| {
			let files: Vec<Json> = names.iter().map(|name| json!({ "id": *name, "name": *name })).collect();
			json!({ "spaceId": "s1", "files": files })
		};
		for payload in [gone(&[]), gone(&["Week 1.pdf"]), gone(&["a.pdf", "b.pdf", "c.pdf"])] {
			app.events.emit(EventKind::FilesRemoved, payload);
		}
		until(&mut cx, "the notices about the files", |cx| frame.read(cx).notice_words().len() >= 2);
		assert_eq!(
			words(&mut cx, &frame),
			[
				"Week 1.pdf is no longer in the linked folder, so it and its facts were removed.",
				"3 files are no longer in the linked folder, so they and their facts were removed.",
			]
		);
	}

	#[test]
	fn unwritten_notes_are_told_once_until_the_names_or_the_reason_change() {
		let (_scratch, _app, mut cx, window, frame) = open_window();
		let mut told = |state: VaultHealth, waiting: Option<(&str, &[&str])>| {
			cx.update(|cx| {
				frame.update(cx, |frame, cx| {
					frame.say_unwritten(status(state, waiting), cx);
					frame.service_notices.vault_said.as_ref().map(|(_, notice)| *notice)
				})
			})
		};
		assert_eq!(told(VaultHealth::Ok, None), None);
		let first = told(VaultHealth::Ok, Some((DISK_FULL, &["Limits"])));
		assert!(first.is_some());
		assert_eq!(told(VaultHealth::Ok, Some((DISK_FULL, &["Limits"]))), first, "the same trouble is told again");
		assert_ne!(told(VaultHealth::Ok, Some((DISK_FULL, &["Limits", "Series"]))), first, "a second note is not told");
		assert_eq!(told(VaultHealth::Ok, None), None, "the notice stays after the notes were written");
		assert!(told(VaultHealth::Missing, Some(("Can't find this vault.", &["Limits"]))).is_some());
		come_to_rest(&mut cx, window);
		assert_eq!(words(&mut cx, &frame), ["Couldn't save Limits to Obsidian. Can't find this vault."]);
		press_the_key(&mut cx, window);
		assert!(cx.update(|cx| *frame.read(cx).place.shown() == Place::Settings), "the key of a missing folder does not open Settings");
	}

	#[test]
	fn try_again_writes_the_waiting_notes_now() {
		let (_scratch, app, mut cx, window, frame) = open_window();
		let folder = app.paths.home.join("Notes");
		std::fs::create_dir_all(&folder).unwrap();
		change_vault(&app, &json!({ "path": folder.to_string_lossy() })).unwrap();
		// The note's space is gone, so the write that Try again makes drops it.
		let note = json!({ "spaceId": "gone", "state": "active", "title": "Limits", "failure": DISK_FULL, "pending": { "space_id": "gone", "topic_id": "t1", "text": "A limit." } });
		app.stores
			.vault_notes
			.update(|record| {
				record.get_mut("notes").and_then(Json::as_obj_mut).unwrap().insert("t1", note);
				Ok(())
			})
			.unwrap();
		app.events.emit(EventKind::VaultNotesChanged, json!({}));
		let told = format!("Couldn't save Limits to your notes folder. {DISK_FULL}");
		until(&mut cx, "the notice about the note", |cx| frame.read(cx).notice_words().iter().any(|words| **words == *told));
		let shown = app.clone();
		let (_, next) = headless::open(&mut cx, size(px(1440.), px(900.)), |window, cx| cx.new(|cx| Frame::new(shown, window, cx)));
		until(&mut cx, "a window opened later to tell of the note", |cx| next.read(cx).notice_words().iter().any(|words| **words == *told));
		press_the_key(&mut cx, window);
		until(&mut cx, "the note to be tried again", |_| app.stores.vault_notes.read()["notes"]["t1"]["pending"].is_null());
	}
}
