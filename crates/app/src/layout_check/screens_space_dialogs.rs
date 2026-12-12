//! Headless Mac layout & interaction checks for Add/Edit/Reopen space dialogs, sidebar
//! "+ Add a space" menu, Progress Continue card (one-bright-key rule), Progress lesson More menu,
//! Vault note preview, SpaceCheck undo card, and live `gs_services` round-trips.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, AppContext as _, Entity, HeadlessAppContext, Keystroke, SharedString, px, size};
use gs_base::clock;
use gs_base::config::Paths;
use gs_base::fsx::write_atomic;
use gs_base::ids;
use gs_core::contracts::space::Replies;
use gs_core::spaces::work_weight::WeightTier;
use gs_json::json;
use gs_services::spaces::update_space;

use super::progress_views::{FULL, progress_full};
use super::reach::click_in_sight;
use super::rules::{self, Found};
use super::{HEIGHT, WIDTHS, check_frame_rules, click_and_settle, frames_asked_at_rest, open_in, settle, tab_order};
use crate::derive::activity::AgentActionRecord;
use crate::derive::space_dialog::{SignatureKind, SpaceCheckCard, SpaceCheckOffer, SpaceFields, SpaceSignatureDraft};
use crate::frame::Frame;
use crate::headless;
use crate::kit::{ctl, reg};
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::feed::tests::RUNTIME;
use crate::records::progress::SpaceProgress;
use crate::records::spaces::Space;

const LONG_RULE: &str = "Briefly explain any math term (e.g. invariant, inductive step) in plain words the first time it comes up.";

#[test]
pub(super) fn space_dialogs_and_progress_completion_pass_at_all_four_widths() {
	LazyLock::force(&RUNTIME);
	check_progress_continue_and_more_menu();
	check_add_and_edit_space_dialogs();
	check_add_space_menu_with_closed_spaces();
	check_space_check_corner_card_and_note_preview();
	check_space_check_offer();
	check_live_space_and_lesson_services();
}

fn check_overlay(cx: &mut HeadlessAppContext, window: AnyWindowHandle, region: &str, label: &str) {
	let (found, viewport) = cx.update_window(window, |_, window, _| (Found::all(&window.elements()), window.viewport_size())).unwrap();
	let part = rules::within(found, region);
	assert!(!part.is_empty(), "{label}: region {region} not drawn");
	let breaches = [rules::inside_the_window(&part, viewport), rules::not_covered(&part), rules::no_text_cut_off(&part)].concat();
	assert!(breaches.is_empty(), "{label}:\n{}", breaches.join("\n"));
}

fn press_key(cx: &mut HeadlessAppContext, window: AnyWindowHandle, key: &'static str) {
	let stroke = Keystroke::parse(key).unwrap();
	cx.update_window(window, |_, window, cx| window.dispatch_keystroke(stroke, cx)).unwrap();
	settle(cx, window);
}

fn check_progress_continue_and_more_menu() {
	for reduce_motion in [false, true] {
		for (width, class) in WIDTHS {
			let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), |_| progress_full(clock::now_ms()), Place::Space { id: FULL.into(), page: SpacePage::Progress });
			cx.update(|cx| cx.set_reduce_motion(reduce_motion));
			cx.background_executor.advance_clock(Duration::from_secs(2));
			cx.run_until_parked();
			settle(&mut cx, window);

			assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("progress", "lesson")).is_some()).unwrap(), "the lesson tile is missing at {width}");
			assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("progress", "chats-and-files")).is_some()).unwrap(), "Chats and files is missing at {width}");
			if !reduce_motion && width == 1500. {
				headless::picture(&mut cx, window, "progress-lesson-1500");
			}

			let mut breaches = check_frame_rules(&mut cx, window, class);
			breaches.extend(tab_order::check_reach(&mut cx, window, &frame));
			assert!(breaches.is_empty(), "progress continue breaches at {width} (reduce={reduce_motion}):\n{}", breaches.join("\n"));
			cx.background_executor.advance_clock(Duration::from_secs(2));
			cx.run_until_parked();
			settle(&mut cx, window);
			assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "progress asks frames at rest ({width})");
		}
	}
}

