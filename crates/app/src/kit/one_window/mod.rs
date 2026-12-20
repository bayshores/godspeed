//! The layout of a chat in a space and the widgets of a space's lists: the chat's column at
//! reading width, and the right column (`368 px` at the usual text size), which shows while it has
//! something, in a room `>= 960 px` wide, the two centered together as one pair. The space's
//! sidebar (`kit::space_sidebar`) stands outside the page, at the window's left.

pub(crate) mod chats_rail;
pub(crate) mod file_row;
pub(crate) mod files_column;
mod made_list;
pub(crate) mod middle_sheet;
pub(crate) mod right_column;
pub(crate) mod right_file;
pub(crate) mod right_plan;
pub(crate) mod right_plan_resize;
mod right_plan_rows;
pub(crate) mod right_switcher;

use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Pixels, ScrollHandle, TestSupportExt as _, Window, div, px};

use crate::derive::chat_pair::{PairWidths, holds_sky_beside, leaving_widths, pair_height, pair_widths};
use crate::derive::graph::Rect;
use crate::kit::reg_fills;
use crate::look::ActiveLook as _;
use crate::look::compose::Room;
use crate::look::moves::Move;
use crate::look::quiet::{chat_least, chat_widest};
use crate::motion::{self, Travel, redraw_next_frame};

/// Right column width at the usual text size, the same in every room, so `Plan`, `File`, and
/// `Deadlines` sheets never re-wrap across breakpoints.
pub(crate) const RIGHT_COL_W: f32 = 368.;
/// Horizontal gap between the chat's column and the right column.
pub(crate) const COL_GAP: f32 = 16.;
/// Minimum room width for a chat's two columns (middle + right); below this the chat stands alone.
pub(crate) const TWO_COL_AT: f32 = 960.;
/// Outer padding around `chat_columns` on each side, which the space's sidebar keeps above and
/// below it too, so its glass stands level with the chat's.
pub(crate) const SHELL_PAD: f32 = 12.;
/// The slimmer outer padding of a chat's page under `TWO_COL_AT`, with nothing beside the page.
const SHELL_PAD_NARROW: f32 = 8.;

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

/// The padding around a chat's page `room_w` wide, with `beside` taken beside the page by the
/// sidebar: `SHELL_PAD` while the page fits two columns, and under that `SHELL_PAD_NARROW`, which
/// grows back with the sidebar so the chat's edges line up with the sidebar's as it slides. Across
/// `TWO_COL_AT` it glides from one to the other.
pub(crate) fn page_pad(room_w: Pixels, beside: Pixels, window: &mut Window, cx: &mut App) -> f32 {
	let mv = cx.look().moves.glide;
	let narrowed = motion::to("lesson:page-narrowed", if fits_two_columns(room_w, cx) { 0. } else { 1. }, mv, Travel::Place, window, cx);
	let narrow = (SHELL_PAD_NARROW + f32::from(beside).max(0.)).min(SHELL_PAD);
	SHELL_PAD - (SHELL_PAD - narrow) * narrowed.clamp(0., 1.)
}

/// How much of the right column's room shows this frame.
#[derive(Clone, Copy)]
pub(crate) struct RightRoom {
	/// Whether the column has something to show.
	open: bool,
	/// From 0, gone, to 1, whole.
	share: f32,
}

impl RightRoom {
	/// The room gliding whole in `220 ms` while the column has something (`open`), and shut once it
	/// has nothing.
	pub(crate) fn of(open: bool, window: &mut Window, cx: &mut App) -> RightRoom {
		let moves = &cx.look().moves;
		let mv = if open { moves.column_open } else { moves.column_close };
		let raw = window.with_element_namespace("ow-right:lesson", |window| motion::to("width", if open { 1. } else { 0. }, mv, Travel::Place, window, cx)).clamp(0., 1.);
		let share = if raw >= 0.999 { 1. } else if raw <= 0.001 { 0. } else { raw };
		RightRoom { open, share }
	}

	/// Whether any of its room shows, so the column is still drawn, on its way out too.
	pub(crate) fn shows(self) -> bool {
		self.share > 0.
	}

	/// Whether the column has something to show where it has room.
	pub(crate) fn open(self) -> bool {
		self.open
	}

