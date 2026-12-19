//! The layout of a chat in a space and the widgets of a space's lists: the elevated `flex_1`
//! middle sheet beside the collapsible right column (`368 px` at the usual text size), in a room
//! `>= 960 px` wide. The space's sidebar (`kit::space_sidebar`) stands outside the page, at the
//! window's left.

pub(crate) mod chats_rail;
pub(crate) mod file_row;
pub(crate) mod files_column;
mod made_list;
pub(crate) mod middle_sheet;
pub(crate) mod right_column;
pub(crate) mod right_file;
mod right_file_pdf;
pub(crate) mod right_plan;
pub(crate) mod right_switcher;

use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Pixels, TestSupportExt as _, Window, div, px};

use crate::kit::reg_fills;
use crate::look::ActiveLook as _;
use crate::look::compose::Room;
use crate::motion::{self, Travel};

/// Right column width at the usual text size, the same in every room, so `Plan`, `File`, and
/// `Deadlines` sheets never re-wrap across breakpoints.
pub(crate) const RIGHT_COL_W: f32 = 368.;
/// Horizontal gap between the middle sheet and the right column.
pub(crate) const COL_GAP: f32 = 16.;
/// Minimum room width for a chat's two columns (middle + right); below this the chat stands alone.
pub(crate) const TWO_COL_AT: f32 = 960.;
/// Horizontal scroll body padding (`px(28.)` on each side) inside a chat's middle sheet.
pub(crate) const INLINE_BODY_PAD_X: f32 = 56.;
/// Outer padding around `chat_columns` (`p(px(12.))` on each side).
const SHELL_PAD_X: f32 = 24.;

/// The right column's width: `RIGHT_COL_W`, wider by as much as a larger text size grows its words,
/// so its sheets wrap as they do at the usual size.
pub(crate) fn right_col_w(cx: &App) -> f32 {
	cx.look().tokens.widen(RIGHT_COL_W)
}

/// True when `page_room_w` is wide enough for a chat's two columns (middle + right), both as wide
/// as a larger text size grows them.
pub(crate) fn fits_two_columns(page_room_w: Pixels, cx: &App) -> bool {
	cx.look().tokens.laid_width(f32::from(page_room_w)) >= TWO_COL_AT
}

/// Computes the available inner content width inside a chat's middle sheet so cards never clip
/// horizontally, whatever the room.
pub(crate) fn middle_inner_width(room: Room, right_open: bool, cx: &App) -> f32 {
	let room_w = f32::from(room.size.width);
	let right_w = if right_open { right_col_w(cx) + COL_GAP } else { 0. };
	(room_w - SHELL_PAD_X - right_w - INLINE_BODY_PAD_X).max(240.)
}

/// Inputs for the layout of a chat in a space.
pub(crate) struct ChatColumns {
	pub(crate) room: Room,
	/// Whether the right column is currently open (slides smoothly to 0 in `220 ms` when false).
	pub(crate) right_open: bool,
	pub(crate) middle: AnyElement,
	pub(crate) right: Option<AnyElement>,
}

fn glide_right_slot(open: bool, right: Option<AnyElement>, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let moves = &cx.look().moves;
	let mv = if open { moves.column_open } else { moves.column_close };
	let target_share: f32 = if right.is_some() && open { 1. } else { 0. };
	let raw_share = window.with_element_namespace("ow-right:lesson", |window| motion::to("width", target_share, mv, Travel::Place, window, cx)).clamp(0., 1.);
	let right_share = if raw_share >= 0.999 { 1. } else if raw_share <= 0.001 { 0. } else { raw_share };
	if right_share <= 0.001 {
		return None;
	}
	let el = right?;
	let sliding = right_share < 1.;
	let col_w = right_col_w(cx);
	let inner = div().w(px(col_w)).h_full().flex_none().child(el);
	let content: AnyElement = if sliding {
		div().id(ElementId::Name("glide:ow-right:lesson".into())).size_full().overflow_hidden().child(inner).test_support().into_any_element()
	} else {
		inner.into_any_element()
	};
	let clip = div()
		.id(reg_fills("ow:lesson:right", "right column fills window height beside the center sheet"))
		.w(px(col_w * right_share))
		.h_full()
		.flex_none()
		.overflow_hidden()
		.child(content)
		.test_support();
	let wrapped = h_flex().flex_none().h_full().ml(px(COL_GAP * right_share)).child(clip);
	Some(if !open || sliding { motion::inert(wrapped) } else { wrapped }.into_any_element())
}