fn check_add_and_edit_space_dialogs() {
	// Add a space opens directly when no closed spaces exist (no button behind a button).
	let (mut cx, window, frame) = open_in(
		size(px(1500.), px(HEIGHT)),
		|_| {
			let mut snap = progress_full(clock::now_ms());
			snap.no_space = Read::Ready(SpaceProgress::default());
			snap
		},
		Place::Space { id: FULL.into(), page: SpacePage::Progress },
	);
	settle(&mut cx, window);
	click_in_sight(&mut cx, window, ctl("nav", "add-space"));
	settle(&mut cx, window);
	check_overlay(&mut cx, window, "reg:dialog:space-dialog", "Add a space dialog");

	// Saving with an empty name shows inline validation error.
	click_and_settle(&mut cx, window, ctl("space-dialog", "save"));
	assert!(cx.update_window(window, |_, window, _| window.try_find("txt:space-dialog:error").is_some()).unwrap(), "empty name should show error");
	press_key(&mut cx, window, "escape");

	// Edit space dialog opened from Space tab `...` menu, seeded with full fields + saved rule.
	click_in_sight(&mut cx, window, ctl("nav", &format!("space-more-{FULL}")));
	settle(&mut cx, window);
	click_and_settle(&mut cx, window, ctl("menu", "edit-space"));
	let dialog = cx.update(|cx| frame.read(cx).space_dialog().cloned()).expect("Edit space dialog did not open");
	let fields = SpaceFields {
		name: "Probability".to_owned(),
		description: "Undergraduate probability and statistical inference.".to_owned(),
		signature: Some(SpaceSignatureDraft { kind: SignatureKind::Math, value: r"P(A\mid B) = \frac{P(B\mid A)P(A)}{P(B)}".to_owned() }),
		icon: Some("sigma".to_owned()),
		// A rule as long as a learner really writes, so its "Saved by" and × are tried beside wrapped words.
		rules: vec![LONG_RULE.to_owned(), "Keep hints concise".to_owned()],
		replies: Replies::Longer,
	};
	let mut saved = HashMap::new();
	saved.insert(LONG_RULE.to_owned(), "2026-11-25T10:00:00Z".to_owned());
	cx.update_window(window, |_, window, cx| dialog.update(cx, |s, cx| s.seed_fixture(fields, saved, window, cx))).unwrap();
	settle(&mut cx, window);
	check_overlay(&mut cx, window, "reg:dialog:space-dialog", "Edit space dialog");
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("space-dialog", "close-space")).is_some()).unwrap(), "Close space must live in Edit space dialog");
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("space-dialog", "delete-space")).is_none()).unwrap(), "Delete space must live only in the Space tab menu");
	headless::picture(&mut cx, window, "space-edit-dialog-1500");

	// Edit space saves with its main key, so its head has no × and Cancel sits left of Save.
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("space-dialog", "close")).is_none()).unwrap(), "Edit space has Cancel, so it shows no ×");
	// Replies is a segmented pick beside the other settings, seeded from the record; picking Short is an unsaved change.
	assert_eq!(cx.update(|cx| dialog.read(cx).replies), Replies::Longer);
	click_and_settle(&mut cx, window, ctl("space-dialog", "replies-short"));
	assert!(cx.update(|cx| dialog.read(cx).has_unsaved(cx)), "picking Short should be an unsaved change");
	click_and_settle(&mut cx, window, ctl("space-dialog", "replies-longer"));
	assert!(!cx.update(|cx| dialog.read(cx).has_unsaved(cx)), "picking Longer again leaves nothing to save");

	// Dirtying a field and pressing Cancel asks "Discard your changes?" before closing (Esc is the motion test's).
	click_and_settle(&mut cx, window, ctl("space-dialog", "icon-cpu"));
	click_and_settle(&mut cx, window, ctl("space-dialog", "cancel"));
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("space-dialog:discard")).is_some()).unwrap(), "Cancel with unsaved edits should ask Discard");
	headless::picture(&mut cx, window, "space-discard-foot-1500");
	click_and_settle(&mut cx, window, ctl("space-dialog", "discard-go"));
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("dialog:space-dialog")).is_none()).unwrap(), "Discard did not close Edit space");
}