	/// The widths of the chat's column and of the pair in `room` padded by `pad` on each side, with
	/// as much of this column as shows. Where the page holds the pair with a sky on each side, the
	/// chat narrows to keep them, gliding as the page crosses that width. In a page too narrow for
	/// the pair (not `wide`), while the column glides out, the chat keeps at least the width it last
	/// had beside it.
	pub(crate) fn pair(self, room: Room, pad: f32, wide: bool, window: &mut Window, cx: &mut App) -> PairWidths {
		let whole = right_col_w(cx) + COL_GAP;
		let right = whole * self.share;
		let (room, chat) = (f32::from(room.size.width) - 2. * pad, (chat_least(cx), chat_widest(cx)));
		let mv = cx.look().moves.glide;
		let keeps = wide && holds_sky_beside(room, pad, chat.0, whole);
		let (beside, sky) = window.with_element_namespace("ow-right:lesson", |window| {
			let sky = motion::to("sky-beside", if keeps { 1. } else { 0. }, mv, Travel::Place, window, cx).clamp(0., 1.);
			(window.use_keyed_state("chat-beside", cx, |_, _| chat.1), sky)
		});
		if !wide {
			return leaving_widths(room, chat.1, right, *beside.read(cx));
		}
		let widths = pair_widths(room, pad, chat, right, sky);
		beside.update(cx, |beside, _| *beside = widths.chat);
		widths
	}
}

/// How the right column reports its height need to `pair_tall`:
/// - `Whole`: an open file takes the whole room height.
/// - `Scroll`: `Deadlines` tab, measured from its scroll handle slack.
/// - `PlanNeeded`: `Plan` tab, exact height of non-map cards plus switcher and bottom pad (`None`
///   before first measurement, holding the prior target so tab switches never jump to `room_h`).
#[derive(Clone, Copy)]
pub(crate) enum RightHeight<'a> {
	Whole,
	Scroll(&'a ScrollHandle),
	PlanNeeded(Option<f32>),
}

/// Inputs for the layout of a chat in a space.
pub(crate) struct ChatColumns<'a> {
	pub(crate) room: Room,
	/// The page's padding on each side, from `page_pad`.
	pub(crate) pad: f32,
	/// The widths of the chat's column and of the pair, from `RightRoom::pair`.
	pub(crate) widths: PairWidths,
	/// Precomputed pair height from `pair_tall` (`None` on the unseen first measurement frame).
	pub(crate) tall: Option<f32>,
	pub(crate) middle: AnyElement,
	pub(crate) right_room: RightRoom,
	/// The right column, built while its room shows.
	pub(crate) right: Option<AnyElement>,
	/// The right column's scroll handle for `pair_glass` when `right_cards_h` is not explicit.
	pub(crate) right_scroll: Option<&'a ScrollHandle>,
	/// Explicit glass height of the right column's drawn cards on `RightTab::Plan` (includes the
	/// inline plan map's live occupied height so Space Sky stays clear from Frame 1 onward).
	pub(crate) right_cards_h: Option<f32>,
}

fn glide_right_slot(room: RightRoom, right: Option<AnyElement>, cx: &App) -> Option<AnyElement> {
	if !room.shows() {
		return None;
	}
	let el = right?;
	let RightRoom { open, share } = room;
	let sliding = share < 1.;
	let col_w = right_col_w(cx);
	let inner = div().w(px(col_w)).h_full().flex_none().child(el);
	let content: AnyElement = if sliding {
		div().id(ElementId::Name("glide:ow-right:lesson".into())).size_full().overflow_hidden().child(inner).test_support().into_any_element()
	} else {
		inner.into_any_element()
	};
	// Only its glide clips it, so while whole its cards' scrollbar shows in the gutter that hangs
	// past it.
	let slot = div()
		.id(reg_fills("ow:lesson:right", "right column takes the pair's height beside the chat"))
		.w(px(col_w * share))
		.h_full()
		.flex_none()
		.child(content)
		.test_support();
	let wrapped = h_flex().flex_none().h_full().ml(px(COL_GAP * share)).child(slot);
	Some(if !open || sliding { motion::inert(wrapped) } else { wrapped }.into_any_element())
}

/// How much of a scroller's room its content left empty at its last draw, below zero by as much as
/// it scrolls; none before it was laid out.
fn slack(handle: &ScrollHandle) -> Option<f32> {
	let room = handle.bounds().size.height;
	if room <= px(0.) {
		return None;
	}
	let last = handle.children_count().checked_sub(1);
	let content = match last {
		Some(last) => handle.bounds_for_item(last)?.bottom() - handle.bounds_for_item(0)?.top(),
		None => px(0.),
	};
	Some(f32::from(room - content))
}

/// What the pair's height keeps from frame to frame.
#[derive(Clone, Copy, Default)]
struct PairHeight {
	/// How tall the pair was drawn last.
	drawn: Option<f32>,
	/// Where it was headed: the room's whole height, or as tall as its columns need.
	target: Option<f32>,
	/// Whether it was headed for the room's whole height.
	whole: bool,
}

