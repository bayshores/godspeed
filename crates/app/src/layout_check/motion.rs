//! Motion gate: every move kind in `look::moves::Moves` is driven through its start, middle and
//! end, breaking no layout rule at any point, and asking for no frames once it rests.
//!
//! `every_move_kind_in_moves_is_named` destructures `Moves` with no `..`, so adding a new move
//! kind to `look/moves.rs` fails to compile until its start, middle and end are checked here.

use std::time::Duration;

use gpui_kit::prelude::*;
use gpui_kit::test::{TestEventExt as _, TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Context, ElementId, HeadlessAppContext, MouseButton, Pixels, Render, SharedString, Size, TestSupportExt as _, Window, div, point, px, size};
use gs_base::clock;

use super::lesson_fixture::{CHAT_ID, REPLY_STREAM, choice_right};
use super::lesson_views::{QUIET, load_arrival, play_for};
use super::progress_views::{FULL, progress_full};
use super::reach::click_in_sight;
use super::rules::{self, Found};
use super::screens_one_window::{SPAN, one_window_snapshot};
use super::screens_bar_lines::narrows_to_two_lines_at;
use super::screens_tab_row::{resize, resize_now};
use super::{check_sheet, frames_asked_at_rest, open, press_from_keys, settle, views};
use crate::derive::bar_lines::DEAD_BAND;
use crate::derive::lesson::Verdict;
use crate::headless;
use crate::kit::placeholder::{block, part};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg, teacher_sheet};
use crate::look::ActiveLook as _;
use crate::look::moves::Moves;
use crate::pages::lesson::Waits;
use crate::pages::lesson_next::NextKey;
use crate::pages::{Place, SpacePage};
use crate::records::Read;

pub(super) fn draw(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
}

fn step_draw(cx: &mut HeadlessAppContext, window: AnyWindowHandle, ms: u64) {
	cx.background_executor.advance_clock(Duration::from_millis(ms));
	cx.run_until_parked();
	draw(cx, window);
}

fn click(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) {
	cx.update_window(window, |_, window, cx| window.click(id, cx)).unwrap();
}

fn press_key(cx: &mut HeadlessAppContext, window: AnyWindowHandle, key: &str) {
	cx.update_window(window, |_, window, cx| window.press(key, cx)).unwrap();
}

/// Rules 1, 2, 3, 8 and hollow boxes, read from one frame's elements: what holds on every frame of
/// a move, its middle too.
pub(super) fn drawn_breaches(found: &[Found], viewport: Size<Pixels>) -> Vec<String> {
	[rules::inside_the_window(found, viewport), rules::not_covered(found), rules::no_text_cut_off(found), rules::choice_tiles_level(found), rules::hollow_boxes(found)].concat()
}

/// Checks rules 1, 2, 3, 8 and hollow boxes on the current frame.
fn check_drawn(cx: &mut HeadlessAppContext, window: AnyWindowHandle, label: &str) {
	let (found, viewport) = cx.update_window(window, |_, window, _| (Found::all(&window.elements()), window.viewport_size())).unwrap();
	let breaches = drawn_breaches(&found, viewport);
	assert!(breaches.is_empty(), "{label}:\n{}", breaches.join("\n"));
}

/// Checks an overlay that covers the page on purpose (the narrow sidebar, a dialog or a tip).
fn check_overlay(cx: &mut HeadlessAppContext, window: AnyWindowHandle, region: Option<&str>, label: &str) {
	let (found, viewport) = cx.update_window(window, |_, window, _| (Found::all(&window.elements()), window.viewport_size())).unwrap();
	let scope = match region {
		Some(name) => {
			let part = rules::within(found, name);
			assert!(!part.is_empty(), "{label}: region {name} not drawn");
			part
		}
		None => found,
	};
	let mut breaches = [rules::inside_the_window(&scope, viewport), rules::no_text_cut_off(&scope), rules::hollow_boxes(&scope)].concat();
	if region.is_some() {
		breaches.extend(rules::not_covered(&scope));
	}
	assert!(breaches.is_empty(), "{label}:\n{}", breaches.join("\n"));
}

