//! Layout, interaction, and live-service checks for Cheat Sheet Studio (`/space/deadline/:id/cheat-sheet`):
//! - Empty studio with blank paper preview, prompt heading, bare writing box, and older-format card
//! - Active multi-version studio with rendered PDF pages, version switcher pills, pointed region
//!   highlight + pointed-region chip, collapsible rules chips, learner plates, and agent `TeacherText`
//!   replies with `"Made version N · Show"`
//! - Working state with `Stop`, `AskedOn::Sheet` Plan approval card (checkboxes + inline steering),
//!   and failure / `Try again` state
//! - Real `gs_services::cheat_sheets` + `AskedOn::Sheet` round-trip on a scratch `App`.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, ElementId, Entity, HeadlessAppContext, SharedString, px, size};
use gs_base::clock;
use gs_base::config::Paths;
use gs_core::spaces::work_weight::WeightTier;
use gs_core::records::teaching_areas::RULES_MAX;
use gs_core::study::cheat_sheet::{new_cheat_sheet, with_rules};
use gs_json::json;
use gs_services::spaces::add_space_deadline;

use super::lesson_fixture::PAGE_BYTES;
use super::{HEIGHT, WIDTHS, check_frame_rules, click_and_settle, frames_asked_at_rest, open_in, settle, tab_order, views};
use crate::derive::cheat_sheet::{PointedRegion, SheetPageSize, SheetRegion, RulesOpen, STUDIO_STACK_BELOW, rules_open_shape};
use crate::derive::talk_floor::TALK_MIN_H;
use crate::frame::Frame;
use crate::headless;
use crate::kit::cheat_sheet::PAGE;
use crate::kit::cheat_sheet::chat::{RULES_APART, RULES_CHROME, panel_id, two_rule_rows};
use crate::kit::{ctl, reg};
use crate::pages::Place;
use crate::records::cheat_sheet::{
	SheetFileRef, SheetMessageRecord, SheetRuleRecord, SheetStudioView, SheetVersionRecord, load_studio, remove_sheet_rule,
};
use crate::records::lesson_approvals::{ApprovalItem, ApprovalKind, PlanApprovalItem};

fn letter_pages(count: usize) -> Vec<SheetPageSize> {
	vec![SheetPageSize { width_pt: 612.0, height_pt: 792.0 }; count]
}

pub(super) fn sample_pages_png() -> HashMap<(usize, usize), Arc<[u8]>> {
	let bytes: Arc<[u8]> = Arc::from(PAGE_BYTES);
	HashMap::from([((1, 1), bytes.clone()), ((1, 2), bytes.clone()), ((2, 1), bytes.clone()), ((2, 2), bytes)])
}

fn sample_pointed() -> PointedRegion {
	PointedRegion {
		region: SheetRegion { n: 2, page: 1, x: 0.12, y: 0.18, w: 0.54, h: 0.24 },
		png: Arc::from(PAGE_BYTES),
		file_name: SharedString::from("Version 2, Front.png"),
	}
}