/// A chat in a space, in a room `>= TWO_COL_AT` wide: the middle sheet, and the right column
/// (`368 px` at the usual text size) gliding open and closed in `220 ms`.
pub(crate) fn chat_columns(spec: ChatColumns, window: &mut Window, cx: &mut App) -> AnyElement {
	let right_slot = glide_right_slot(spec.right_open, spec.right, window, cx);
	let middle_slot = div()
		.id(reg_fills("ow:lesson:middle", "center sheet fills workspace width and height beside the right column"))
		.flex_1()
		.min_w_0()
		.h_full()
		.child(spec.middle)
		.test_support();

	h_flex()
		.id(reg_fills(&format!("ow:lesson:{}", spec.room.width.name()), "One Window workspace fills canvas under top bar"))
		.size_full()
		.p(px(12.))
		.items_stretch()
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
	use crate::kit::space_sidebar::bounds;
	use crate::kit::{ctl, reg};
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
			LessonSummary { id: "chat_sp".into(), title: "Bayes rule check".into(), space_id: Some("spc_prob".into()), updated_at: iso(now - HOUR_MS).into(), folder: None },
			LessonSummary { id: "chat_loose".into(), title: "General study plan".into(), space_id: None, updated_at: iso(now - 2 * HOUR_MS).into(), folder: None },
		];
		Snapshot {
			spaces: Read::Ready(spaces),
			deadlines: Read::Ready(Deadlines::from_lists(&open_dl, &[], &[])),
			progress,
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
			must_answer_first: false,
			plan: LessonPlan::default(),
			items: vec![
				RecordItem::Learner("Walk me through Bayes rule.".into(), Vec::new()),
				RecordItem::Teacher("Start with the joint probability P(A and B).".into()),
			],
			kept: Vec::new(),
			pending: None,
			at_end: false,
			unstarted: false,
			teacher_spoke: true,
			after_give_up: false,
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
	fn right_column_glides_symmetrically_at_1440_and_shows_only_where_the_page_is_960_wide() {
		let (mut cx, window, _frame) = open_spaced_chat(1440., 900.);
		let sw = region_w(&mut cx, window, "reg:sidebar|").expect("sidebar open at 1440");
		let rw = region_w(&mut cx, window, "reg:ow:lesson:right|").expect("right column open at 1440");
		assert!((sw - cx.update(|cx| bounds(cx)).initial).abs() < 1.5, "expected sidebar width {}, got {sw}", cx.update(|cx| bounds(cx)).initial);
		assert!((rw - RIGHT_COL_W).abs() < 1.5, "expected right width {RIGHT_COL_W}, got {rw}");

		// Close right column via trailing button and verify smooth 220 ms mid-glide width.
		cx.update_window(window, |_, window, cx| window.click(ctl("head", "right-col"), cx)).unwrap();
		cx.background_executor.advance_clock(Duration::from_millis(110));
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		let mid_close = region_w(&mut cx, window, "reg:ow:lesson:right|").unwrap_or(0.);
		assert!(mid_close > 15. && mid_close < RIGHT_COL_W - 15., "right column did not glide mid-close: {mid_close}");
		settle(&mut cx, window);
		assert!(region_w(&mut cx, window, "reg:ow:lesson:right|").is_none(), "right column should be omitted once closed");
		headless::save_picture(&mut cx, window, "p3-2a-chat-1440-right-closed");

		// Reopen via ToggleRightColumn shortcut (secondary-alt-b) and verify mid-open glide.
		cx.update_window(window, |_, window, cx| window.press("secondary-alt-b", cx)).unwrap();
		cx.background_executor.advance_clock(Duration::from_millis(110));
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		let mid_open = region_w(&mut cx, window, "reg:ow:lesson:right|").unwrap_or(0.);
		assert!(mid_open > 15. && mid_open < RIGHT_COL_W - 15., "right column did not glide mid-open: {mid_open}");
		settle(&mut cx, window);
		let rw_reopen = region_w(&mut cx, window, "reg:ow:lesson:right|").expect("right column reopened");
		assert!((rw_reopen - RIGHT_COL_W).abs() < 1.5, "expected reopened right width {RIGHT_COL_W}, got {rw_reopen}");

		// At 1200 the open sidebar leaves the page under 960, so the chat stands alone, with no right
		// column and no key for one.
		let (mut cx2, win2, _) = open_spaced_chat(1200., 800.);
		assert!(region_w(&mut cx2, win2, "reg:sidebar|").is_some(), "the sidebar stands beside the page at 1200");
		assert!(region_w(&mut cx2, win2, "reg:ow:lesson:right|").is_none(), "a page under 960 has no right column");
		assert!(!shows(&mut cx2, win2, ctl("head", "right-col")));
		headless::save_picture(&mut cx2, win2, "p3-2a-chat-1200-sidebar");

		// Closing the sidebar gives the page the window's width, and the chat its right column at 368.
		cx2.update_window(win2, |_, window, cx| window.press("secondary-b", cx)).unwrap();
		settle(&mut cx2, win2);
		assert!(region_w(&mut cx2, win2, "reg:sidebar|").is_none(), "⌘B did not close the sidebar");
		let rw2 = region_w(&mut cx2, win2, "reg:ow:lesson:right|").expect("right column shows once the page is 1200 wide");
		assert!((rw2 - RIGHT_COL_W).abs() < 1.5, "right width must stay {RIGHT_COL_W}, got {rw2}");
		assert!(shows(&mut cx2, win2, ctl("head", "sidebar")));
		assert!(shows(&mut cx2, win2, ctl("head", "right-col")));
		headless::save_picture(&mut cx2, win2, "p3-2a-chat-1200-twocol");
	}

	/// One key, one sidebar: on a space's page and in a chat, in a wide window and a narrow one, the
	/// bar's first key and `⌘B` show the same panel and take it away again.
	#[test]
	fn the_bars_first_key_opens_the_same_sidebar_on_every_page_of_a_space() {
		let space = || Place::Space { id: "spc_prob".into(), page: SpacePage::Progress };
		for (width, in_chat) in [(1440., false), (1440., true), (800., false), (800., true)] {
			let (mut cx, window, _frame) = if in_chat { open_spaced_chat(width, 900.) } else { open_frame(width, 900., space()) };
			let what = format!("at {width}, in a chat: {in_chat}");
			// Beside the page it starts open; over the page it starts closed.
			let beside = width > 1100.;
			assert_eq!(region_w(&mut cx, window, "reg:sidebar|").is_some(), beside, "{what}");
			cx.update_window(window, |_, window, cx| window.click(ctl("head", "sidebar"), cx)).unwrap();
			settle(&mut cx, window);
			assert_eq!(region_w(&mut cx, window, "reg:sidebar|").is_some(), !beside, "the key did not turn the sidebar, {what}");
			cx.update_window(window, |_, window, cx| window.press("secondary-b", cx)).unwrap();
			settle(&mut cx, window);
			let shown = region_w(&mut cx, window, "reg:sidebar|");
			assert_eq!(shown.is_some(), beside, "⌘B did not turn the sidebar back, {what}");
			if !beside {
				// Over the page, Esc closes it.
				cx.update_window(window, |_, window, cx| window.press("secondary-b", cx)).unwrap();
				settle(&mut cx, window);
				let over = region_w(&mut cx, window, "reg:sidebar|").expect("the sidebar opens over a narrow page");
				assert!((over - cx.update(|cx| bounds(cx)).initial).abs() < 1.5, "the sidebar is {over} wide over the page, {what}");
				assert!(shows(&mut cx, window, ctl("sidebar", "new-chat")), "the sidebar lists the space's chats, {what}");
				cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
				settle(&mut cx, window);
				assert!(region_w(&mut cx, window, "reg:sidebar|").is_none(), "Esc did not close the sidebar, {what}");
			} else {
				assert!((shown.unwrap_or(0.) - cx.update(|cx| bounds(cx)).initial).abs() < 1.5, "the sidebar is not its width beside the page, {what}");
				assert!(shows(&mut cx, window, ctl("sidebar", "new-chat")), "the sidebar lists the space's chats, {what}");
			}
		}
	}

	#[test]
	fn top_bar_handles_the_plus_page_graph_hiding_and_wide_vs_narrow_chat_crumbs() {
		// The "+" page at 1440, which shows only while no space is open and its new space is being
		// made: no column toggles and no Graph.
		let mut cx = headless::context();
		let no_space = Snapshot { spaces: Read::Ready(Vec::new()), ..sample_snapshot() };
		let (window, frame) = headless::open(&mut cx, size(px(1440.), px(900.)), |window, cx| cx.new(|cx| Frame::fixed(no_space, window, cx)));
		cx.update(|cx| frame.update(cx, |f, cx| f.open_at(Place::NewSpace, cx)));
		settle(&mut cx, window);
		assert!(!shows(&mut cx, window, ctl("head", "sidebar")));
		assert!(!shows(&mut cx, window, ctl("head", "right-col")));
		assert!(!shows(&mut cx, window, ctl("head", "space-graph")), "Graph must hide on the \"+\" page");

		// Spaced chat at 1440 (wide): Space tab lit with ⋮, no chat crumb, Graph shown.
		let (mut cx, window, _) = open_spaced_chat(1440., 900.);
		assert!(shows(&mut cx, window, ctl("head", "sidebar")));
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
		headless::save_picture(&mut cx, window, "p3-2a-lesson-wide-spaced-1440");

		// A chat in no space at 1440: no tab, its title and More in the top bar as on a narrow window,
		// no Graph and no right column.
		let (mut cx, window, frame) = open_frame(1440., 900., Place::SavedLesson("chat_loose".into()));
		cx.update(|cx| {
			let lesson = frame.read(cx).lesson().clone();
			lesson.update(cx, |p, cx| p.apply_record(sample_chat_record("chat_loose", "General study plan", None), false, cx));
		});
		settle(&mut cx, window);
		assert!(!shows(&mut cx, window, ctl("head", "space-graph")), "Graph must hide on a chat in no space");
		assert!(in_top_bar(&mut cx, window, ctl("head", "title")), "a chat in no space keeps its title in the top bar");
		assert!(in_top_bar(&mut cx, window, ctl("head", "more")), "a chat in no space keeps its More in the top bar");
		assert!(!shows(&mut cx, window, ctl("head", "right-col")));
		assert!(!shows(&mut cx, window, ElementId::Name("txt:top-bar:crumb-sep".into())), "with no tab before it, the crumb has no \"›\"");
		headless::save_picture(&mut cx, window, "p3-2a-lesson-wide-unsorted-1440");

		// Narrow spaced chat at 720 (< 960): chat title crumb + lesson More shown, right-col hidden.
		let (mut cx, window, _) = open_spaced_chat(720., 800.);
		assert!(shows(&mut cx, window, ctl("head", "title")), "narrow chat must keep title crumb in top bar");
		assert!(shows(&mut cx, window, ctl("head", "more")), "narrow chat must keep lesson More in top bar");
		assert!(!shows(&mut cx, window, ctl("head", "right-col")), "right-col toggle must hide under TWO_COL_AT");
		headless::save_picture(&mut cx, window, "p3-2a-lesson-narrow-720");
	}
}