/// Draws start (0 ms), middle (`half_ms`) and end (`end_ms`), checking `check` at each stage and
/// verifying zero frames asked at rest.
pub(super) fn check_stages(cx: &mut HeadlessAppContext, window: AnyWindowHandle, half_ms: u64, end_ms: u64, name: &str, check: impl Fn(&mut HeadlessAppContext, AnyWindowHandle, &str)) {
	draw(cx, window);
	check(cx, window, &format!("{name} (start)"));
	step_draw(cx, window, half_ms);
	check(cx, window, &format!("{name} (middle)"));
	step_draw(cx, window, end_ms.saturating_sub(half_ms));
	settle(cx, window);
	check(cx, window, &format!("{name} (end)"));
	let asked = frames_asked_at_rest(cx, window);
	assert_eq!(asked, 0, "{name} at rest still asked for {asked} frames");
}

/// Exhaustively names every field of `look::moves::Moves` with no `..`, so adding a new move kind
/// does not compile until a test in this file exercises its start, middle and end.
fn every_move_kind_in_moves_is_named(moves: &Moves) -> usize {
	let Moves {
		hover, press, page, next, placeholder, fill, column_open, meter, done, glide, focus, arrive,
		rise, turn, lesson, pop, dialog, column_close, tint, backdrop, bar_lines,
	} = moves;
	[
		hover.enter.length, hover.leave.length, press.down.length, page.enter.length, next.enter.length,
		placeholder.reveal.length, fill.length, column_open.length,
		meter.first.length, done.check.length, glide.length, focus.length, arrive.length, rise.enter.length,
		turn.length, lesson.wait.length, pop.enter.length, dialog.enter.length, column_close.length, tint.length,
		backdrop.length, bar_lines.length,
	]
	.len()
}