pub(super) fn studio_fixture() -> SheetStudioView {
	SheetStudioView {
		space_id: SharedString::from("spc_prob"),
		space_name: SharedString::from("Probability"),
		deadline_id: SharedString::from("dl_mid"),
		deadline_name: SharedString::from("Midterm 1"),
		versions: vec![
			SheetVersionRecord {
				n: 1,
				prompt: SharedString::from("Letter, front and back, Bayes and random variables"),
				at: SharedString::from("2026-11-12T10:00:00Z"),
				pages: letter_pages(2),
				from_folder: false,
			},
			SheetVersionRecord {
				n: 2,
				prompt: SharedString::from("Add a worked base-rate tree and keep formulas boxed"),
				at: SharedString::from("2026-11-12T11:20:00Z"),
				pages: letter_pages(2),
				from_folder: false,
			},
		],
		messages: vec![
			SheetMessageRecord::You {
				id: SharedString::from("m1"),
				text: SharedString::from("Make a Letter front-and-back sheet covering Bayes' rule and variance."),
				files: vec![SheetFileRef { name: SharedString::from("Week 6 slides.pdf"), file: Some(SharedString::from("slides.pdf")), is_pdf: true }],
				region: None,
			},
			SheetMessageRecord::Agent {
				id: SharedString::from("m2"),
				text: SharedString::from("Built version 1 with $P(D \\mid +)$ and the law of total probability on the front, variance identities on the back."),
				version: Some(1),
				rules: vec![SharedString::from("Letter, front and back")],
			},
			SheetMessageRecord::You {
				id: SharedString::from("m3"),
				text: SharedString::from("Add a worked 10,000-person tree here and box every key identity."),
				files: Vec::new(),
				region: Some(SheetRegion { n: 1, page: 1, x: 0.10, y: 0.22, w: 0.45, h: 0.25 }),
			},
			SheetMessageRecord::Agent {
				id: SharedString::from("m4"),
				text: SharedString::from("Added the screening tree and boxed the identities:\n\n$$\\operatorname{Var}(X) = E[X^2] - (E[X])^2$$"),
				version: Some(2),
				rules: vec![SharedString::from("Box every key formula")],
			},
		],
		rules: vec![
			SheetRuleRecord { text: SharedString::from("Letter, front and back"), at: SharedString::from("2026-11-12T10:05:00Z") },
			SheetRuleRecord { text: SharedString::from("Box every key formula"), at: SharedString::from("2026-11-12T11:20:00Z") },
		],
		older_format: false,
		running: None,
		approvals: Vec::new(),
		error: None,
		newer: false,
	}
}

fn empty_older_fixture() -> SheetStudioView {
	SheetStudioView {
		space_id: SharedString::from("spc_prob"),
		space_name: SharedString::from("Probability"),
		deadline_id: SharedString::from("dl_mid"),
		deadline_name: SharedString::from("Midterm 1"),
		versions: Vec::new(),
		messages: Vec::new(),
		rules: Vec::new(),
		older_format: true,
		running: None,
		approvals: Vec::new(),
		error: None,
		newer: false,
	}
}

fn approval_fixture() -> SheetStudioView {
	let mut view = studio_fixture();
	view.messages.truncate(1);
	view.running = Some(SharedString::from("m1"));
	view.approvals = vec![ApprovalItem {
		id: SharedString::from("sheet_plan_1"),
		text: SharedString::from("Rebuild Midterm 1 cheat sheet"),
		kind: ApprovalKind::Plan {
			title: SharedString::from("Rebuild Midterm 1 cheat sheet"),
			summary: Some(SharedString::from("Recompile LaTeX with the worked Bayes tree and verify both pages.")),
			weight_tier: WeightTier::Medium,
			weight_label: Some(SharedString::from("2 pages, LaTeX")),
			items: vec![
				PlanApprovalItem { id: SharedString::from("tex"), label: SharedString::from("Update sheet.tex layout"), detail: Some(SharedString::from("Add 2-column Bayes box")) },
				PlanApprovalItem { id: SharedString::from("pdf"), label: SharedString::from("Run latexmk to build PDF"), detail: None },
			],
		},
	}];
	view
}

/// Prepares the populated Cheat Sheet Studio screen used by `screens.rs`.
pub(super) fn prepare_studio(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) {
	let sheet = cx.update(|cx| frame.read(cx).cheat_sheet().clone());
	cx.update(|cx| sheet.update(cx, |page, cx| page.set_fixture(studio_fixture(), sample_pages_png(), Some(sample_pointed()), cx)));
	settle(cx, window);
}

pub(super) fn open_studio(width: f32, view: SheetStudioView, pages: HashMap<(usize, usize), Arc<[u8]>>, pointed: Option<PointedRegion>) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
	open_studio_sized(width, HEIGHT, view, pages, pointed)
}

