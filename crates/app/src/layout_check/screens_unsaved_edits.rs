//! What is changed and unsaved in Edit space, Edit deadline and the full instructions as the app
//! quits or its window closes: it waits in its editor, and is forgotten once discarded.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, AppContext as _, Entity, HeadlessAppContext, px, size};
use gs_core::records::teaching_areas::RULES_MAX;
use gs_json::json;

use super::screens_journey::{silent_scratch_app, wait_until};
use super::{HEIGHT, close_or_quit};
use crate::derive::space_dialog::SpaceFields;
use crate::frame::Frame;
use crate::headless;
use crate::kit::ctl;
use crate::pages::Place;
use crate::records::Read;
use crate::records::settings_agent::read_prompt_segments;
use crate::view_state::{INSTRUCTIONS_EDIT_KEY, ViewStateStore, deadline_edit_key, space_edit_key};

/// A window on `app` and its own view-state file, with all three editors open and filled.
fn open_the_editors(app: &Arc<gs_services::App>, space: &str, deadline: &str) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
	let mut cx = headless::context();
	cx.allow_parking();
	let store = ViewStateStore::load(ViewStateStore::path_in(&app.paths.data));
	let (window, frame) = headless::open(&mut cx, size(px(1500.), px(HEIGHT)), |window, cx| {
		cx.new(|cx| {
			let mut frame = Frame::launch(app.clone(), store, false, None, window, cx);
			frame.open_at(Place::Deadline(deadline.to_owned().into()), cx);
			frame
		})
	});
	let page = cx.update(|cx| frame.read(cx).deadline_detail().clone());
	wait_until(&mut cx, window, "the deadline's page", |cx| cx.update(|cx| page.read(cx).detail().is_some()));
	// Closed before its space is read, Edit space loses nothing, though the read lands as it leaves.
	cx.update_window(window, |_, window, cx| {
		frame.update(cx, |frame, cx| frame.open_edit_space(space.to_owned().into(), window, cx));
		let dialog = frame.read(cx).space_dialog().cloned().expect("Edit space is open");
		dialog.update(cx, |dialog, cx| {
			dialog.request_close(window, cx);
			dialog.apply_seed(SpaceFields::from_record(&json!({ "name": "Algebra" })), HashMap::new(), window, cx);
		});
	})
	.unwrap();
	cx.update_window(window, |_, window, cx| {
		page.update(cx, |page, cx| page.open_edit(window, cx));
		frame.update(cx, |frame, cx| frame.open_edit_space(space.to_owned().into(), window, cx));
		let teaching = frame.read(cx).settings().read(cx).teaching.clone();
		teaching.update(cx, |teaching, cx| {
			teaching.segments = Read::Ready(read_prompt_segments(app));
			teaching.open_instructions(window, cx);
		});
	})
	.unwrap();
	wait_until(&mut cx, window, "Edit space to fill", |cx| cx.update(|cx| frame.read(cx).space_dialog().is_some_and(|dialog| dialog.read(cx).seeded.is_some())));
	(cx, window, frame)
}