/// Covers `hover`, `press` and `focus` on a space's page, on its own open tab.
#[test]
fn hover_press_and_focus_break_no_rule_and_rest_quietly() {
	let (mut cx, window, frame) = open(1100., |_| views::with_data(clock::now_ms()), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	assert_eq!(cx.update(|cx| every_move_kind_in_moves_is_named(&cx.look().moves)), 22);
	settle(&mut cx, window);
	let center = cx.update_window(window, |_, window, _| window.find(ctl("nav", "space-spc_prob")).bounds().center()).unwrap();
	cx.update_window(window, |_, window, cx| window.pointer_move(center, None, cx)).unwrap();
	check_stages(&mut cx, window, 40, 200, "hover enter", check_drawn);
	cx.update_window(window, |_, window, cx| window.pointer_move(point(px(1.), px(1.)), None, cx)).unwrap();
	check_stages(&mut cx, window, 60, 200, "hover leave", check_drawn);
	cx.update_window(window, |_, window, cx| window.pointer_down(center, MouseButton::Left, cx)).unwrap();
	check_stages(&mut cx, window, 30, 120, "press down", check_drawn);
	cx.update_window(window, |_, window, cx| window.pointer_up(center, MouseButton::Left, cx)).unwrap();
	check_stages(&mut cx, window, 100, 500, "press back", check_drawn);
	cx.update_window(window, |_, window, cx| frame.update(cx, |frame, cx| frame.take_keys(window, cx))).unwrap();
	press_key(&mut cx, window, "tab");
	check_stages(&mut cx, window, 60, 200, "focus ring", check_drawn);
}

/// Covers `tint`: the window's tint glides from one space's color to another's through a middle of
/// its own, and the words follow it; under Reduce Motion it is a 0.1 s fade.
#[test]
fn the_tint_glides_between_spaces_and_fades_under_reduced_motion() {
	for reduced in [false, true] {
		// A chat in no space has the tint of no space.
		let (mut cx, window, frame) = open(1100., |_| views::with_data(clock::now_ms()), Place::SavedLesson("chat_loose".into()));
		cx.update(|cx| cx.set_reduce_motion(reduced));
		settle(&mut cx, window);
		let from = cx.update(|cx| cx.look().tokens.tint);
		assert_eq!(from, crate::look::tint::space_color(None));
		cx.update(|cx| frame.update(cx, |frame, cx| frame.go(Place::Space { id: "spc_span".into(), page: SpacePage::Progress }, cx)));
		cx.run_until_parked();
		draw(&mut cx, window);
		// Spanish is stored as color 6.
		let target = crate::look::tint::space_color(Some(5));
		assert_ne!(from, target, "the fixture's space must have its own color");
		step_draw(&mut cx, window, if reduced { 50 } else { 300 });
		let middle = cx.update(|cx| cx.look().tokens.tint);
		assert!(middle != from && middle != target, "reduced {reduced}: the tint is between the two colors in the middle");
		check_stages(&mut cx, window, 150, 700, "tint glide", check_drawn);
		let (end, words) = cx.update(|cx| (cx.look().tokens.tint, cx.look().tokens.text.max));
		assert_eq!(end, target);
		assert_eq!(words, crate::look::tint::words(target), "the words take the space's color");
		cx.update(|cx| {
			let kit = gpui_kit::component::Theme::global(cx);
			assert_eq!(kit.foreground, cx.look().tokens.text.one, "the Kit's words follow the tint");
			let bars = gpui_kit::base::Theme::global(cx).scrollbar.mode();
			assert!(matches!(bars, gpui_kit::base::ScrollbarMode::Always), "the scroll bars stay the app's, always shown");
		});
	}
}

/// Covers `backdrop`: a change to another kind of background fades from the old one, a new value
/// of the same kind is there at once, and under Reduce Motion the fade is a 0.1 s one.
#[test]
fn the_background_fades_to_another_kind_and_follows_a_drag_at_once() {
	use crate::look::ground::Backdrop;
	use crate::records::settings_page::{AppearanceSettingsRecord, Background};

	for reduced in [false, true] {
		let (mut cx, window, frame) = open(1100., |_| views::with_data(clock::now_ms()), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
		cx.update(|cx| cx.set_reduce_motion(reduced));
		settle(&mut cx, window);
		let leaving = |cx: &mut HeadlessAppContext| cx.update(|cx| cx.look().leaving.as_ref().map(|leaving| leaving.backdrop.clone()));
		assert!(leaving(&mut cx).is_none(), "the window's first background is simply there");
		let show = |cx: &mut HeadlessAppContext, record: AppearanceSettingsRecord| cx.update(|cx| frame.update(cx, |frame, cx| frame.apply_appearance(record, cx)));

		show(&mut cx, AppearanceSettingsRecord::default().showing(Background::Color(0x1d2a3f)));
		draw(&mut cx, window);
		assert!(matches!(leaving(&mut cx), Some(Backdrop::Fog(_))), "reduced {reduced}: the fog fades out over the plain color");
		step_draw(&mut cx, window, if reduced { 50 } else { 200 });
		assert!(leaving(&mut cx).is_some(), "reduced {reduced}: still fading in the middle");
		check_stages(&mut cx, window, if reduced { 30 } else { 100 }, 500, "background fade", check_drawn);
		assert!(leaving(&mut cx).is_none(), "reduced {reduced}: the fade ends and lets the old background go");

		// Another color and another darkness, as a strip or the slider being dragged sends them.
		show(&mut cx, AppearanceSettingsRecord { darkness: 0.5, ..AppearanceSettingsRecord::default() }.showing(Background::Color(0x3f1d2a)));
		draw(&mut cx, window);
		assert!(leaving(&mut cx).is_none(), "reduced {reduced}: a new value of the same kind is there at once");
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0);

		// A second change right after the first keeps fading from the first background, and one
		// late in a fade starts a new fade from the background then shown.
		show(&mut cx, AppearanceSettingsRecord::default());
		draw(&mut cx, window);
		show(&mut cx, AppearanceSettingsRecord::default().showing(Background::SeeThrough));
		draw(&mut cx, window);
		assert!(matches!(leaving(&mut cx), Some(Backdrop::Color(_))), "reduced {reduced}: an early second change keeps the first background fading");
		step_draw(&mut cx, window, if reduced { 80 } else { 380 });
		show(&mut cx, AppearanceSettingsRecord::default().showing(Background::Color(0x1d2a3f)));
		draw(&mut cx, window);
		assert!(matches!(leaving(&mut cx), Some(Backdrop::SeeThrough)), "reduced {reduced}: a late second change fades from the background shown");
		step_draw(&mut cx, window, 500);
		settle(&mut cx, window);
		assert!(leaving(&mut cx).is_none());
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0);
	}
}