fn open_studio_sized(width: f32, height: f32, view: SheetStudioView, pages: HashMap<(usize, usize), Arc<[u8]>>, pointed: Option<PointedRegion>) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
	let (mut cx, window, frame) = open_in(size(px(width), px(height)), |_| views::with_data(clock::now_ms()), Place::CheatSheet(SharedString::from("dl_mid")));
	let sheet = cx.update(|cx| frame.read(cx).cheat_sheet().clone());
	cx.update(|cx| sheet.update(cx, |page, cx| page.set_fixture(view, pages, pointed, cx)));
	settle(&mut cx, window);
	(cx, window, frame)
}

fn assert_clean(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>, width: f32, label: &str) {
	let class = crate::look::compose::Width::of(px(width));
	let mut breaches = check_frame_rules(cx, window, class, false);
	breaches.extend(tab_order::check_reach(cx, window, frame));
	cx.background_executor.advance_clock(Duration::from_secs(2));
	cx.run_until_parked();
	settle(cx, window);
	let asked = frames_asked_at_rest(cx, window);
	if asked > 0 {
		breaches.push(format!("asked for {asked} frames at rest"));
	}
	assert!(breaches.is_empty(), "{label} at {width}:\n{}", breaches.join("\n"));
}

#[test]
pub(super) fn cheat_sheet_studio_screens_and_interactions_pass_at_all_four_widths() {
	// 1. Populated multi-version studio with pointed region, rules, and chat across all 4 widths.
	for (width, _) in WIDTHS {
		let (mut cx, window, frame) = open_studio(width, studio_fixture(), sample_pages_png(), Some(sample_pointed()));
		assert_clean(&mut cx, window, &frame, width, "cheat-sheet-studio");
		if (width - 1500.0).abs() < 1.0 {
			let _ = headless::picture(&mut cx, window, "cheat-sheet-studio-1500");
		}
	}

	// 2. Empty studio with OlderSheet card across all 4 widths.
	for (width, _) in WIDTHS {
		let (mut cx, window, frame) = open_studio(width, empty_older_fixture(), HashMap::new(), None);
		assert_clean(&mut cx, window, &frame, width, "cheat-sheet-empty");
		if (width - 1500.0).abs() < 1.0 {
			let _ = headless::picture(&mut cx, window, "cheat-sheet-empty-1500");
		}
	}

	// 3. Working state with Plan approval card and inline steering across all 4 widths.
	for (width, _) in WIDTHS {
		let (mut cx, window, frame) = open_studio(width, approval_fixture(), sample_pages_png(), None);
		assert_clean(&mut cx, window, &frame, width, "cheat-sheet-approval");
		if (width - 1500.0).abs() < 1.0 {
			let _ = headless::picture(&mut cx, window, "cheat-sheet-approval-1500");
		}
	}

	// 4. Interactive checks: zoom to 100%, rules toggle & remove, pointing + Esc, and Plan approval steering.
	let (mut cx, window, frame) = open_studio(1500.0, studio_fixture(), sample_pages_png(), Some(sample_pointed()));
	let sheet = cx.update(|cx| frame.read(cx).cheat_sheet().clone());
	click_and_settle(&mut cx, window, ctl(PAGE, "zoom-reset"));
	assert!((cx.update(|cx| sheet.read(cx).canvas_zoom()) - 1.0).abs() < 1e-4);
	click_and_settle(&mut cx, window, ctl(PAGE, "point"));
	assert!(cx.update(|cx| sheet.read(cx).pointing));
	cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
	settle(&mut cx, window);
	assert!(!cx.update(|cx| sheet.read(cx).pointing), "Esc cancels pointing mode");
	click_and_settle(&mut cx, window, ctl(PAGE, "pointed-clear"));
	assert!(cx.update(|cx| sheet.read(cx).pointed.is_none()));
	click_and_settle(&mut cx, window, ctl(PAGE, "rules-toggle"));
	click_and_settle(&mut cx, window, ctl(PAGE, "rule-remove-0"));
	assert_eq!(cx.update(|cx| sheet.read(cx).view.ready().unwrap().rules.len()), 1);

	// 5. Plan approval item toggle + inline steering on Cheat sheet.
	let (mut cx, window, frame) = open_studio(1500.0, approval_fixture(), sample_pages_png(), None);
	let sheet = cx.update(|cx| frame.read(cx).cheat_sheet().clone());
	click_and_settle(&mut cx, window, ctl(PAGE, "plan-item-tex"));
	assert!(!cx.update(|cx| sheet.read(cx).is_plan_item_checked(&SharedString::from("sheet_plan_1"), &SharedString::from("tex"))));
	click_and_settle(&mut cx, window, ctl(PAGE, "instead"));
	assert!(cx.update(|cx| sheet.read(cx).is_steering_approval()));
	cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
	settle(&mut cx, window);
	assert!(!cx.update(|cx| sheet.read(cx).is_steering_approval()), "Esc closes approval steering");

	// 6. Per-page PDF render error displays inline Retry and clears on click; zoom >100% keeps aspect ratio.
	let (mut cx, window, frame) = open_studio(1500.0, studio_fixture(), HashMap::new(), None);
	let sheet = cx.update(|cx| frame.read(cx).cheat_sheet().clone());
	cx.update(|cx| {
		sheet.update(cx, |s, cx| {
			s.page_errors.insert((2, 1), SharedString::from("PDF render timed out"));
			cx.notify();
		});
	});
	settle(&mut cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl(PAGE, "page-retry-2-1")).is_some()).unwrap(), "failed PDF page should show Retry button");
	click_and_settle(&mut cx, window, ctl(PAGE, "page-retry-2-1"));
	assert!(cx.update(|cx| !sheet.read(cx).page_errors.contains_key(&(2, 1))), "Retry should clear cached page render error");
	click_and_settle(&mut cx, window, ctl(PAGE, "zoom-in"));
	click_and_settle(&mut cx, window, ctl(PAGE, "zoom-in"));
	let page_bounds = cx.update_window(window, |_, window, _| window.find(reg("cheat-sheet:page-2-1")).bounds()).unwrap();
	let aspect = f32::from(page_bounds.size.width) / f32::from(page_bounds.size.height).max(1.);
	assert!((aspect - (612.0 / 792.0)).abs() < 0.08, "zoomed page should preserve US Letter aspect ratio, got {aspect}");
}