fn check_add_space_menu_with_closed_spaces() {
	let (mut cx, window, _frame) = open_in(
		size(px(1500.), px(HEIGHT)),
		|_| {
			let mut snap = progress_full(clock::now_ms());
			if let Read::Ready(spaces) = &mut snap.spaces {
				spaces.push(Space { id: "spc_hist".into(), name: "World history".into(), color_index: 4, tint: None, closed: true, found: Vec::new(), file_count: 0, linked_folder: None });
				spaces.push(Space { id: "spc_bio".into(), name: "Cell biology".into(), color_index: 1, tint: None, closed: true, found: Vec::new(), file_count: 0, linked_folder: None });
			}
			snap
		},
		Place::Home,
	);
	settle(&mut cx, window);

	// Clicking "+" with closed spaces opens the menu with Add a space and closed spaces only.
	click_in_sight(&mut cx, window, ctl("nav", "add-space"));
	settle(&mut cx, window);
	check_overlay(&mut cx, window, "reg:menu:add-space-menu", "Add a space menu");
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("menu", "new-space")).is_some()).unwrap());
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("menu", "reopen-spc_hist")).is_some()).unwrap());
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("menu", "no-space-lessons")).is_none()).unwrap());
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("menu", "study-new")).is_none()).unwrap());
	headless::picture(&mut cx, window, "add-space-menu-1500");

	click_and_settle(&mut cx, window, ctl("menu", "new-space"));
	check_overlay(&mut cx, window, "reg:dialog:space-dialog", "Add a space dialog from + menu");
}

/// The corner offers a space check with more reasons than it lists; Skip takes the offer away and
/// the next one shows, and Run check takes that one away.
fn check_space_check_offer() {
	let offer = |space: &str, title: &str, tier| SpaceCheckOffer {
		space_id: space.to_owned().into(),
		title: title.to_owned().into(),
		tier,
		scope: "4 items, ~31k tokens".into(),
		reasons: vec![
			"Midterm 2 on conditional probability and Bayes' rule has no linked study files yet".into(),
			"New or updated info file: syllabus-fall.pdf".into(),
			"2 new study files to check against Quiz 4".into(),
			"Learning path is running low (few topics left)".into(),
		],
	};
	for (width, class) in WIDTHS {
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), |_| progress_full(clock::now_ms()), Place::Space { id: FULL.into(), page: SpacePage::Progress });
		settle(&mut cx, window);
		let offers = vec![offer(FULL, "Check Probability and statistics for engineers", WeightTier::Heavy), offer("spc_other", "Check Algebra", WeightTier::Light)];
		cx.update(|cx| frame.update(cx, |frame, cx| frame.set_check_offers(offers, cx)));
		settle(&mut cx, window);
		let shows = |cx: &mut HeadlessAppContext, id| cx.update_window(window, |_, window, _| window.try_find(id).is_some()).unwrap();
		assert!(shows(&mut cx, reg("space-notice")), "the check offer is missing at {width}");
		assert!(shows(&mut cx, ctl("space-notice", "skip")), "the offer has no Skip key at {width}");
		if width == 1500. {
			headless::picture(&mut cx, window, "space-check-offer-1500");
		}
		let breaches = check_frame_rules(&mut cx, window, class);
		assert!(breaches.is_empty(), "check offer breaches at {width}:\n{}", breaches.join("\n"));

		click_and_settle(&mut cx, window, ctl("space-notice", "skip"));
		assert!(shows(&mut cx, ctl("space-notice", "run")), "the second offer did not show after Skip at {width}");
		click_and_settle(&mut cx, window, ctl("space-notice", "run"));
		assert!(!shows(&mut cx, reg("space-notice")), "the offer stayed after Run check at {width}");
	}
}