/// Covers `page`, `fill`, `slide`, the teacher's sheet dropping from its key, and `arrive`.
#[test]
fn frame_page_fill_slide_teachers_sheet_and_arrive_break_no_rule_and_rest_quietly() {
	let (mut cx, window, frame) = open(1500., |_| views::with_data(clock::now_ms()), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(Place::Space { id: "spc_span".into(), page: SpacePage::Progress }, cx)));
	// During the 420 ms directional Page Travel, outgoing and incoming pages slide across the
	// clipped page canvas; verify full layout rules once settled and zero frames at rest.
	let check_travel = |cx: &mut HeadlessAppContext, window: AnyWindowHandle, label: &str| {
		if label.ends_with("(end)") {
			check_drawn(cx, window, label);
		}
	};
	check_stages(&mut cx, window, 210, 500, "page and fill", check_travel);
	click(&mut cx, window, ctl("head", "space-graph"));
	check_stages(&mut cx, window, 210, 500, "tab fill", check_travel);
	// The sheet floats over the page on purpose: while it drops it stays in the window and hangs
	// from the bar, and once down what it holds passes every rule.
	let check_drop = |cx: &mut HeadlessAppContext, window: AnyWindowHandle, label: &str| {
		let breaches = if label.ends_with("(end)") {
			check_sheet(cx, window, teacher_sheet::SHEET)
		} else {
			let (found, viewport) = cx.update_window(window, |_, window, _| (Found::all(&window.elements()), window.viewport_size())).unwrap();
			[rules::inside_the_window(&found, viewport), rules::hanging(&found, viewport)].concat()
		};
		assert!(breaches.is_empty(), "{label}:\n{}", breaches.join("\n"));
	};
	click(&mut cx, window, ctl("nav", "teacher"));
	check_stages(&mut cx, window, 120, 400, "the teacher's sheet drops", check_drop);
	let (mut cx, window, _frame) = open(720., |_| views::with_data(clock::now_ms()), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	click(&mut cx, window, ctl("nav", "teacher"));
	check_stages(&mut cx, window, 140, 400, "the teacher's sheet drops at 720", check_drop);
	let (mut cx, window, frame) = open(1500., |_| views::with_data(clock::now_ms()), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	super::reach::open_the_corner_card(&mut cx, window);
	click(&mut cx, window, ctl("gap-notice", "update"));
	// The key opens the teacher's sheet over the page to watch its rows arrive.
	check_stages(&mut cx, window, 60, 3500, "the watched rows arrive", check_drop);
	let arrived = cx.update_window(window, |_, window, _| ["txt:teacher:row-0", "txt:teacher:row-1"].map(|row| window.try_find(ElementId::Name(row.into())).is_some())).unwrap();
	assert_eq!(arrived, [true, true], "the sheet does not list what was asked and the teacher's step");
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress }, "asking from the gap card left the space's page");
}