/// How tall the pair stands this frame, in a room `room` tall. The chat alone takes the whole
/// room; with the right column, the pair is as tall as its taller column needs, and glides there.
/// A pair that keeps the whole room follows the room at once as the window changes height. None
/// on the first frame of a chat that opens with its right column whole: it is drawn once unseen at
/// the room's height to be measured, and first shows at its own height.
pub(crate) fn pair_tall(
	chat_scroll: &ScrollHandle,
	right_height: RightHeight<'_>,
	right_room: RightRoom,
	room: f32,
	window: &mut Window,
	cx: &mut App,
) -> Option<f32> {
	let state = window.use_keyed_state("ow:lesson:pair-height", cx, |_, _| PairHeight::default());
	let PairHeight { drawn, target: last, whole: was_whole } = *state.read(cx);
	let measured = || {
		let d = drawn?;
		let chat = slack(chat_scroll)?;
		let right = match right_height {
			RightHeight::Whole => None,
			RightHeight::Scroll(handle) => Some(slack(handle)?),
			RightHeight::PlanNeeded(needed) => Some(d - needed?),
		};
		Some(pair_height(room, d, chat, right))
	};
	let target = if right_room.open { measured().or(last) } else { Some(room) };
	if target.is_none() && drawn.is_none() && right_room.share >= 1. {
		state.update(cx, |state, _| state.drawn = Some(room));
		redraw_next_frame(window);
		return None;
	}
	// Until both columns were measured once, the pair keeps the whole room, and glides from there.
	let target = target.unwrap_or(room);
	let whole = target >= room - 0.5;
	let mv = if whole && was_whole { Move::NONE } else { cx.look().moves.glide };
	let tall = motion::to("pair-height", target, mv, Travel::Place, window, cx).min(room);
	state.update(cx, |state, _| *state = PairHeight { drawn: Some(tall), target: Some(target), whole });
	Some(tall)
}

/// A chat in a space beside its right column: the chat's column at reading width, and the right
/// column (`368 px` at the usual text size) gliding in and out in `220 ms` as it gets or loses
/// something, or as the page crosses `TWO_COL_AT`, the two centered together. With the right
/// column, the pair is as tall as its taller column needs and stands in the middle of the room's
/// height. Also gives the glass it stands this frame, from the room's top left: the chat's column,
/// and the right column down to the end of its cards, or none on the unseen first frame before the
/// pair's height is measured.
pub(crate) fn chat_columns(spec: ChatColumns<'_>, cx: &App) -> (AnyElement, Option<Vec<Rect>>) {
	let widths = spec.widths;
	let room_h = f32::from(spec.room.size.height) - 2. * spec.pad;
	// A pair wider than the page, its right column leaving a window made much narrower at once,
	// keeps the chat in the page and lets the column go past the page's edge.
	let overflows = widths.pair > f32::from(spec.room.size.width) - 2. * spec.pad + 0.5;
	let tall = spec.tall;
	let glass = tall.map(|tall| pair_glass(&spec, (tall, overflows), spec.right_room.shows() && spec.right.is_some(), cx));
	let right_slot = glide_right_slot(spec.right_room, spec.right, cx);
	let middle_slot = div()
		.id(reg_fills("ow:lesson:middle", "chat's column takes the pair's height down to its writing row"))
		.w(px(widths.chat))
		.flex_none()
		.min_w_0()
		.h_full()
		.child(spec.middle)
		.test_support();
	// With no least size of its own, so no part of it is ever laid out at its narrowest.
	let pair = h_flex()
		.flex_none()
		.min_w_0()
		.min_h_0()
		.w(px(widths.pair))
		.h(px(tall.unwrap_or(room_h)))
		.when(tall.is_none(), |pair| pair.opacity(0.))
		.child(middle_slot)
		.children(right_slot);

	let page = h_flex()
		.id(reg_fills(&format!("ow:lesson:{}", spec.room.width.name()), "One Window workspace fills canvas under top bar"))
		.size_full()
		.p(px(spec.pad))
		.when(overflows, |page| page.overflow_hidden())
		.when(!overflows, |page| page.justify_center())
		.items_center()
		.child(pair)
		.test_support()
		.into_any_element();
	(page, glass)
}