/// The studio with `count` rules, each long enough to wrap in a narrow panel.
fn rules_fixture(count: usize) -> SheetStudioView {
	let mut view = studio_fixture();
	view.rules = (1..=count)
		.map(|n| SheetRuleRecord { text: SharedString::from(format!("Rule {n}: keep each formula boxed and name the case it is for")), at: SharedString::from("2026-11-12T10:05:00Z") })
		.collect();
	view
}

/// The rules key sits above the thread and never scrolls. Open rules take the shape
/// `rules_open_shape` gives for the measured room (always the whole room under the sheet, `stacked`):
/// a box within its cap, a band above the thread, which keeps its floor; or the whole room, at
/// least two rows, with no thread drawn. The last message, scrolled to, ends above the pointed chip.
fn assert_rules_layout(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>, width: f32, label: &str, stacked: bool) {
	assert_clean(cx, window, frame, width, label);
	let sheet = cx.update(|cx| frame.read(cx).cheat_sheet().clone());
	cx.update(|cx| sheet.read(cx).chat_scroll.scroll_to_bottom());
	settle(cx, window);
	let last = cx.update(|cx| sheet.read(cx).view.ready().map(|view| view.messages.len())).unwrap_or(0).saturating_sub(1);
	let bounds = |cx: &mut HeadlessAppContext, id: ElementId| cx.update_window(window, |_, window, _| window.try_find(id).map(|found| found.bounds())).unwrap();
	let row = bounds(cx, reg("cheat-sheet:rules")).unwrap_or_else(|| panic!("{label}: no rules key"));
	let foot = bounds(cx, reg("cheat-sheet:foot")).unwrap_or_else(|| panic!("{label}: no foot"));
	let thread = bounds(cx, reg("scroll:cheat-sheet:thread"));
	let rules = bounds(cx, reg("scroll:cheat-sheet:rules"));
	let (panel, shared) = (f32::from(foot.bottom() - row.top()), f32::from(foot.top() - row.bottom()));
	let shape = cx.update(|cx| rules_open_shape(panel, shared, RULES_CHROME, two_rule_rows(cx)));
	assert!(!stacked || rules.is_none() || matches!(shape, RulesOpen::Whole(_)), "{label}: the chat under the sheet should give open rules the whole room");
	if rules.is_some() && matches!(shape, RulesOpen::Whole(_)) {
		assert!(rules.is_some(), "{label}: the open rules are not drawn");
		let well = bounds(cx, reg("cheat-sheet:rules-well")).unwrap_or_else(|| panic!("{label}: no rules well"));
		let two = cx.update(|cx: &mut gpui_kit::App| two_rule_rows(cx));
		assert!(thread.is_none(), "{label}: the thread is drawn under rules that take the whole room");
		assert!(f32::from(well.size.height) >= two - 0.5, "{label}: the rules' well is {:?}, under two rows ({two})", well.size.height);
		let _ = headless::picture(cx, window, label);
		return;
	}
	let thread = thread.unwrap_or_else(|| panic!("{label}: no thread"));
	let chip = bounds(cx, reg("cheat-sheet:pointed-chip")).unwrap_or_else(|| panic!("{label}: no pointed chip"));
	let message = bounds(cx, reg(&format!("cheat-sheet:agent-{last}"))).unwrap_or_else(|| panic!("{label}: no last message"));
	assert!(row.bottom() <= thread.top(), "{label}: the rules key is not above the thread");
	assert!(message.bottom() <= chip.top() + px(0.5), "{label}: the pointed chip covers the last message ({:?} under {:?})", message.bottom(), chip.top());
	if let Some(rules) = rules {
		let RulesOpen::Box(cap) = shape else { unreachable!("{label}: the whole shape returned above") };
		let well = bounds(cx, reg("cheat-sheet:rules-well")).unwrap_or_else(|| panic!("{label}: no rules well"));
		let apart = f32::from(thread.top() - well.bottom());
		assert!(apart >= RULES_APART - 0.5, "{label}: the rules' well ends {apart} above the thread, so the two fades touch");
		let (tall, talk) = (f32::from(rules.size.height), f32::from(thread.size.height));
		assert!(tall <= cap + 1., "{label}: the open rules are {tall} tall, past their cap {cap}");
		assert!(talk >= TALK_MIN_H - 1., "{label}: the thread keeps {talk}, under its floor");
	}
	let _ = headless::picture(cx, window, label);
}