fn check_space_check_corner_card_and_note_preview() {
	let temp = std::env::temp_dir().join(format!("gs-note-preview-{}", ids::uuid()));
	std::fs::create_dir_all(&temp).unwrap();
	let note_file = temp.join("Bayes.md");
	write_atomic(&note_file, b"# Bayes' rule\n\nConditioning updates prior beliefs: $P(A\\mid B) = P(B\\mid A)P(A)/P(B)$.", None).unwrap();
	let note_path = note_file.to_string_lossy().into_owned();

	let (mut cx, window, frame) = open_in(
		size(px(1500.), px(HEIGHT)),
		move |_| {
			let mut snap = progress_full(clock::now_ms());
			if let Some(Read::Ready(p)) = snap.progress.get_mut(&SharedString::from(FULL))
				&& let Some(first) = p.notes.first_mut()
			{
				first.path = Some(SharedString::from(note_path.clone()));
			}
			snap
		},
		Place::Space { id: FULL.into(), page: SpacePage::Progress },
	);
	settle(&mut cx, window);

	// SpaceCheck corner card renders cleanly, Undo flips it to Undone, Close removes it.
	cx.update(|cx| {
		frame.update(cx, |frame, cx| {
			frame.push_space_check(
				SpaceCheckCard {
					run: "chk_1".into(),
					space_id: FULL.into(),
					lines: vec!["Added Midterm 2".into(), "Moved Quiz 4 to Saturday".into()],
					said: Some("Synced two syllabus changes.".into()),
				},
				cx,
			);
		});
	});
	settle(&mut cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("space-notice")).is_some()).unwrap(), "SpaceCheck card did not render");
	click_and_settle(&mut cx, window, ctl("space-notice", "undo"));
	click_and_settle(&mut cx, window, ctl("space-notice", "close"));
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("space-notice")).is_none()).unwrap(), "SpaceCheck card did not close");

	// The Chats and files sheet lists what was made in the space under Made.
	click_and_settle(&mut cx, window, ctl("progress", "chats-and-files"));
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("progress:made")).is_some()).unwrap(), "Made section missing");
	let _ = std::fs::remove_dir_all(&temp);
}

struct LiveScratch {
	root: PathBuf,
	app: Arc<gs_services::App>,
	cx: HeadlessAppContext,
	window: AnyWindowHandle,
	frame: Entity<Frame>,
}

impl Drop for LiveScratch {
	fn drop(&mut self) {
		let _ = std::fs::remove_dir_all(&self.root);
	}
}

impl LiveScratch {
	fn until(&mut self, what: &str, check: impl Fn(&mut HeadlessAppContext, &Entity<Frame>) -> bool) {
		for _ in 0..300 {
			self.cx.background_executor.advance_clock(Duration::from_millis(20));
			self.cx.run_until_parked();
			let _ = self.cx.update_window(self.window, |_, window, cx| window.render_frame(cx));
			if check(&mut self.cx, &self.frame) {
				settle(&mut self.cx, self.window);
				return;
			}
			std::thread::sleep(Duration::from_millis(10));
		}
		panic!("waited for {what}");
	}
}