/// Covers a deadline's strength-ramp `meter`, the space page's Chats and files sheet (`Files ⌘B`)
/// and its Find (`⌘F`), `Earlier` expansion, and Sync checkbox `done.check`.
#[test]
fn progress_meter_done_glide_and_turn_break_no_rule_and_rest_quietly() {
	// A deadline's topic meter fills cleanly on its first draw.
	{
		let detail = super::screens_deadlines::sample_exam_detail(clock::now_ms());
		let (mut cx, window, frame) = open(1500., |_| views::with_data(clock::now_ms()), Place::Deadline(detail.deadline.id.clone()));
		cx.update(|cx| {
			let page = frame.read(cx).deadline_detail().clone();
			page.update(cx, |p, cx| p.set_fixture(detail, cx));
		});
		check_stages(&mut cx, window, 150, 500, "a deadline's meter", check_drawn);
	}
	// A space's page: Files ⌘B raises and lowers the Chats and files sheet, ⌘F finds in it, and Earlier expands.
	let (mut cx, window, frame) = open(1500., |_| progress_full(clock::now_ms()), Place::Space { id: FULL.into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	// While the sheet rises and leaves, its rows move with it; verify full layout rules once settled.
	let check_sheet_moving = |cx: &mut HeadlessAppContext, w: AnyWindowHandle, label: &str| {
		if label.ends_with("(end)") {
			check_drawn(cx, w, label);
			return;
		}
		let (found, viewport) = cx.update_window(w, |_, window, _| (Found::all(&window.elements()), window.viewport_size())).unwrap();
		let breaches = [rules::inside_the_window(&found, viewport), rules::hollow_boxes(&found)].concat();
		assert!(breaches.is_empty(), "{label}:\n{}", breaches.join("\n"));
	};
	click(&mut cx, window, ctl("head", "file-tree"));
	check_stages(&mut cx, window, 110, 350, "sheet rise", check_sheet_moving);
	click(&mut cx, window, ctl("head", "file-tree"));
	check_stages(&mut cx, window, 110, 350, "sheet leave", check_sheet_moving);
	press_key(&mut cx, window, "cmd-f");
	cx.update_window(window, |_, window, cx| window.input("Bayes", cx)).unwrap();
	check_stages(&mut cx, window, 80, 350, "chats filter type", check_drawn);
	click(&mut cx, window, ctl("progress", "chat-filter-clear"));
	check_stages(&mut cx, window, 80, 350, "chats filter clear", check_drawn);
	click_in_sight(&mut cx, window, ctl("ow-files", "all-sessions"));
	check_stages(&mut cx, window, 100, 350, "earlier sessions expand", check_drawn);
	// Sync files dialog checkbox exercises `moves.done.check`.
	let sample = vec![gs_core::spaces::sync_overview::SpaceSyncStatus {
		space_id: FULL.into(),
		space_name: "Probability".into(),
		color_index: 2,
		mode: gs_core::spaces::sync_overview::SpaceSyncMode::LinkedFolder,
		linked_folder: Some("/tmp/prob".into()),
		folder_problem: None,
		items: vec![gs_core::spaces::sync_overview::SyncFileItem {
			file_id: "f_lec1".into(),
			name: "Lecture 1.pdf".into(),
			kind: gs_core::spaces::sync_overview::SyncItemKind::WaitingApproval,
			error: None,
			estimated_tokens: 1200,
			size_label: "4 pages (~1.2k)".into(),
		}],
		manual_reminder: None,
		muted: false,
		snoozed: false,
	}];
	cx.update(|cx| {
		let feed = frame.read(cx).feed().clone();
		feed.update(cx, |feed, cx| feed.set_sync_overview(sample, cx));
	});
	cx.update_window(window, |_, window, cx| frame.update(cx, |frame, cx| frame.show_sync_dialog(window, cx))).unwrap();
	settle(&mut cx, window);
	click(&mut cx, window, ctl("sync-dialog", &format!("file-cb-{FULL}-f_lec1")));
	check_stages(&mut cx, window, 60, 260, "sync checkbox done", |cx, w, label| check_overlay(cx, w, Some("reg:dialog:sync-files"), label));
}

/// Covers `lesson` (`wait`, `rise`, `sentence`, `verdict`, `lit_in`, `lit_held`, `lit_out`, `turn`), `next`,
/// plus right-column glide, switcher swap, and check-card `Answer` / `Skip` collapse.
#[test]
fn lesson_moves_break_no_rule_and_rest_quietly() {
	let (mut cx, window, frame) = open(1500., |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let lesson = load_arrival(&mut cx, &frame);
	play_for(&mut cx, window, 400);
	// Right-column collapse/reopen glide and Plan <-> Deadlines tab swap rest at 0 frames.
	let check_col_glide = |cx: &mut HeadlessAppContext, w: AnyWindowHandle, label: &str| {
		if label.ends_with("(end)") {
			check_drawn(cx, w, label);
			return;
		}
		let (found, viewport) = cx.update_window(w, |_, window, _| (Found::all(&window.elements()), window.viewport_size())).unwrap();
		let breaches = [rules::inside_the_window(&found, viewport), rules::hollow_boxes(&found)].concat();
		assert!(breaches.is_empty(), "{label}:\n{}", breaches.join("\n"));
	};
	click(&mut cx, window, ctl("head", "right-col"));
	check_stages(&mut cx, window, 110, 350, "lesson right column collapse", check_col_glide);
	click(&mut cx, window, ctl("head", "right-col"));
	check_stages(&mut cx, window, 110, 350, "lesson right column reopen", check_col_glide);
	click(&mut cx, window, ctl("ow-right", "tab-deadlines"));
	check_stages(&mut cx, window, 110, 350, "lesson right tab deadlines", check_drawn);
	click(&mut cx, window, ctl("ow-right", "tab-plan"));
	check_stages(&mut cx, window, 110, 350, "lesson right tab plan", check_drawn);

	let wrong = (choice_right() + 2) % 4;
	cx.update(|cx| {
		lesson.update(cx, |page, cx| {
			page.pick(wrong, cx);
			page.rate(3, cx);
		});
	});
	check_stages(&mut cx, window, 80, 300, "lesson pick turn", check_drawn);
	click_in_sight(&mut cx, window, ctl("lesson", "answer"));
	draw(&mut cx, window);
	check_drawn(&mut cx, window, "lesson wait (start)");
	play_for(&mut cx, window, 90);
	check_drawn(&mut cx, window, "lesson wait (middle)");
	cx.update(|cx| lesson.update(cx, |page, cx| page.push_fixture_text(REPLY_STREAM, cx)));
	play_for(&mut cx, window, 80);
	check_drawn(&mut cx, window, "lesson sentence (middle)");
	cx.update(|cx| lesson.update(cx, |page, cx| page.apply_fixture_verdict(Verdict::Wrong, Some(1), cx)));
	play_for(&mut cx, window, 80);
	check_drawn(&mut cx, window, "lesson verdict and lit_in (middle)");
	play_for(&mut cx, window, QUIET + 2500);
	check_drawn(&mut cx, window, "lesson lit_out (middle)");
	play_for(&mut cx, window, 1500);
	settle(&mut cx, window);
	check_drawn(&mut cx, window, "lesson moves (end)");
	let asked = frames_asked_at_rest(&mut cx, window);
	assert_eq!(asked, 0, "lesson at rest after verdict and lit_out asked for {asked} frames");

	// Skipping an active in-stream check glides cleanly and rests at 0 frames once the turn finishes.
	let (mut cx_s, win_s, frame_s) = open(1500., |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let lesson_s = load_arrival(&mut cx_s, &frame_s);
	play_for(&mut cx_s, win_s, 400);
	click_in_sight(&mut cx_s, win_s, ctl("lesson", "skip"));
	draw(&mut cx_s, win_s);
	check_drawn(&mut cx_s, win_s, "lesson check skip (start)");
	step_draw(&mut cx_s, win_s, 110);
	check_drawn(&mut cx_s, win_s, "lesson check skip (middle)");
	cx_s.update(|cx| lesson_s.update(cx, |page, cx| page.set_fixture_work(None, Vec::new(), cx)));
	step_draw(&mut cx_s, win_s, 300);
	settle(&mut cx_s, win_s);
	check_drawn(&mut cx_s, win_s, "lesson check skip (end)");
	let asked = frames_asked_at_rest(&mut cx_s, win_s);
	assert_eq!(asked, 0, "lesson check skip at rest still asked for {asked} frames");

	// The foot's go-ahead key and its line swap their words (`next`) when Continue becomes Next problem.
	let (mut cx_n, win_n, frame_n) = open(1500., |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let lesson_n = load_arrival(&mut cx_n, &frame_n);
	let go_ahead = |words: &str, line: &str| NextKey::Continue { stop_of: None, words: words.to_owned().into(), line: Some(line.to_owned().into()) };
	cx_n.update(|cx| lesson_n.update(cx, |page, cx| page.set_fixture_waits(Waits::Nothing(Some(go_ahead("Continue", "Base rates is next."))), cx)));
	play_for(&mut cx_n, win_n, 400);
	cx_n.update(|cx| lesson_n.update(cx, |page, cx| page.set_fixture_waits(Waits::Nothing(Some(go_ahead("Next problem", "Problem 3 is next."))), cx)));
	// While the old line leaves and the new one arrives they share the foot's row, so the full rules
	// run once the swap has settled.
	check_stages(&mut cx_n, win_n, 80, 300, "lesson go-ahead next", |cx, w, label| {
		if label.ends_with("(end)") {
			check_drawn(cx, w, label);
		}
	});
}

/// Covers `bar_lines`: the top bar moves from its one line to its two as the window narrows a point
/// past where one line holds a space page that offers "Add a folder".
#[test]
fn the_bars_move_to_two_lines_breaks_no_rule_and_rests_quietly() {
	let now = clock::now_ms();
	let (mut cx, window, _) = open(1000., move |_| one_window_snapshot(now, 0, false, false), Place::Space { id: SPAN.into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	let at = narrows_to_two_lines_at(&mut cx, window);
	resize(&mut cx, window, at + 1. + DEAD_BAND);
	resize(&mut cx, window, at + 1.);
	resize_now(&mut cx, window, at);
	let half = cx.update(|cx| cx.look().moves.bar_lines.length.as_millis() as u64);
	check_stages(&mut cx, window, half, 2 * half, "bar lines", check_drawn);
}

/// Covers `pop` (app menu enter, travel and leave) and `dialog` (shortcuts card enter and leave).
#[test]
fn pop_and_dialog_moves_break_no_rule_and_rest_quietly() {
	let (mut cx, window, _frame) = open(1100., |_| views::with_data(clock::now_ms()), Place::Graph);
	settle(&mut cx, window);
	click(&mut cx, window, ctl("nav", "app"));
	draw(&mut cx, window);
	check_overlay(&mut cx, window, Some("reg:menu:app-menu"), "pop enter (start)");
	step_draw(&mut cx, window, 70);
	check_overlay(&mut cx, window, Some("reg:menu:app-menu"), "pop enter (middle)");
	settle(&mut cx, window);
	check_overlay(&mut cx, window, Some("reg:menu:app-menu"), "pop enter (end)");
	press_key(&mut cx, window, "escape");
	draw(&mut cx, window);
	check_overlay(&mut cx, window, Some("reg:menu:app-menu"), "pop leave (start)");
	step_draw(&mut cx, window, 45);
	check_overlay(&mut cx, window, Some("reg:menu:app-menu"), "pop leave (middle)");
	step_draw(&mut cx, window, 150);
	settle(&mut cx, window);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "pop at rest asked for frames");
	press_key(&mut cx, window, "?");
	let check_hanging_dialog = |cx: &mut HeadlessAppContext, w: AnyWindowHandle, label: &str| {
		if label.ends_with("(end)") {
			check_overlay(cx, w, Some("reg:dialog:shortcuts"), label);
			return;
		}
		// While the hanging sheet clip-reveals top-down, inner rows are intentionally clipped by height.
		let (found, viewport) = cx.update_window(w, |_, window, _| (Found::all(&window.elements()), window.viewport_size())).unwrap();
		let part = rules::within(found, "reg:dialog:shortcuts");
		assert!(!part.is_empty(), "{label}: region reg:dialog:shortcuts not drawn");
		let breaches = [rules::inside_the_window(&part, viewport), rules::not_covered(&part), rules::hollow_boxes(&part)].concat();
		assert!(breaches.is_empty(), "{label}:\n{}", breaches.join("\n"));
	};
	check_stages(&mut cx, window, 100, 300, "dialog enter", check_hanging_dialog);
	press_key(&mut cx, window, "escape");
	draw(&mut cx, window);
	check_hanging_dialog(&mut cx, window, "dialog leave (start)");
	step_draw(&mut cx, window, 70);
	check_hanging_dialog(&mut cx, window, "dialog leave (middle)");
	step_draw(&mut cx, window, 200);
	settle(&mut cx, window);
	check_drawn(&mut cx, window, "dialog leave (end)");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "dialog leave at rest asked for frames");
}

/// Covers `rise`: the space dialog's "Discard your changes?" rises 4 px into its place as it fades
/// in, and under reduced motion it is in its place at once.
#[test]
fn rise_breaks_no_rule_rests_quietly_and_is_skipped_under_reduced_motion() {
	let (mut cx, window, _frame) = open(1500., |_| progress_full(clock::now_ms()), Place::Space { id: FULL.into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	click_in_sight(&mut cx, window, ctl("nav", "add-space"));
	settle(&mut cx, window);
	let foot_top = |cx: &mut HeadlessAppContext| cx.update_window(window, |_, window, _| f32::from(window.find(reg("space-dialog:discard")).bounds().top())).unwrap();
	// A typed name is what Add a space asks about before it closes.
	click(&mut cx, window, ctl("space-dialog", "name"));
	cx.update_window(window, |_, window, cx| window.input("Bayes", cx)).unwrap();
	settle(&mut cx, window);
	let ask = |cx: &mut HeadlessAppContext| {
		press_key(cx, window, "escape");
		draw(cx, window);
	};
	ask(&mut cx);
	let start = foot_top(&mut cx);
	check_stages(&mut cx, window, 80, 300, "rise", |cx, w, label| check_overlay(cx, w, Some("reg:dialog:space-dialog"), label));
	let rested = foot_top(&mut cx);
	assert!((start - rested - 4.).abs() < 0.5, "the question rose {} px, not 4", start - rested);

	click(&mut cx, window, ctl("space-dialog", "discard-keep"));
	settle(&mut cx, window);
	cx.update(|cx| cx.set_reduce_motion(true));
	ask(&mut cx);
	assert!((foot_top(&mut cx) - rested).abs() < 0.5, "under reduced motion the question did not start in its place");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the question under reduced motion asked for frames");
}

struct RevealProbe {
	frame: gpui_kit::Entity<crate::frame::Frame>,
	read: Read<SharedString>,
}

impl Render for RevealProbe {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let color = cx.look().tokens.text.one;
		let body = part(
			("probe", "item"),
			&self.read,
			|cx| block(px(200.), px(28.), cx),
			|words, _, _| Some(Words::new(words.clone(), Role::Body, color).named("probe", "ready").into_any_element()),
			("Failed.", &self.frame),
			window,
			cx,
		);
		div().id(reg("reveal-probe")).p(px(16.)).children(body).test_support()
	}
}

/// Covers `placeholder` (pulse and reveal).
#[test]
fn placeholder_reveal_breaks_no_rule_and_rests_quietly() {
	let (mut cx, _page_window, frame) = open(400., |_| views::with_data(clock::now_ms()), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	let since = cx.background_executor.now() - Duration::from_secs(1);
	let (window, probe) = headless::open(&mut cx, size(px(400.), px(120.)), |_, cx| cx.new(|_| RevealProbe { frame: frame.clone(), read: Read::Waiting { since } }));
	draw(&mut cx, window);
	check_drawn(&mut cx, window, "placeholder pulse (start)");
	step_draw(&mut cx, window, 600);
	check_drawn(&mut cx, window, "placeholder pulse (middle)");
	cx.update(|cx| {
		probe.update(cx, |probe, cx| {
			probe.read = Read::Ready("Loaded".into());
			cx.notify();
		});
	});
	check_stages(&mut cx, window, 60, 250, "placeholder reveal", check_drawn);
}

/// Covers Wave P2 chrome geometry: exact top bar, left-docked
/// Quick File Tree drawer, hanging bar-dark dialogs/menus, and Space Progress with the teacher's sheet.
#[test]
fn wave_p2_chrome_layouts_and_hanging_popups() {
	let pictures = std::env::var_os(super::GS_LAYOUT_PICTURES).is_some();

	// 1. A space's page at 1500x900 and 1100x800: unified top bar (no Study or Ask tab) & backdrop.
	for (w, h, tag) in [(1500., 900., "p2-space-1500"), (1100., 800., "p2-space-1100")] {
		let (mut cx, window, _) = super::open_in(size(px(w), px(h)), |_| views::with_data(clock::now_ms()), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
		settle(&mut cx, window);
		let (has_study_tab, has_ask_tab) = cx
			.update_window(window, |_, window, _| (window.try_find(ctl("nav", "study")).is_some(), window.try_find(ctl("nav", "ask")).is_some()))
			.unwrap();
		assert!(!has_study_tab && !has_ask_tab, "One Window top bar hides Study and Ask tabs at {w}x{h}");
		check_drawn(&mut cx, window, tag);
		if pictures {
			headless::picture(&mut cx, window, tag);
		}
	}

	// 2. Space Graph with LEFT bar-dark Quick File Tree drawer open (flush at x == 0).
	{
		let (mut cx, window, _) = open(1500., |_| progress_full(clock::now_ms()), Place::Space { id: FULL.into(), page: SpacePage::Graph });
		settle(&mut cx, window);
		click(&mut cx, window, ctl("head", "file-tree"));
		settle(&mut cx, window);
		let drawer_left = cx
			.update_window(window, |_, window, _| {
				f32::from(
					window
						.elements()
						.iter()
						.find(|el| el.path().last().is_some_and(|id| format!("{id:?}").contains("reg:file-drawer")))
						.expect("file-drawer region not drawn")
						.bounds()
						.left(),
				)
			})
			.unwrap();
		assert!(drawer_left.abs() < 1., "Quick File Tree drawer must dock on the LEFT edge, got x={drawer_left}");
		if pictures {
			headless::picture(&mut cx, window, "p2-files-left-drawer-1500");
		}
	}

	// 3. Space Progress with its sliding lit tab, and the teacher's sheet under its key.
	{
		let (mut cx, window, _) = open(1500., |_| progress_full(clock::now_ms()), Place::Space { id: FULL.into(), page: SpacePage::Progress });
		settle(&mut cx, window);
		check_drawn(&mut cx, window, "p2-space-progress-1500");
		if pictures {
			headless::picture(&mut cx, window, "p2-space-progress-1500");
		}
		press_from_keys(&mut cx, window, ctl("nav", "teacher"));
		check_overlay(&mut cx, window, Some("reg:sheet:teacher"), "p2-space-progress-teacher-1500");
		if pictures {
			headless::picture(&mut cx, window, "p2-space-progress-teacher-1500");
		}
	}

	// 4. The hanging dialog.
	{
		let (mut cx, window, _) = open(1500., |_| views::with_data(clock::now_ms()), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
		settle(&mut cx, window);
		press_key(&mut cx, window, "escape");
		press_key(&mut cx, window, "?");
		settle(&mut cx, window);
		let top = cx.update_window(window, |_, window, _| f32::from(window.find(reg("dialog:shortcuts")).bounds().top())).unwrap();
		assert!((top - 48.).abs() < 0.5, "the hanging dialog must pin at y=48, got {top}");
		check_overlay(&mut cx, window, Some("reg:dialog:shortcuts"), "p2-hanging-dialog-1500");
		if pictures {
			headless::picture(&mut cx, window, "p2-hanging-dialog-1500");
		}
	}
}