fn rules_shown(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> bool {
	cx.update_window(window, |_, window, _| window.try_find(ctl(PAGE, "rule-remove-0")).is_some()).unwrap()
}

fn toggle_rules(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
	click_and_settle(cx, window, ctl(PAGE, "rules-toggle"));
	cx.background_executor.advance_clock(Duration::from_secs(1));
	settle(cx, window);
}

#[test]
fn cheat_sheet_rules_key_stays_on_top_and_opens_within_its_cap() {
	let sizes = WIDTHS.map(|(width, _)| (width, HEIGHT)).into_iter().chain([(1100., 560.)]);
	for (width, height) in sizes {
		for count in [1, RULES_MAX] {
			let (mut cx, window, frame) = open_studio_sized(width, height, rules_fixture(count), sample_pages_png(), Some(sample_pointed()));
			let size = format!("{count}-{width}x{height}");
			assert!(!rules_shown(&mut cx, window), "rules start folded at {size}");
			assert_rules_layout(&mut cx, window, &frame, width, &format!("cheat-sheet-rules-folded-{size}"), false);
			toggle_rules(&mut cx, window);
			assert!(rules_shown(&mut cx, window), "the key opens the rules at {size}");
			assert_rules_layout(&mut cx, window, &frame, width, &format!("cheat-sheet-rules-open-{size}"), width < STUDIO_STACK_BELOW);
		}
	}
}

fn bounds_of(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) -> Option<gpui_kit::Bounds<gpui_kit::Pixels>> {
	cx.update_window(window, |_, window, _| window.try_find(id).map(|found| found.bounds())).unwrap()
}

#[test]
fn rules_that_take_a_short_panel_keep_the_chat_where_it_was() {
	let (mut cx, window, frame) = open_studio_sized(720., HEIGHT, rules_fixture(RULES_MAX), sample_pages_png(), Some(sample_pointed()));
	let sheet = cx.update(|cx| frame.read(cx).cheat_sheet().clone());
	cx.update(|cx| sheet.read(cx).chat_scroll.set_offset(gpui_kit::point(px(0.), px(-40.))));
	settle(&mut cx, window);
	let before = cx.update(|cx| sheet.read(cx).chat_scroll.offset());
	toggle_rules(&mut cx, window);
	assert!(bounds_of(&mut cx, window, reg("scroll:cheat-sheet:thread")).is_none(), "the open rules replace the chat");
	toggle_rules(&mut cx, window);
	assert_eq!(cx.update(|cx| sheet.read(cx).chat_scroll.offset()), before, "folding the rules brings the chat back where it was");
}

/// Rules opened in a short panel follow the window: the foot stays at the panel's foot, and where
/// the panel grows room for a box, the box comes back with the thread under it.
#[test]
fn open_rules_follow_the_window_as_it_grows() {
	for (width, height) in [(720., 1400.), (1100., HEIGHT)] {
		let (mut cx, window, _frame) = open_studio_sized(720., HEIGHT, rules_fixture(RULES_MAX), sample_pages_png(), Some(sample_pointed()));
		toggle_rules(&mut cx, window);
		assert!(bounds_of(&mut cx, window, reg("scroll:cheat-sheet:thread")).is_none(), "720x900 opens the rules over the chat");
		// The headless window fires its resize callback only through a scale change, so the same
		// scale is set again once the new size is in place.
		let scale = cx.update_window(window, |_, window, _| {
			window.resize(size(px(width), px(height)));
			window.scale_factor()
		});
		cx.simulate_window_scale_factor_change(window, scale.unwrap());
		cx.background_executor.advance_clock(Duration::from_secs(1));
		settle(&mut cx, window);
		let label = format!("cheat-sheet-rules-grown-{width}x{height}");
		let row = bounds_of(&mut cx, window, reg("cheat-sheet:rules")).unwrap_or_else(|| panic!("{label}: no rules key"));
		let foot = bounds_of(&mut cx, window, reg("cheat-sheet:foot")).unwrap_or_else(|| panic!("{label}: no foot"));
		let panel = cx.update_window(window, |_, window, _| window.find(panel_id()).bounds()).unwrap();
		// Only the sheet's lip lies under the foot; a floating foot leaves hundreds of points.
		assert!(f32::from(panel.bottom() - foot.bottom()) < 10., "{label}: the foot floats {:?} above the panel's foot", panel.bottom() - foot.bottom());
		let rules = bounds_of(&mut cx, window, reg("scroll:cheat-sheet:rules")).unwrap_or_else(|| panic!("{label}: the rules shut"));
		let region = bounds_of(&mut cx, window, ElementId::Name("glide:cheat-sheet:rules".into())).unwrap_or_else(|| panic!("{label}: no rules region"));
		let shape = cx.update(|cx| rules_open_shape(f32::from(foot.bottom() - row.top()), f32::from(foot.top() - row.bottom()), RULES_CHROME, two_rule_rows(cx)));
		let thread = bounds_of(&mut cx, window, reg("scroll:cheat-sheet:thread"));
		match shape {
			RulesOpen::Box(cap) => {
				assert!(thread.is_some(), "{label}: the thread does not come back beside a box");
				assert!(f32::from(rules.size.height) <= cap + 1., "{label}: the rules are past their cap {cap}");
			}
			RulesOpen::Whole(room) => {
				assert!(thread.is_none(), "{label}: the thread is drawn under rules that take the room");
				assert!((f32::from(region.size.height) - room).abs() <= 1., "{label}: the rules take {:?} of {room}", region.size.height);
			}
		}
		let _ = headless::picture(&mut cx, window, &label);
	}
}

/// Every move of the teacher's turn the thread must show folds open rules.
#[test]
fn the_teachers_turn_folds_open_rules() {
	let rules = rules_fixture(RULES_MAX);
	let started = SheetStudioView { running: Some(SharedString::from("m9")), ..rules_fixture(RULES_MAX) };
	let failed = SheetStudioView { error: Some(SharedString::from("The sheet did not build.")), ..rules_fixture(RULES_MAX) };
	let mut made = rules_fixture(RULES_MAX);
	let mut third = made.versions[1].clone();
	third.n = 3;
	made.versions.push(third);
	let mut asked = approval_fixture();
	asked.running = None;
	asked.rules = rules.rules.clone();
	for (what, next) in [("a send starting", started), ("a failure", failed), ("a new version", made), ("a new question", asked)] {
		let (mut cx, window, frame) = open_studio_sized(720., HEIGHT, rules_fixture(RULES_MAX), sample_pages_png(), Some(sample_pointed()));
		let sheet = cx.update(|cx| frame.read(cx).cheat_sheet().clone());
		toggle_rules(&mut cx, window);
		assert!(rules_shown(&mut cx, window), "the rules open before {what}");
		cx.update(|cx| sheet.update(cx, |page, cx| page.set_fixture(next, sample_pages_png(), Some(sample_pointed()), cx)));
		settle(&mut cx, window);
		assert!(!rules_shown(&mut cx, window), "{what} folds the rules");
	}
}

#[test]
fn cheat_sheet_service_round_trip_loads_and_removes_rules() {
	let dir = std::env::temp_dir().join(format!("gs-app-cheat-sheet-test-{}", gs_base::ids::uuid()));
	for folder in ["data", "home", "tmp"] {
		std::fs::create_dir_all(dir.join(folder)).unwrap();
	}
	let root = std::fs::canonicalize(&dir).unwrap();
	let app = gs_services::App::new(Paths::new(root.join("data"), root.join("home"), root.join("tmp"), root.clone()), None);

	let space = app.stores.spaces.create_space(&json!({ "name": "Probability" })).unwrap();
	let space_id = space["id"].as_str().unwrap().to_owned();
	let deadline = add_space_deadline(&app, &space_id, &json!({ "kind": "exam", "name": "Midterm 1", "date": "2026-11-25" })).unwrap();
	let deadline_id = deadline["id"].as_str().unwrap().to_owned();

	let (sheet, _) = with_rules(&new_cheat_sheet(&deadline_id, "2026-11-12T10:00:00Z"), &["Keep formulas boxed".to_owned()], "2026-11-12T10:00:00Z");
	app.stores.cheat_sheets.write_cheat_sheet(&space_id, &sheet).unwrap();

	let rt = tokio::runtime::Runtime::new().unwrap();
	let loaded = rt.block_on(load_studio(&app, &deadline_id)).expect("load_studio");
	assert_eq!(loaded.deadline_name.as_ref(), "Midterm 1");
	assert_eq!(loaded.rules.len(), 1);
	assert_eq!(loaded.rules[0].text.as_ref(), "Keep formulas boxed");

	remove_sheet_rule(&app, &space_id, &deadline_id, "Keep formulas boxed").expect("remove rule");
	let after = rt.block_on(load_studio(&app, &deadline_id)).expect("reload");
	assert!(after.rules.is_empty());

	let _ = std::fs::remove_dir_all(&dir);
}