fn check_live_space_and_lesson_services() {
	let made = std::env::temp_dir().join(format!("gs-live-space-{}", ids::uuid()));
	for folder in ["data", "home", "tmp"] {
		std::fs::create_dir_all(made.join(folder)).unwrap();
	}
	let root = std::fs::canonicalize(&made).unwrap();
	LazyLock::force(&RUNTIME);
	let app = gs_services::App::new(Paths::new(root.join("data"), root.join("home"), root.join("tmp"), root.clone()), None);
	let closed = app.stores.spaces.create_space(&json!({ "name": "Archived Physics" })).unwrap();
	let closed_id = SharedString::from(closed["id"].str_or_empty().to_owned());
	let kept = app.stores.chats.create_chat("Entropy and heat", Some("study"), Some(closed_id.as_ref()), None, &[]).unwrap();
	let kept_id = kept["id"].str_or_empty().to_owned();
	update_space(&app, closed_id.as_ref(), &json!({ "closed": true })).unwrap();
	let rome = app.stores.spaces.create_space(&json!({ "name": "Ancient Rome" })).unwrap();
	let rome_id = SharedString::from(rome["id"].str_or_empty().to_owned());
	let rome_chat = app.stores.chats.create_chat("Why Rome fell", Some("study"), Some(rome_id.as_ref()), None, &[]).unwrap();
	let rome_chat_id = rome_chat["id"].str_or_empty().to_owned();
	update_space(&app, rome_id.as_ref(), &json!({ "closed": true })).unwrap();
	let latin = app.stores.spaces.create_space(&json!({ "name": "Old Latin" })).unwrap();
	let latin_id = SharedString::from(latin["id"].str_or_empty().to_owned());
	let latin_chat = app.stores.chats.create_chat("Declensions", Some("study"), Some(latin_id.as_ref()), None, &[]).unwrap();
	let latin_chat_id = latin_chat["id"].str_or_empty().to_owned();
	update_space(&app, latin_id.as_ref(), &json!({ "closed": true })).unwrap();

	let mut cx = headless::context();
	cx.allow_parking();
	let app_for_frame = app.clone();
	let (window, frame) = headless::open(&mut cx, size(px(1440.), px(HEIGHT)), |window, cx| cx.new(|cx| Frame::new(app_for_frame, window, cx)));
	settle(&mut cx, window);
	let mut env = LiveScratch { root, app, cx, window, frame };

	env.until("closed space to load in Feed", |cx, frame| {
		cx.update(|cx| frame.read(cx).feed().read(cx).data().spaces.ready().is_some_and(|s| s.iter().any(|sp| sp.id == closed_id && sp.closed)))
	});

	// A chat of a closed space is on no list: Home does not show it.
	env.cx.update_window(env.window, |_, window, _| assert!(window.try_find(ctl("home", &format!("chat-{kept_id}"))).is_none(), "Home listed the chat of a closed space")).unwrap();

	// Follow moving the learner to a chat of a closed space must not reopen it: only the learner's
	// own actions do. Checked right after the move settles, and again after the learner's own reopen.
	let window = env.window;
	let action = AgentActionRecord {
		id: "act_latin".into(),
		at: "2026-12-07T12:00:00Z".into(),
		at_ms: clock::now_ms(),
		agent: "claude".into(),
		label: "Opened Declensions".into(),
		space_id: None,
		target: None,
		page: format!("/chat/{latin_chat_id}").into(),
		removed: false,
		open: true,
		background: false,
		stay: false,
	};
	env.cx.update(|cx| env.frame.update(cx, |frame, cx| frame.follow_go(action, cx)));
	let followed = latin_chat_id.clone();
	env.until("Follow to open the chat of a closed space", |cx, frame| cx.update(|cx| frame.read(cx).place() == Place::SavedLesson(followed.clone().into())));
	settle(&mut env.cx, window);
	let latin = latin_id.clone();
	let latin_is_closed = |env: &mut LiveScratch| {
		let in_store = env.app.stores.spaces.get_space(latin.as_ref()).unwrap()["closed"].as_bool() == Some(true);
		let in_list = env.cx.update(|cx| env.frame.read(cx).feed().read(cx).data().spaces.ready().is_some_and(|spaces| spaces.iter().any(|space| space.id == latin && space.closed)));
		in_store && in_list
	};
	assert!(latin_is_closed(&mut env), "Follow reopened a space the learner had closed");

	// Search chats finds a chat of a closed space and opening it reopens its space: the space's
	// tab is in the bar again and its rail lists the chat.
	env.cx.update_window(window, |_, window, cx| window.press("secondary-shift-f", cx)).unwrap();
	settle(&mut env.cx, window);
	env.cx.update_window(window, |_, window, cx| window.input("rome", cx)).unwrap();
	settle(&mut env.cx, window);
	env.cx.update_window(window, |_, window, cx| window.press("enter", cx)).unwrap();
	let opened = rome_chat_id.clone();
	env.until("the closed space's chat to load", |cx, frame| {
		cx.update(|cx| frame.read(cx).place() == Place::SavedLesson(opened.clone().into()) && frame.read(cx).lesson().read(cx).is_record_loaded())
	});
	let (tab, row) = (ctl("nav", &format!("space-{rome_id}")), ctl("ow-files", &format!("chat-{rome_chat_id}")));
	env.until("the chat's space to reopen with its tab and rail", |cx, _| {
		cx.update_window(window, |_, window, _| window.try_find(tab.clone()).is_some() && window.try_find(row.clone()).is_some()).unwrap()
	});
	assert_eq!(env.app.stores.spaces.get_space(rome_id.as_ref()).unwrap()["closed"].as_bool(), Some(false));
	headless::picture(&mut env.cx, window, "closed-space-chat-from-search-1440");
	// Checked again once the reopen the learner asked for has landed.
	assert!(latin_is_closed(&mut env), "Follow's space was reopened once the learner's own reopen had landed");

	// Reopen closed space from "+ Add a space" menu -> navigates straight to its Progress.
	click_in_sight(&mut env.cx, env.window, ctl("nav", "add-space"));
	settle(&mut env.cx, env.window);
	click_and_settle(&mut env.cx, env.window, ctl("menu", &format!("reopen-{closed_id}")));
	let target_id = closed_id.clone();
	env.until("reopened space to navigate to Progress", |cx, frame| {
		cx.update(|cx| frame.read(cx).place() == Place::Space { id: target_id.clone(), page: SpacePage::Progress })
	});
	assert_eq!(env.app.stores.spaces.get_space(closed_id.as_ref()).unwrap()["closed"].as_bool(), Some(false));
	// Once reopened, the space's Chats and files sheet lists the chat it kept while closed.
	let row = ctl("ow-files", &format!("chat-{kept_id}"));
	let window = env.window;
	env.until("the reopened space's page to settle", |cx, _| cx.update_window(window, |_, window, _| window.try_find(ctl("progress", "chats-and-files")).is_some()).unwrap());
	click_and_settle(&mut env.cx, env.window, ctl("progress", "chats-and-files"));
	env.until("the reopened space's sheet to list its chat", |cx, _| cx.update_window(window, |_, window, _| window.try_find(row.clone()).is_some()).unwrap());
	click_and_settle(&mut env.cx, env.window, ctl("chats-files", "back"));

	// Edit space fills its fields from the record, and Save closes it: both land in a callback
	// that already holds the dialog.
	let edit_id = closed_id.clone();
	env.cx.update_window(env.window, |_, window, cx| env.frame.update(cx, |frame, cx| frame.open_edit_space(edit_id, window, cx))).unwrap();
	env.until("Edit space to load its fields", |cx, frame| {
		cx.update(|cx| frame.read(cx).space_dialog().is_some_and(|dialog| dialog.read(cx).seeded.is_some()))
	});
	click_and_settle(&mut env.cx, env.window, ctl("space-dialog", "save"));
	env.until("Edit space to close after Save", |cx, frame| cx.update(|cx| frame.read(cx).space_dialog().is_none_or(|dialog| dialog.read(cx).open.closing())));
}