/// The glass of a pair `tall` high, from the room's top left, at the room's left edge while it
/// `overflows`: the chat's column, and while the right column shows (`right`), that column down to
/// the end of its cards at their last draw.
fn pair_glass(spec: &ChatColumns<'_>, (tall, overflows): (f32, bool), right: bool, cx: &App) -> Vec<Rect> {
	let (room_w, room_h) = (f32::from(spec.room.size.width), f32::from(spec.room.size.height) - 2. * spec.pad);
	let widths = spec.widths;
	let x0 = if overflows { spec.pad } else { (room_w - widths.pair) / 2. };
	let y0 = spec.pad + (room_h - tall) / 2.;
	let mut glass = vec![Rect { x0, x1: x0 + widths.chat, y0, y1: y0 + tall }];
	if right {
		let share = spec.right_room.share;
		let left = x0 + widths.chat + COL_GAP * share;
		let cards = match spec.right_cards_h {
			Some(cards_h) => cards_h.min(tall),
			None => spec.right_scroll.and_then(slack).map_or(tall, |slack| tall - slack.max(0.)),
		};
		glass.push(Rect { x0: left, x1: left + right_col_w(cx) * share, y0, y1: y0 + cards });
	}
	glass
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
	fn right_column_shows_only_where_the_page_is_960_wide() {
		let (mut cx, window, _frame) = open_spaced_chat(1440., 900.);
		let sw = region_w(&mut cx, window, "reg:sidebar|").expect("sidebar open at 1440");
		let rw = region_w(&mut cx, window, "reg:ow:lesson:right|").expect("right column open at 1440");
		assert!((sw - cx.update(|cx| bounds(cx)).initial).abs() < 1.5, "expected sidebar width {}, got {sw}", cx.update(|cx| bounds(cx)).initial);
		assert!((rw - RIGHT_COL_W).abs() < 1.5, "expected right width {RIGHT_COL_W}, got {rw}");

		// At 1200 the open sidebar leaves the page under 960, so the chat stands alone, with no right
		// column.
		let (mut cx2, win2, _) = open_spaced_chat(1200., 800.);
		assert!(region_w(&mut cx2, win2, "reg:sidebar|").is_some(), "the sidebar stands beside the page at 1200");
		assert!(region_w(&mut cx2, win2, "reg:ow:lesson:right|").is_none(), "a page under 960 has no right column");
		headless::save_picture(&mut cx2, win2, "p3-2a-chat-1200-sidebar");

		// Closing the sidebar gives the page the window's width, and the chat its right column at 368.
		cx2.update_window(win2, |_, window, cx| window.press("secondary-b", cx)).unwrap();
		settle(&mut cx2, win2);
		assert!(region_w(&mut cx2, win2, "reg:sidebar|").is_none(), "⌘B did not close the sidebar");
		let rw2 = region_w(&mut cx2, win2, "reg:ow:lesson:right|").expect("right column shows once the page is 1200 wide");
		assert!((rw2 - RIGHT_COL_W).abs() < 1.5, "right width must stay {RIGHT_COL_W}, got {rw2}");
		assert!(shows(&mut cx2, win2, ctl("head", "sidebar")));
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
		// made: no sidebar key and no Graph.
		let mut cx = headless::context();
		let no_space = Snapshot { spaces: Read::Ready(Vec::new()), ..sample_snapshot() };
		let (window, frame) = headless::open(&mut cx, size(px(1440.), px(900.)), |window, cx| cx.new(|cx| Frame::fixed(no_space, window, cx)));
		cx.update(|cx| frame.update(cx, |f, cx| f.open_at(Place::NewSpace, cx)));
		settle(&mut cx, window);
		assert!(!shows(&mut cx, window, ctl("head", "sidebar")));
		assert!(!shows(&mut cx, window, ctl("head", "space-graph")), "Graph must hide on the \"+\" page");

		// Spaced chat at 1440 (wide): Space tab lit with ⋮, no chat crumb, Graph shown.
		let (mut cx, window, _) = open_spaced_chat(1440., 900.);
		assert!(shows(&mut cx, window, ctl("head", "sidebar")));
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
		assert!(region_w(&mut cx, window, "reg:ow:lesson:right|").is_none());
		assert!(!shows(&mut cx, window, ElementId::Name("txt:top-bar:crumb-sep".into())), "with no tab before it, the crumb has no \"›\"");
		headless::save_picture(&mut cx, window, "p3-2a-lesson-wide-unsorted-1440");

		// Narrow spaced chat at 720 (< 960): chat title crumb + lesson More shown, no right column.
		let (mut cx, window, _) = open_spaced_chat(720., 800.);
		assert!(shows(&mut cx, window, ctl("head", "title")), "narrow chat must keep title crumb in top bar");
		assert!(shows(&mut cx, window, ctl("head", "more")), "narrow chat must keep lesson More in top bar");
		assert!(region_w(&mut cx, window, "reg:ow:lesson:right|").is_none(), "the right column must hide under TWO_COL_AT");
		headless::save_picture(&mut cx, window, "p3-2a-lesson-narrow-720");
	}
}