#[test]
fn an_unsaved_edit_waits_in_its_editor_until_it_is_discarded() {
	for close in [false, true] {
		let (_scratch, app) = silent_scratch_app();
		let space = app.stores.spaces.create_space(&json!({ "name": "Algebra" })).unwrap()["id"].str_or_empty().to_owned();
		let deadline = app.stores.spaces.add_deadline(&space, &json!({ "name": "Midterm", "kind": "exam", "date": "2099-05-01" })).unwrap()["id"].str_or_empty().to_owned();

		let (mut cx, window, frame) = open_the_editors(&app, &space, &deadline);
		let part = cx
			.update_window(window, |_, window, cx| {
				let dialog = frame.read(cx).space_dialog().cloned().expect("Edit space is open");
				dialog.update(cx, |dialog, cx| {
					dialog.name_input.update(cx, |input, cx| input.set_value("Linear Algebra", window, cx));
					dialog.rule_input.update(cx, |input, cx| input.set_value("Draw it fir", window, cx));
				});
				let dialog = frame.read(cx).deadline_detail().read(cx).dialog.clone().expect("Edit deadline is open");
				dialog.update(cx, |dialog, cx| {
					dialog.toggle_done(cx);
					dialog.name_input.update(cx, |input, cx| input.focus(window, cx));
				});
				window.press("secondary-a", cx);
				window.input("Midterm 1", cx);
				let teaching = frame.read(cx).settings().read(cx).teaching.clone();
				teaching.update(cx, |teaching, cx| {
					let second = teaching.segments.ready().and_then(|segs| segs.iter().map(|seg| &seg.path).find(|path| **path != teaching.active_part)).cloned().expect("a second text");
					teaching.switch_part(second.clone(), window, cx);
					teaching.instructions_input.update(cx, |input, cx| input.set_value("Ask me first.", window, cx));
					second
				})
			})
			.unwrap();
		cx.run_until_parked();
		close_or_quit(&mut cx, window, close);
		drop((frame, cx));
		let saved = app.stores.spaces.get_space(&space).unwrap();
		assert_eq!(saved["name"].as_str(), Some("Algebra"), "the unsaved name was saved (window closed: {close})");
		// Saved since by the teacher: the kept edit does not undo it, and its rule has no room.
		let rules: Vec<String> = (1..=RULES_MAX).map(|n| format!("Rule {n}")).collect();
		gs_services::spaces::update_space(&app, &space, &json!({ "description": "For the final", "addRules": rules })).unwrap();

		let kept = || {
			let file = ViewStateStore::load(ViewStateStore::path_in(&app.paths.data));
			[space_edit_key(&space), deadline_edit_key(&space, &deadline), INSTRUCTIONS_EDIT_KEY.to_owned()].map(|key| file.state().kept(&key).is_some())
		};

		let (mut cx, window, frame) = open_the_editors(&app, &space, &deadline);
		assert_eq!(kept(), [true; 3], "a crash with the editors open again would lose the edits (window closed: {close})");
		cx.update_window(window, |_, window, cx| {
			let dialog = frame.read(cx).space_dialog().cloned().expect("Edit space is open");
			let (fields, rule) = (dialog.read(cx).current_fields(cx), dialog.read(cx).rule_input.read(cx).value());
			assert_eq!((fields.name.as_str(), fields.description.as_str(), rule.as_ref()), ("Linear Algebra", "For the final", "Draw it fir"), "Edit space (window closed: {close})");
			assert_eq!(fields.rules, rules);
			assert!(window.try_find(ctl("space-dialog", "rule-add")).is_some(), "a full list hides the rule left half-typed");
			dialog.update(cx, |dialog, cx| {
				assert!(!dialog.commit_rule(window, cx), "a full list took one more rule");
				assert_eq!((dialog.rule_input.read(cx).value().as_ref(), dialog.error.is_some()), ("Draw it fir", true), "a rule with no room was dropped without a word");
				dialog.remove_rule("Rule 1", cx);
				assert!(dialog.error.is_none() && dialog.commit_rule(window, cx), "a rule with room made for it is still refused");
			});
			dialog.update(cx, |dialog, cx| dialog.close_now(window, cx));

			let dialog = frame.read(cx).deadline_detail().read(cx).dialog.clone().expect("Edit deadline is open");
			let shown = dialog.read(cx).name_input.read(cx).value();
			assert_eq!((shown.as_ref(), dialog.read(cx).draft.done, dialog.read(cx).unsaved()), ("Midterm 1", true, true), "Edit deadline (window closed: {close})");
			dialog.update(cx, |dialog, cx| dialog.force_close(window, cx));

			let teaching = frame.read(cx).settings().read(cx).teaching.clone();
			teaching.update(cx, |teaching, cx| {
				let text = teaching.instructions_input.read(cx).value();
				assert_eq!((teaching.active_part.as_str(), text.as_ref()), (part.as_str(), "Ask me first."), "the full instructions (window closed: {close})");
				teaching.close_instructions_now(cx);
			});
		})
		.unwrap();
		cx.run_until_parked();
		assert_eq!(kept(), [false; 3], "an edit just discarded would come back after a crash (window closed: {close})");
		cx.update(|cx| {
			frame.update(cx, |frame, _| {
				frame.keep(space_edit_key(&space), Some(json!({})));
				frame.keep(deadline_edit_key(&space, &deadline), Some(json!({})));
				frame.drop_space_views(&space);
			});
		});
		assert_eq!(kept(), [false; 3], "a removed space left its unsaved edits behind (window closed: {close})");
		close_or_quit(&mut cx, window, close);
		assert_eq!(kept(), [false; 3], "a discarded edit came back (window closed: {close})");
	}
}
