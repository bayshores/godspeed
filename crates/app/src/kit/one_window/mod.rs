//! Shared One Window layout shell and column widgets used by both Space and Home:
//! 3-column layout (`296 px` collapsible left column, elevated `flex_1` middle sheet with `2 px`
//! space bottom accent line on dark, `368 px` collapsible right column), 2-column layout (`>= 960 px`
//! with the left column folded into the drawer and right column kept at `368 px`), plus single-column
//! stacking for overview pages narrower than `TWO_COL_AT`.

pub(crate) mod chats_rail;
pub(crate) mod files_column;
pub(crate) mod middle_sheet;
pub(crate) mod right_column;
pub(crate) mod right_file;
pub(crate) mod right_plan;
pub(crate) mod right_switcher;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Pixels, ScrollHandle, TestSupportExt as _, Window, div, px};

use crate::kit::corner_room;
use crate::kit::scroll_edges::{EndRoom, with_edge_fades_past};
use crate::kit::{reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::look::compose::Room;
use crate::motion::{self, Travel};

/// Left column width (`Chats and files` on Space and Home).
pub(crate) const LEFT_COL_W: f32 = 296.;
/// Right column width in both 3-column (`>= 1340 px`) and 2-column (`960..1339 px`) rooms so
/// `Plan`, `File`, and `Deadlines` sheets never re-wrap across breakpoints.
pub(crate) const RIGHT_COL_W: f32 = 368.;
/// Horizontal gap between adjacent columns in the workspace.
pub(crate) const COL_GAP: f32 = 16.;
/// Minimum room width for the full 3-column workspace; below this the left column lives in the drawer.
pub(crate) const THREE_COL_AT: f32 = 1340.;
/// Minimum room width for the 2-column workspace (middle + right); below this overview pages stack.
pub(crate) const TWO_COL_AT: f32 = 960.;
/// Horizontal scroll body padding (`px(28.)` on each side) inside a chat's middle sheet.
pub(crate) const INLINE_BODY_PAD_X: f32 = 56.;
/// Outer padding around `three_column_shell` (`p(px(12.))` on each side).
const SHELL_PAD_X: f32 = 24.;

/// Computes the effective page room width (excluding the right teacher strip and any docked
/// Activity panel) so every 3-column decision agrees across `Frame`, `frame.rs`, and `progress.rs`.
pub(crate) fn effective_page_width(viewport_w: Pixels, activity_open: bool, activity_width: Option<f32>, cx: &App) -> Pixels {
	let tokens = &cx.look().tokens;
	let page_room = (viewport_w - tokens.size.strip_w).max(px(0.));
	if !activity_open {
		return page_room;
	}
	let beside = activity_width.map(px).unwrap_or(tokens.size.activity);
	match crate::pages::activity::ActivityRoom::of(page_room, beside, px(0.)) {
		crate::pages::activity::ActivityRoom::Beside { page } => page,
		crate::pages::activity::ActivityRoom::TakesPage => px(0.),
	}
}

/// True when `page_room_w` is wide enough for the 3-column workspace layout.
pub(crate) fn fits_three_columns(page_room_w: Pixels) -> bool {
	page_room_w >= px(THREE_COL_AT)
}

/// True when `page_room_w` is wide enough for the 2-column workspace layout (middle + right).
pub(crate) fn fits_two_columns(page_room_w: Pixels) -> bool {
	page_room_w >= px(TWO_COL_AT)
}

/// Computes the available inner content width inside a chat's middle sheet so cards never clip
/// horizontally across 640-1440+ px windows.
pub(crate) fn middle_inner_width(room: Room, left_open: bool, right_open: bool) -> f32 {
	let room_w = f32::from(room.size.width);
	let right_w = if right_open { RIGHT_COL_W + COL_GAP } else { 0. };
	let sheet_w = if fits_three_columns(room.size.width) {
		let left_w = if left_open { LEFT_COL_W + COL_GAP } else { 0. };
		room_w - SHELL_PAD_X - left_w - right_w
	} else if room_w >= TWO_COL_AT {
		room_w - SHELL_PAD_X - right_w
	} else {
		room_w - SHELL_PAD_X
	};
	(sheet_w - INLINE_BODY_PAD_X).max(240.)
}

/// Inputs for the 3-column One Window workspace shell.
pub(crate) struct ThreeColSpec {
	/// Namespace key for animating collapsible side columns (`"space"`, `"home"`, or `"lesson"`).
	pub(crate) id: &'static str,
	pub(crate) room: Room,
	/// Optional outer max width when centered without a left column.
	pub(crate) max_w: Option<Pixels>,
	/// Whether the left column is currently open (slides smoothly to 0 in `220 ms` when false).
	pub(crate) left_open: bool,
	/// Whether the right column is currently open (slides smoothly to 0 in `220 ms` when false).
	pub(crate) right_open: bool,
	pub(crate) left: Option<AnyElement>,
	pub(crate) middle: AnyElement,
	pub(crate) right: Option<AnyElement>,
}

fn stacked_shell(spec: ThreeColSpec, window: &mut Window, cx: &mut App) -> AnyElement {
	let scroll = window
		.use_keyed_state(ElementId::Name(format!("ow-stack-scroll:{}", spec.id).into()), cx, |_, _| ScrollHandle::new())
		.read(cx)
		.clone();
	let page_bg = cx.look().tokens.surface.page;
	let side_pad = px(SHELL_PAD_X / 2.);
	let corner_h = corner_room::height(cx);
	let stack = v_flex()
		.w_full()
		.px(side_pad)
		.pt(px(12.))
		.pb(px(48.) + corner_h)
		.gap(px(16.))
		.child(spec.middle)
		.children(spec.right);
	let room = EndRoom { top: px(0.), bottom: corner_h };
	let scroller = div()
		.id(reg(&format!("scroll:{}:{}", spec.id, spec.room.width.name())))
		.size_full()
		.overflow_y_scroll()
		.track_scroll(&scroll)
		.child(stack)
		.test_support();
	with_edge_fades_past(scroller, &scroll, page_bg, room).size_full().into_any_element()
}

fn glide_left_slot(id: &'static str, open: bool, left: Option<AnyElement>, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let moves = &cx.look().moves;
	let mv = if open { moves.activity.width } else { moves.column_close };
	let target_w: Pixels = if left.is_some() && open { px(LEFT_COL_W) } else { px(0.) };
	let anim_w = window.with_element_namespace(format!("ow-left:{id}"), |window| motion::to("width", target_w, mv, Travel::Place, window, cx));
	let shown_w = f32::from(anim_w).clamp(0., LEFT_COL_W);
	let share = shown_w / LEFT_COL_W;
	if shown_w <= 0.5 {
		return None;
	}
	let el = left?;
	let sliding = shown_w < LEFT_COL_W - 0.5;
	let inner = div().w(px(LEFT_COL_W)).when(sliding, |d| d.ml(px(shown_w - LEFT_COL_W))).h_full().flex_none().child(el);
	let content: AnyElement = if sliding {
		div()
			.id(ElementId::Name(format!("glide:ow-left:{id}").into()))
			.size_full()
			.overflow_hidden()
			.child(inner)
			.test_support()
			.into_any_element()
	} else {
		inner.into_any_element()
	};
	let clip = div()
		.id(reg_fills(&format!("ow:{id}:left"), "left column fills window height beside the center sheet"))
		.w(px(shown_w))
		.h_full()
		.flex_none()
		.overflow_hidden()
		.child(content)
		.test_support();
	let wrapped = h_flex().flex_none().h_full().child(clip).child(div().w(px(COL_GAP * share)).flex_none());
	Some(if open && !sliding { wrapped } else { motion::inert(wrapped) }.into_any_element())
}

fn glide_right_slot(id: &'static str, open: bool, right: Option<AnyElement>, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let moves = &cx.look().moves;
	let mv = if open { moves.activity.width } else { moves.column_close };
	let target_share: f32 = if right.is_some() && open { 1. } else { 0. };
	let raw_share = window
		.with_element_namespace(format!("ow-right:{id}"), |window| motion::to("width", target_share, mv, Travel::Place, window, cx))
		.clamp(0., 1.);
	let right_share = if raw_share >= 0.999 { 1. } else if raw_share <= 0.001 { 0. } else { raw_share };
	if right_share <= 0.001 {
		return None;
	}
	let el = right?;
	let sliding = right_share < 1.;
	let inner = div().w(px(RIGHT_COL_W)).h_full().flex_none().child(el);
	let content: AnyElement = if sliding {
		div()
			.id(ElementId::Name(format!("glide:ow-right:{id}").into()))
			.size_full()
			.overflow_hidden()
			.child(inner)
			.test_support()
			.into_any_element()
	} else {
		inner.into_any_element()
	};
	let clip = div()
		.id(reg_fills(&format!("ow:{id}:right"), "right column fills window height beside the center sheet"))
		.w(px(RIGHT_COL_W * right_share))
		.h_full()
		.flex_none()
		.overflow_hidden()
		.child(content)
		.test_support();
	let wrapped = h_flex().flex_none().h_full().ml(px(COL_GAP * right_share)).child(clip);
	Some(if !open || sliding { motion::inert(wrapped) } else { wrapped }.into_any_element())
}

/// Renders the workspace shell:
/// - `>= 1340 px`: 3 columns (`left` `296 px` gliding in `220 ms`, `middle`, `right` `368 px` gliding in `220 ms`)
/// - `960..1339 px`: 2 columns (`left` in the `⌘B` drawer, `middle`, `right` `368 px` gliding in `220 ms`)
/// - `< 960 px`: single stacked vertical scroll for overview pages (`middle` above `right`)
pub(crate) fn three_column_shell(spec: ThreeColSpec, window: &mut Window, cx: &mut App) -> AnyElement {
	if !fits_two_columns(spec.room.size.width) {
		return stacked_shell(spec, window, cx);
	}
	let three_col = fits_three_columns(spec.room.size.width);
	let left_slot = three_col.then(|| glide_left_slot(spec.id, spec.left_open, spec.left, window, cx)).flatten();
	let right_slot = glide_right_slot(spec.id, spec.right_open, spec.right, window, cx);

	let middle_slot = div()
		.id(reg_fills(&format!("ow:{}:middle", spec.id), "center sheet fills workspace width and height between side columns"))
		.flex_1()
		.min_w_0()
		.h_full()
		.child(spec.middle)
		.test_support();

	h_flex()
		.id(reg_fills(&format!("ow:{}:{}", spec.id, spec.room.width.name()), "One Window workspace fills canvas under top bar"))
		.size_full()
		.when_some(spec.max_w, |d, w| d.max_w(w).mx_auto())
		.p(px(12.))
		.items_stretch()
		.children(left_slot)
		.child(middle_slot)
		.children(right_slot)
		.test_support()
		.into_any_element()
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
	use std::collections::HashMap;
	use std::time::Duration;

	use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
	use gpui_kit::{AnyWindowHandle, Entity, HeadlessAppContext, SharedString, size};
	use gs_base::clock;
	use gs_base::time::{DAY_MS, HOUR_MS, iso};
	use gs_core::contracts::chat::ChatKind;
	use gs_core::spaces::today_note::local_day;
	use gs_json::json;

	use super::*;
	use crate::derive::search::LessonSummary;
	use crate::frame::Frame;
	use crate::headless;
	use crate::kit::ctl;
	use crate::pages::{Place, SpacePage};
	use crate::records::Read;
	use crate::records::agent_models::AgentModels;
	use crate::records::deadlines::Deadlines;
	use crate::records::feed::Snapshot;
	use crate::records::files::parse_space_file;
	use crate::records::lesson::{LessonPlan, LessonRecord};
	use crate::records::lesson_items::RecordItem;
	use crate::records::progress::{SpaceProgress, SpaceProgressExtras};
	use crate::records::spaces::Space;
	use crate::sound::SoundSettings;

	fn sample_snapshot() -> Snapshot {
		let now = clock::now_ms();
		let day = |offset: i64| local_day(now + offset * DAY_MS);
		let spaces = vec![
			Space::from_summary(&json!({ "id": "spc_prob", "name": "Probability", "color": 3, "linkedFolder": "/tmp/prob" })),
			Space::from_summary(&json!({ "id": "spc_os", "name": "Operating Systems", "color": 1, "linkedFolder": "/tmp/os" })),
		];
		let open_dl = [json!({ "id": "dl_mid", "spaceId": "spc_prob", "spaceName": "Probability", "name": "Midterm 2", "kind": "exam", "date": day(3) })];
		let files = vec![parse_space_file(&json!({
			"id": "f_l1", "name": "Lecture 04: Bayes Rule.pdf", "relPath": "Lecture 04: Bayes Rule.pdf",
			"kind": "lecture", "origin": "folder", "status": "ready", "addedAt": iso(now - HOUR_MS)
		}))];
		let prog = SpaceProgress::from_payload(&json!({
			"overall": { "counts": { "strong": 4, "shaky": 2, "weak": 1, "untested": 1 } },
			"files": [{}],
			"deadlines": [{ "id": "dl_mid", "date": day(3), "daysUntil": 3, "ready": 0.65 }]
		}))
		.with_record(None, None, SpaceProgressExtras { space_files: files, ..Default::default() });
		let mut progress = HashMap::new();
		progress.insert(SharedString::from("spc_prob"), Read::Ready(prog));
		progress.insert(SharedString::from("spc_os"), Read::Ready(SpaceProgress::default()));
		let lessons = vec![
			LessonSummary { id: "chat_sp".into(), title: "Bayes rule check".into(), space_id: Some("spc_prob".into()), updated_at: iso(now - HOUR_MS).into() },
			LessonSummary { id: "chat_home".into(), title: "General study plan".into(), space_id: None, updated_at: iso(now - 2 * HOUR_MS).into() },
		];
		Snapshot {
			spaces: Read::Ready(spaces),
			deadlines: Read::Ready(Deadlines::from_lists(&open_dl, &[], &[])),
			progress,
			no_space: Read::Ready(SpaceProgress::default()),
			teacher: Read::Ready("Quigley".into()),
			sounds: SoundSettings::default(),
			lessons: Read::Ready(lessons),
			models: AgentModels::default(),
		}
	}

	fn open_frame(w: f32, h: f32, place: Place) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
		let mut cx = headless::context();
		let (window, frame) = headless::open(&mut cx, size(px(w), px(h)), |window, cx| cx.new(|cx| Frame::fixed(sample_snapshot(), window, cx)));
		cx.update(|cx| frame.update(cx, |f, cx| f.open_at(place, cx)));
		settle(&mut cx, window);
		(cx, window, frame)
	}

	fn settle(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
		for _ in 0..8 {
			cx.run_until_parked();
			cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
			cx.background_executor.advance_clock(Duration::from_millis(80));
		}
		cx.run_until_parked();
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	}

	fn region_w(cx: &mut HeadlessAppContext, window: AnyWindowHandle, prefix: &str) -> Option<f32> {
		cx.update_window(window, |_, window, _| {
			window
				.elements()
				.into_iter()
				.find(|el| matches!(el.path().last(), Some(ElementId::Name(name)) if name.starts_with(prefix)))
				.map(|el| f32::from(el.bounds().size.width))
		})
		.unwrap()
	}

	fn shows(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) -> bool {
		cx.update_window(window, |_, window, _| window.try_find(id).is_some()).unwrap()
	}

	fn sample_chat_record(id: &str, title: &str, space_id: Option<&str>) -> LessonRecord {
		LessonRecord {
			id: SharedString::from(id.to_owned()),
			title: SharedString::from(title.to_owned()),
			space_id: space_id.map(|s| SharedString::from(s.to_owned())),
			deadline_id: None,
			kind: ChatKind::Chat,
			plan_running: false,
			plan: LessonPlan::default(),
			items: vec![
				RecordItem::Learner("Walk me through Bayes rule.".into(), Vec::new()),
				RecordItem::Teacher("Start with the joint probability P(A and B).".into()),
			],
			kept: Vec::new(),
			pending: None,
			stop: None,
			unstarted: false,
			teacher_spoke: true,
			posed_problem: false,
			open_problem: false,
			sheet_labels: HashMap::new(),
		}
	}

	/// A chat of a space with its record in place, in a window `w` by `h`.
	fn open_spaced_chat(w: f32, h: f32) -> (HeadlessAppContext, AnyWindowHandle, Entity<Frame>) {
		let (mut cx, window, frame) = open_frame(w, h, Place::SavedLesson("chat_sp".into()));
		cx.update(|cx| {
			let lesson = frame.read(cx).lesson().clone();
			lesson.update(cx, |p, cx| p.apply_record(sample_chat_record("chat_sp", "Bayes rule check", Some("spc_prob")), false, cx));
		});
		settle(&mut cx, window);
		(cx, window, frame)
	}

	#[test]
	fn right_column_glides_symmetrically_at_1440_and_stays_368_at_1100() {
		let (mut cx, window, _frame) = open_spaced_chat(1440., 900.);
		let lw = region_w(&mut cx, window, "reg:ow:lesson:left|").expect("left column open at 1440");
		let rw = region_w(&mut cx, window, "reg:ow:lesson:right|").expect("right column open at 1440");
		assert!((lw - LEFT_COL_W).abs() < 1.5, "expected left width {LEFT_COL_W}, got {lw}");
		assert!((rw - RIGHT_COL_W).abs() < 1.5, "expected right width {RIGHT_COL_W}, got {rw}");

		// Close right column via trailing button and verify smooth 220 ms mid-glide width.
		cx.update_window(window, |_, window, cx| window.click(ctl("head", "right-col"), cx)).unwrap();
		cx.background_executor.advance_clock(Duration::from_millis(110));
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		let mid_close = region_w(&mut cx, window, "reg:ow:lesson:right|").unwrap_or(0.);
		assert!(mid_close > 15. && mid_close < RIGHT_COL_W - 15., "right column did not glide mid-close: {mid_close}");
		settle(&mut cx, window);
		assert!(region_w(&mut cx, window, "reg:ow:lesson:right|").is_none(), "right column should be omitted once closed");
		headless::picture(&mut cx, window, "p3-2a-chat-1440-right-closed");

		// Reopen via ToggleRightColumn shortcut (secondary-alt-b) and verify mid-open glide.
		cx.update_window(window, |_, window, cx| window.press("secondary-alt-b", cx)).unwrap();
		cx.background_executor.advance_clock(Duration::from_millis(110));
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		let mid_open = region_w(&mut cx, window, "reg:ow:lesson:right|").unwrap_or(0.);
		assert!(mid_open > 15. && mid_open < RIGHT_COL_W - 15., "right column did not glide mid-open: {mid_open}");
		settle(&mut cx, window);
		let rw_reopen = region_w(&mut cx, window, "reg:ow:lesson:right|").expect("right column reopened");
		assert!((rw_reopen - RIGHT_COL_W).abs() < 1.5, "expected reopened right width {RIGHT_COL_W}, got {rw_reopen}");

		// 2-column mode (1100 px -> 1072 effective width in 960..1339): left omitted, right stays 368 pt.
		let (mut cx2, win2, _) = open_spaced_chat(1100., 800.);
		assert!(region_w(&mut cx2, win2, "reg:ow:lesson:left|").is_none(), "left column should fold in 2-col mode at 1100");
		let rw2 = region_w(&mut cx2, win2, "reg:ow:lesson:right|").expect("right column stays open at 1100");
		assert!((rw2 - RIGHT_COL_W).abs() < 1.5, "2-col right width must stay {RIGHT_COL_W}, got {rw2}");
		assert!(shows(&mut cx2, win2, ctl("head", "file-tree")));
		assert!(shows(&mut cx2, win2, ctl("head", "right-col")));
		headless::picture(&mut cx2, win2, "p3-2a-chat-1100-twocol");
	}

	/// A space's page has no side columns: the bar's left key opens its Chats and files sheet, and
	/// it has no right column to toggle.
	#[test]
	fn a_spaces_page_has_no_side_columns() {
		let (mut cx, window, frame) = open_frame(1440., 900., Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
		assert!(region_w(&mut cx, window, "reg:ow:").is_none(), "a space's page draws no One Window shell");
		assert!(!shows(&mut cx, window, ctl("head", "right-col")));
		cx.update_window(window, |_, window, cx| window.press("secondary-b", cx)).unwrap();
		settle(&mut cx, window);
		assert!(cx.update(|cx| frame.read(cx).progress().read(cx).sheet_open()), "⌘B did not open the sheet on a space's page");
	}

	#[test]
	fn top_bar_handles_home_graph_hiding_and_wide_vs_narrow_chat_crumbs() {
		// Home at 1440: leading [◧] and trailing [◨] present, Graph hidden.
		let (mut cx, window, _) = open_frame(1440., 900., Place::Home);
		assert!(shows(&mut cx, window, ctl("head", "file-tree")));
		assert!(shows(&mut cx, window, ctl("head", "right-col")));
		assert!(!shows(&mut cx, window, ctl("head", "space-graph")), "Graph must hide on Home");
		headless::picture(&mut cx, window, "p3-2a-home-1440");

		// Spaced chat at 1440 (wide): Space tab lit with ⋮, no chat crumb, Graph shown.
		let (mut cx, window, _) = open_spaced_chat(1440., 900.);
		assert!(shows(&mut cx, window, ctl("head", "file-tree")));
		assert!(shows(&mut cx, window, ctl("head", "right-col")));
		assert!(shows(&mut cx, window, ctl("head", "space-graph")), "Graph should show on a spaced chat");
		assert!(shows(&mut cx, window, ctl("nav", "space-more-spc_prob")), "wide spaced chat keeps Space ⋮ menu");
		let in_top_bar = |cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId| -> bool {
			cx.update_window(window, |_, window, _| {
				let bar_bottom = window.find(reg("top-bar")).bounds().bottom();
				window.try_find(id).is_some_and(|el| el.bounds().bottom() <= bar_bottom)
			})
			.unwrap()
		};
		assert!(!in_top_bar(&mut cx, window, ctl("head", "title")), "wide chat must not cram title crumb into top bar");
		assert!(!in_top_bar(&mut cx, window, ctl("head", "more")), "wide chat must not cram lesson more into top bar");
		assert!(shows(&mut cx, window, ctl("head", "title")), "wide chat mounts title in sheet header");
		assert!(shows(&mut cx, window, ctl("head", "more")), "wide chat mounts More in sheet header");
		headless::picture(&mut cx, window, "p3-2a-lesson-wide-spaced-1440");

		// Unspaced Home chat at 1440 (wide): Home tab lit, no chat crumb in top bar, Graph hidden.
		let (mut cx, window, frame) = open_frame(1440., 900., Place::SavedLesson("chat_home".into()));
		cx.update(|cx| {
			let lesson = frame.read(cx).lesson().clone();
			lesson.update(cx, |p, cx| p.apply_record(sample_chat_record("chat_home", "General study plan", None), false, cx));
		});
		settle(&mut cx, window);
		assert!(!shows(&mut cx, window, ctl("head", "space-graph")), "Graph must hide on an unspaced Home chat");
		assert!(!in_top_bar(&mut cx, window, ctl("head", "title")), "wide Home chat must not cram title crumb into top bar");
		assert!(shows(&mut cx, window, ctl("head", "right-col")));
		headless::picture(&mut cx, window, "p3-2a-lesson-wide-home-1440");

		// Narrow spaced chat at 720 (< 960): chat title crumb + lesson More shown, right-col hidden.
		let (mut cx, window, _) = open_spaced_chat(720., 800.);
		assert!(shows(&mut cx, window, ctl("head", "title")), "narrow chat must keep title crumb in top bar");
		assert!(shows(&mut cx, window, ctl("head", "more")), "narrow chat must keep lesson More in top bar");
		assert!(!shows(&mut cx, window, ctl("head", "right-col")), "right-col toggle must hide under TWO_COL_AT");
		headless::picture(&mut cx, window, "p3-2a-lesson-narrow-720");
	}
}
