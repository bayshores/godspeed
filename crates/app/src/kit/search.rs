//! Search: the sheet under the top bar's magnifier. A field, then the chats whose titles match,
//! grouped under their space's name, each with its day at the row's end. The Menu's Unsorted chats
//! opens it holding only the chats in no space. One row is lit at a time,
//! by the pointer or by Up and Down, with the menu's cursor and row; Return opens it. The field
//! keeps the keys, so the rows are not stops of the Tab order. The chats are ranked once each time
//! the typed words or the chat list change, never while the sheet draws. When the chats listed or
//! the words that say there is none change, the old ones fade out as the new ones fade in in the
//! same place, so no frame is empty and nothing pops. A row answers a press as a key does.

use std::rc::Rc;
use std::time::Instant;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Context, ElementId, Entity, Focusable as _, FontWeight, Global, HighlightStyle, KeyDownEvent, MouseButton, Pixels, Role as A11yRole, ScrollHandle, SharedString, Subscription, TestSupportExt as _, Window, div, point, px};

use super::changing::{Named, changing};
use super::field::{WellSpec, well};
use super::key_ranks::press_scale;
use super::menu::{MenuCursor, row_frame, walked};
use super::placeholder::{block, part};
use super::popup::{self, PopupControl, PopupPhase};
use super::scroll_edges::under_panel_fades;
use super::words::{Role, TipPlace, Words};
use super::{bar_sheet, bar_tile, clipping, ctl, glass, keys, pixel, reg};
use crate::derive::search::{MatchedLesson, SearchGroup, search_groups};
use crate::frame::Frame;
use crate::look::ActiveLook as _;
use crate::look::moves::{Curve, Move};
use crate::motion::words::{Pace, WordsChange};
use crate::motion::{self, fill, redraw_next_frame, seconds_since};
use crate::records::Read;
use crate::records::feed::Feed;

/// Opens the chat with this id.
pub(crate) type OnPick = Rc<dyn Fn(SharedString, &mut Window, &mut App)>;

/// The sheet's pop-up id.
pub(crate) const SHEET: &str = "search";
/// Its name in test ids.
const NAME: &str = "search";
/// The key's tip and the field's placeholder.
const TITLE: &str = "Search chats";
/// The field's placeholder when it opened on the chats in no space.
const UNSORTED_TITLE: &str = "Search unsorted chats";
/// The Menu's row and the key under an empty space's Ask box that open it on the chats in no space.
pub(crate) const UNSORTED_CHATS: &str = "Unsorted chats";
const NO_MATCHES: &str = "No chats match.";
const NO_CHATS: &str = "No chats yet.";
const LOAD_FAILED: &str = "Couldn't load your chats.";
/// Its shortcut's id in the app's one list of keys.
const SHORTCUT: &str = "chats-search";
/// As wide as the approved board's sheet.
const WIDTH: f32 = 560.;
/// Old results and new swap over this long on a straight line, so no frame is empty.
const SWAP_MS: u64 = 160;
pub(crate) const SWAP: Move = Move::ms(SWAP_MS, Curve::Linear);
/// How long the old rows stand alone while the sheet's edge, which glides on `moves.glide`,
/// reaches the new rows of a list that grows, so their letters never show cut by it.
const ROOM_MS: u64 = 180;
const GROW: Move = Move::ms(ROOM_MS + SWAP_MS, Curve::Linear);

/// How far the swap has come when `along` of `GROW` has: none while the room opens.
fn after_room(along: f64) -> f64 {
	((along * (ROOM_MS + SWAP_MS) as f64 - ROOM_MS as f64) / SWAP_MS as f64).clamp(0., 1.)
}

/// The next open holds only the chats in no space: set by Unsorted chats, taken by the open.
#[derive(Default)]
struct UnsortedNext(bool);

impl Global for UnsortedNext {}

/// Opens the sheet on the chats in no space, from the control named `from`. The sheet hangs from
/// Search's key in the top bar, so it opens only while that key is drawn; else it says so in the log.
pub(crate) fn open_unsorted(from: &str, window: &mut Window, cx: &mut App) {
	cx.set_global(UnsortedNext(true));
	if !popup::open(SHEET, window, cx) {
		cx.set_global(UnsortedNext(false));
		eprintln!("[{from}] Unsorted chats did not open: Search's key in the top bar is not drawn");
	}
}

/// How the learner last saw the results as they leave: the list's scroll and whole height, and
/// the child (a head or a row) the menu's fill lay behind.
#[derive(Clone, Copy, Default)]
struct Seen {
	scrolled: Pixels,
	height: Pixels,
	lit: Option<usize>,
}

/// What the results show: the ranked chats under their spaces, or the words that say there are none.
#[derive(Clone)]
struct Results {
	groups: Rc<[SearchGroup]>,
	/// Whether each group has its space's name over it.
	heads: bool,
	empty: &'static str,
	/// Set as these results are replaced.
	seen: Seen,
}

impl Results {
	/// How many lines the rows take: a space's name and each of its chats, or the one line that says
	/// there are none.
	fn lines(&self) -> usize {
		if self.groups.is_empty() {
			return 1;
		}
		self.groups.iter().map(|group| group.lessons.len() + usize::from(self.heads)).sum()
	}

	/// Whether both list the same chats in the same order, or both list none and say the same
	/// words. A chat whose found words changed is the same row: it changes in place.
	fn same_rows(&self, other: &Results) -> bool {
		let rows = |results: &Results| results.groups.iter().map(|group| (group.space_id.clone(), group.lessons.iter().map(|lesson| lesson.id.clone()).collect::<Vec<_>>())).collect::<Vec<_>>();
		let none = self.groups.is_empty();
		none == other.groups.is_empty() && (!none || self.empty == other.empty) && rows(self) == rows(other)
	}
}

/// What the sheet holds while it is drawn: its field, the chats ranked for the field's words, the
/// lit row and the list's scroll.
struct SearchState {
	feed: Entity<Feed>,
	field: Entity<InputState>,
	/// Opened from the Menu's Unsorted chats: only the chats in no space.
	only_unsorted: bool,
	groups: Rc<[SearchGroup]>,
	/// The feed's chat list and space list versions the groups were ranked from.
	ranked_from: (u64, u64),
	now_ms: i64,
	cursor: MenuCursor,
	scroll: ScrollHandle,
	/// The rows shown and on their way out, as the chats listed change.
	change: WordsChange<Results>,
	/// Where the change's clock starts.
	epoch: Instant,
	/// Whether the rows shown were ranked from a chat list that was read, so words about no chats
	/// that were never drawn never fade.
	shown_read: bool,
	_subs: [Subscription; 2],
}

impl SearchState {
	fn new(feed: &Entity<Feed>, now_ms: i64, window: &mut Window, cx: &mut Context<SearchState>) -> SearchState {
		let field = cx.new(|cx| InputState::new(window, cx).placeholder(TITLE));
		let typed = cx.subscribe(&field, |state: &mut SearchState, _, event: &InputEvent, cx| {
			if matches!(event, InputEvent::Change) {
				let seen = state.seen();
				state.rank(cx);
				state.show_change(seen, cx);
				cx.notify();
			}
		});
		let read = cx.observe(feed, |state: &mut SearchState, feed, cx| {
			let versions = feed.read(cx).versions();
			if state.ranked_from != (versions.lessons, versions.spaces) {
				let seen = state.seen();
				state.rerank(cx);
				state.show_change(seen, cx);
				cx.notify();
			}
		});
		let change = WordsChange::settled(Results { groups: Rc::default(), heads: true, empty: NO_CHATS, seen: Seen::default() });
		let mut state = SearchState {
			feed: feed.clone(),
			field,
			only_unsorted: false,
			groups: Rc::default(),
			ranked_from: (0, 0),
			now_ms,
			cursor: MenuCursor::default(),
			scroll: ScrollHandle::new(),
			change,
			epoch: cx.background_executor().now(),
			shown_read: false,
			_subs: [typed, read],
		};
		state.rank(cx);
		state.show_ranked(cx);
		state
	}

	/// The ranked chats, or the words that say there are none.
	fn results(&self, cx: &App) -> Results {
		let empty = if self.field.read(cx).value().trim().is_empty() { NO_CHATS } else { NO_MATCHES };
		Results { groups: self.groups.clone(), heads: !self.only_unsorted, empty, seen: Seen::default() }
	}

	/// The list's scroll, height and lit child now, for results about to be replaced.
	fn seen(&self) -> Seen {
		Seen { scrolled: self.scroll.offset().y, height: self.scroll.bounds().size.height + self.scroll.max_offset().y, lit: self.cursor.lit.map(|at| self.child_of(at)) }
	}

	/// Shows the ranked chats as they are, with nothing leaving: a sheet that has just opened.
	fn show_ranked(&mut self, cx: &App) {
		self.change = WordsChange::settled(self.results(cx));
		self.shown_read = self.feed.read(cx).data().lessons.ready().is_some();
	}

	/// Brings the shown rows to the ranked ones, which `seen` says how the shown ones were left:
	/// other chats, or other words, fade in as the old fade out; the same chats only take their
	/// new found words. The first chats read after a wait come in with nothing to fade from.
	fn show_change(&mut self, seen: Seen, cx: &App) {
		if !self.shown_read || self.feed.read(cx).data().lessons.ready().is_none() {
			return self.show_ranked(cx);
		}
		let next = self.results(cx);
		let shown = self.change.words().clone();
		if next.same_rows(&shown) {
			return self.change.renew(next);
		}
		let grows = next.lines() > shown.lines();
		self.change.renew(Results { seen, ..shown });
		// A list with more lines opens its room first and only then fades in; a shorter one fades
		// first and the sheet closes its room after.
		let pace = if grows { Pace::Along(GROW, after_room) } else { Pace::Along(SWAP, |along| along) };
		let (now, back) = (seconds_since(self.epoch, cx), next.clone());
		self.change.go(next, 0., (cx.reduce_motion(), pace), now, move |left| left.same_rows(&back));
	}

	/// Ranks the chats for the field's words and lights the first row.
	fn rank(&mut self, cx: &App) {
		let feed = self.feed.clone();
		let feed = feed.read(cx);
		let versions = feed.versions();
		let data = feed.data();
		let query = self.field.read(cx).value().to_string();
		let spaces = data.spaces.ready().map(Vec::as_slice).unwrap_or(&[]);
		self.groups = data.lessons.ready().map(|lessons| search_groups(lessons, spaces, (&query, self.only_unsorted), self.now_ms)).unwrap_or_default().into();
		self.ranked_from = (versions.lessons, versions.spaces);
		self.cursor.lit = (self.count() > 0).then_some(0);
		self.cursor.keyed = true;
		self.scroll.set_offset(point(px(0.), px(0.)));
	}

	/// Ranks again for a changed chat or space list while the typed words stay. The lit chat stays
	/// lit, and the list keeps its scroll, while that chat is still listed.
	fn rerank(&mut self, cx: &App) {
		let lit = lit_id(&self.ids(), self.cursor.lit);
		let (offset, keyed) = (self.scroll.offset(), self.cursor.keyed);
		self.rank(cx);
		let Some(at) = lit.and_then(|lit| self.ids().iter().position(|id| *id == lit)) else { return };
		self.cursor.lit = Some(at);
		self.cursor.keyed = keyed;
		self.scroll.set_offset(offset);
		self.show_lit(cx.look().tokens.menu.row);
	}

	fn count(&self) -> usize {
		self.groups.iter().map(|group| group.lessons.len()).sum()
	}

	/// The chat ids in the list's order.
	fn ids(&self) -> Vec<SharedString> {
		self.groups.iter().flat_map(|group| group.lessons.iter().map(|lesson| lesson.id.clone())).collect()
	}

	/// The list's child that holds row `at`: rows sit under their group's head, except in
	/// unsorted-only mode where no redundant group head is drawn.
	fn child_of(&self, at: usize) -> usize {
		child_of_row(&self.groups, self.only_unsorted, at)
	}

	/// Scrolls the list so the lit row is whole in view; every head and row is `row_h` tall.
	fn show_lit(&self, row_h: Pixels) {
		let Some(at) = self.cursor.lit else { return };
		let top = row_h * self.child_of(at) as f32;
		let (view, scrolled) = (self.scroll.bounds().size.height, -self.scroll.offset().y);
		let to = if top < scrolled {
			top
		} else if top + row_h > scrolled + view {
			top + row_h - view
		} else {
			return;
		};
		self.scroll.set_offset(point(px(0.), -to));
	}
}

/// The magnifier key in the top bar, and its sheet while open. `now_ms` dates the rows.
pub(crate) fn key((frame, feed, now_ms): (&Entity<Frame>, &Entity<Feed>, i64), on_pick: OnPick, window: &mut Window, cx: &mut App) -> AnyElement {
	let tip = keys::hint(SHORTCUT).map_or_else(|| TITLE.to_owned(), |keys| format!("{TITLE} ({keys})"));
	let key = bar_tile::icon("nav", "search", IconName::Search, tip, cx);
	let (frame, feed) = (frame.clone(), feed.clone());
	bar_sheet::sheet((SHEET, px(WIDTH), None), key, move |control, phase, window, cx| body((&frame, &feed, now_ms), on_pick, (control, phase), window, cx), window, cx)
}

fn body((frame, feed, now_ms): (&Entity<Frame>, &Entity<Feed>, i64), on_pick: OnPick, (control, phase): (PopupControl, PopupPhase), window: &mut Window, cx: &mut App) -> AnyElement {
	let state = window.use_keyed_state(ElementId::Name("search:state".into()), cx, |window, cx| SearchState::new(feed, now_ms, window, cx));
	if phase.open && state.read(cx).cursor.open_gen != phase.open_gen {
		// Opened again before the last open's state was dropped: it starts empty all the same.
		let only_unsorted = std::mem::take(&mut cx.default_global::<UnsortedNext>().0);
		let field = state.read(cx).field.clone();
		field.update(cx, |field, cx| {
			field.set_value("", window, cx);
			field.set_placeholder(if only_unsorted { UNSORTED_TITLE } else { TITLE }, window, cx);
			field.focus(window, cx);
		});
		state.update(cx, |state, cx| {
			state.only_unsorted = only_unsorted;
			state.now_ms = now_ms;
			state.rank(cx);
			state.show_ranked(cx);
			state.cursor.open_gen = phase.open_gen;
		});
	}
	let (field, row_h) = (state.read(cx).field.clone(), cx.look().tokens.menu.row);
	let tokens = &cx.look().tokens;
	let (ink, quiet) = (tokens.text.one, tokens.text.two);
	let focused = field.read(cx).focus_handle(cx).is_focused(window);
	let input = Input::new(&field).appearance(false).font_family(tokens.fonts.ui).text_size(tokens.type_.body.size).line_height(tokens.type_.body.line).text_color(ink);
	let inner = h_flex().w_full().gap(px(10.)).items_center().child(Icon::new(IconName::Search).size(px(16.)).text_color(quiet)).child(div().flex_1().min_w_0().child(input));
	let field_row = well(WellSpec { page: NAME, thing: "field", focused, full_width: true, error: None }, inner, window, cx);
	// The read's state alone: the chats themselves are in `state`, ranked.
	let read = match &feed.read(cx).data().lessons {
		Read::Waiting { since } => Read::Waiting { since: *since },
		Read::Ready(_) => Read::Ready(()),
		Read::Failed(why) => Read::Failed(why.clone()),
	};
	let results = part(
		(NAME, "chats"),
		&read,
		|cx| waiting_rows(row_h, cx),
		|_, window, cx| Some(list(&state, (&control, &on_pick), window, cx)),
		(LOAD_FAILED, frame),
		window,
		cx,
	);
	// The list scrolls in what the sheet's height leaves under the field.
	let scroll = state.read(cx).scroll.clone();
	let results = div().id(reg("scroll:search")).role(A11yRole::ListBox).w_full().flex_shrink_1().min_h_0().overflow_y_scroll().track_scroll(&scroll).children(results).test_support();
	let parent = window.current_view();
	let keys_state = state.clone();
	v_flex()
		.w_full()
		.max_h(bar_sheet::most_height(window, cx))
		.gap(px(8.))
		.capture_key_down(move |event: &KeyDownEvent, window, cx| {
			let ids = keys_state.read(cx).ids();
			let key = event.keystroke.key.as_str();
			if ids.is_empty() || event.keystroke.modifiers.modified() {
				return;
			}
			if key == "enter" {
				let Some(id) = lit_id(&ids, keys_state.read(cx).cursor.lit) else { return };
				cx.stop_propagation();
				window.prevent_default();
				control.close(window, cx);
				on_pick(id, window, cx);
				return;
			}
			// Up and Down walk the rows; the field keeps every other key, Space and Home among them.
			let Some(next) = matches!(key, "up" | "down").then(|| walked(keys_state.read(cx).cursor.lit, key, ids.len())).flatten() else { return };
			cx.stop_propagation();
			window.prevent_default();
			keys_state.update(cx, |state, _| {
				state.cursor.lit = Some(next);
				state.cursor.keyed = true;
				state.show_lit(row_h);
			});
			cx.notify(parent);
		})
		.child(div().flex_none().child(field_row))
		.child(under_panel_fades(results, &scroll).flex_initial())
		.into_any_element()
}

fn child_of_row(groups: &[SearchGroup], only_unsorted: bool, at: usize) -> usize {
	if only_unsorted {
		return at;
	}
	let mut rows = 0;
	for (heads, group) in groups.iter().enumerate() {
		if at < rows + group.lessons.len() {
			return at + heads + 1;
		}
		rows += group.lessons.len();
	}
	at
}

/// The chat of the lit row, which Return opens. None when no row is lit, or when the lit row is
/// past the list's end.
fn lit_id(ids: &[SharedString], lit: Option<usize>) -> Option<SharedString> {
	lit.and_then(|at| ids.get(at).cloned())
}

/// Three rows' worth of blocks while the chats are first read.
fn waiting_rows(row_h: Pixels, cx: &App) -> gpui_kit::Div {
	let side = cx.look().tokens.menu.side;
	v_flex().w_full().px(side).children([0.7, 0.5, 0.6].map(|share| div().h(row_h).flex().items_center().child(block(px(cx.look().tokens.widen(WIDTH * share)), px(14.), cx))))
}

/// The results as the change draws them now, rows on their way out under the ones coming in
/// (`changing`). Only the newest take the pointer.
fn list(state: &Entity<SearchState>, (control, on_pick): (&PopupControl, &OnPick), window: &mut Window, cx: &mut App) -> AnyElement {
	let (layers, moving) = {
		let state = state.read(cx);
		let now = seconds_since(state.epoch, cx);
		(state.change.layers(now), state.change.moving(now))
	};
	if moving {
		window.request_animation_frame();
	}
	let held = layers.split_last().map_or(px(0.), |(_, leaving)| leaving.iter().map(|layer| layer.words.seen.height).fold(px(0.), Pixels::max));
	let place = changing(NAME, &layers, |results, named| Some(rows(results, named, (state, control, on_pick), window, cx)));
	room(place, held, window, cx)
}

/// `place` in a box as tall as the newest rows, or as the tallest rows leaving (`held`) while they
/// fade, so nothing is cut before it has faded and the sheet's own glide takes the edge to the new
/// height once they have gone.
fn room(place: gpui_kit::Div, held: Pixels, window: &mut Window, cx: &mut App) -> AnyElement {
	let measured = window.use_keyed_state(ElementId::Name("search:rows-height".into()), cx, |_, _| None::<Pixels>);
	let height = measured.read(cx).map(|own| own.max(held));
	let inner = div().w_full().flex_none().on_children_prepainted(move |children, window, cx| {
		let Some(own) = children.first().map(|child| child.size.height) else { return };
		if *measured.read(cx) != Some(own) {
			measured.update(cx, |measured, _| *measured = Some(own));
			redraw_next_frame(window);
		}
	});
	clipping(div(), "search:rows").w_full().flex_none().when_some(height, |boxed, height| boxed.h(height)).child(inner.child(place)).test_support().into_any_element()
}

/// One layer of the results: live with its lit row and presses, or as they were left.
fn rows(results: &Results, named: &Named, (state, control, on_pick): (&Entity<SearchState>, &PopupControl, &OnPick), window: &mut Window, cx: &mut App) -> AnyElement {
	if results.groups.is_empty() {
		return empty_words(results.empty, &named.page, cx);
	}
	if named.live { live(results, (state, control, on_pick), window, cx) } else { left(results, &named.page, cx) }
}

/// The words that say there are no chats to list, in the part named `page`.
fn empty_words(words: &'static str, page: &str, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	div().px(tokens.menu.side).py(px(8.)).child(Words::new(words, Role::Ui, tokens.text.two).named(page, "empty")).into_any_element()
}

/// A space's name over its chats.
fn group_head(name: SharedString, (page, group_at): (&str, usize), cx: &App) -> AnyElement {
	row_frame(cx).child(Words::new(name, Role::Ui, cx.look().tokens.text.one).named(page, &format!("group-{group_at}")).cut()).into_any_element()
}

/// The chat `lesson`'s title, the words found in it brighter, and its day at its end, as the
/// parts of its row, in the part named `page`.
fn row_words(lesson: MatchedLesson, page: &str, cx: &App) -> (AnyElement, Option<AnyElement>) {
	let tokens = &cx.look().tokens;
	let (ink, quiet) = (tokens.text.one, tokens.text.two);
	let found = HighlightStyle { color: Some(ink), font_weight: Some(FontWeight::MEDIUM), ..Default::default() };
	let title = if lesson.highlights.is_empty() {
		Words::new(lesson.title.clone(), Role::Ui, ink)
	} else {
		Words::new(lesson.title.clone(), Role::Ui, quiet).highlighted(lesson.highlights.into_iter().map(|range| (range, found)).collect())
	};
	let title = title.named(page, &format!("lesson-{}", lesson.id)).cut().tip_place(TipPlace::AboveWithin);
	let day = (!lesson.day.is_empty()).then(|| div().flex_none().child(Words::new(lesson.day, Role::Ui, quiet).named(page, &format!("day-{}", lesson.id))).into_any_element());
	(div().flex_1().min_w_0().flex().child(title).into_any_element(), day)
}

/// The results a change replaced, drawn as the learner last saw them: where the list was scrolled
/// to and with the lit row's fill still behind its row, and taking no press.
fn left(results: &Results, page: &str, cx: &App) -> AnyElement {
	let row_hover = cx.look().tokens.menu.row_hover;
	let mut child = 0;
	let mut parts: Vec<AnyElement> = Vec::new();
	for (group_at, group) in results.groups.iter().enumerate() {
		if results.heads {
			parts.push(group_head(group.space_name.clone(), (page, group_at), cx));
			child += 1;
		}
		for lesson in group.lessons.iter().cloned() {
			let (title, day) = row_words(lesson, page, cx);
			let fill = (results.seen.lit == Some(child)).then(|| pixel::notched_backdrop(row_hover, None));
			parts.push(row_frame(cx).gap(px(12.)).children(fill).child(title).children(day).into_any_element());
			child += 1;
		}
	}
	v_flex().w_full().relative().top(results.seen.scrolled).children(parts).into_any_element()
}

/// The ranked chats under their spaces' names, the lit row behind the menu's gliding fill.
fn live(results: &Results, (state, control, on_pick): (&Entity<SearchState>, &PopupControl, &OnPick), window: &mut Window, cx: &mut App) -> AnyElement {
	let (row_hover, lit) = (cx.look().tokens.menu.row_hover, state.read(cx).cursor.lit);
	let parent = window.current_view();
	let lit_child = lit.map(|at| state.read(cx).child_of(at));
	let (mut index, mut lit_press) = (0_usize, 0.);
	let mut children: Vec<AnyElement> = Vec::new();
	for (group_at, group) in results.groups.iter().enumerate() {
		if results.heads {
			children.push(group_head(group.space_name.clone(), (NAME, group_at), cx));
		}
		for lesson in group.lessons.iter().cloned() {
			let (row, press) = chat_row(lesson, (index, lit == Some(index)), (state, parent), (control, on_pick), window, cx);
			if lit == Some(index) {
				lit_press = press;
			}
			children.push(row);
			index += 1;
		}
	}
	// A held row takes the key's pressed white whole, so the menu's fill under it fades as that
	// white comes in, and the squeezed row is the only box.
	fill::sliding_hover(NAME, v_flex().w_full().children(children), lit_child, row_hover.opacity(1. - lit_press), window, cx)
}

/// The chat `lesson` as row `index` of the list, `lit` or not: its title, the words found in it
/// brighter, and its day at its end, and how far it is pressed. The pointer over it lights it; a
/// press squeezes it as a key is squeezed and whitens it as a key is whitened, then opens the chat,
/// and keeps the keys in the field.
fn chat_row(lesson: MatchedLesson, (index, lit): (usize, bool), (state, parent): (&Entity<SearchState>, gpui_kit::EntityId), (control, on_pick): (&PopupControl, &OnPick), window: &mut Window, cx: &mut App) -> (AnyElement, f32) {
	let id = ctl(NAME, &format!("lesson-{}", lesson.id));
	let (state, control, on_pick, chat_id, label) = (state.clone(), control.clone(), on_pick.clone(), lesson.id.clone(), lesson.title.clone());
	let held = window.use_keyed_state(id.clone(), cx, |_, _| false);
	let (title, day) = row_words(lesson, NAME, cx);
	let (down, moves, push) = (*held.read(cx), cx.look().moves.press, cx.look().tokens.glass.push);
	let press = window.with_element_namespace(id.clone(), |window| motion::pressed(down, &moves, window, cx)).clamp(0., 1.);
	let wash = (press > 0.).then(|| pixel::notched_backdrop(gpui_kit::white().opacity(push.press * press), None));
	let row = row_frame(cx).gap(px(12.)).children(wash).child(title).children(day);
	let release = |held: &Entity<bool>| {
		let held = held.clone();
		move |cx: &mut App| {
			held.update(cx, |held, cx| {
				if *held {
					*held = false;
					cx.notify();
				}
			})
		}
	};
	let (up, up_out, exit) = (release(&held), release(&held), release(&held));
	let row = div()
		.id(id)
		.role(A11yRole::ListBoxOption)
		.aria_selected(lit)
		.aria_label(label)
		.cursor_pointer()
		.w_full()
		.on_hover(move |over, _, cx| {
			// A hover from a frame drawn before the list shortened names a row that is gone.
			if state.update(cx, |state, _| index < state.count() && state.cursor.pointer(index, *over, true)) {
				cx.notify(parent);
			}
		})
		.on_mouse_down(MouseButton::Left, move |_, window, cx| {
			window.prevent_default();
			held.update(cx, |held, cx| {
				*held = true;
				cx.notify();
			});
		})
		.on_mouse_up(MouseButton::Left, move |_, _, cx| up(cx))
		.on_mouse_up_out(MouseButton::Left, move |_, _, cx| up_out(cx))
		.on_mouse_exit(move |_, _, cx| exit(cx))
		.on_click(move |_, window, cx| {
			control.close(window, cx);
			on_pick(chat_id.clone(), window, cx);
		})
		.child(glass::scaled(row, press_scale(press, cx)))
		.test_support()
		.into_any_element();
	(row, press)
}

#[cfg(test)]
mod tests {
	use gpui_kit::SharedString;

	use super::{MatchedLesson, NO_CHATS, NO_MATCHES, Results, SearchGroup, Seen, child_of_row, lit_id};

	#[test]
	fn return_opens_nothing_when_the_lit_row_is_past_a_shortened_list() {
		let ids = ["a", "b", "c"].map(SharedString::from);
		assert_eq!(lit_id(&ids, Some(8)), None, "a row lit in the longer list opens nothing in the shorter one");
		assert_eq!(lit_id(&ids, Some(2)), Some("c".into()), "the last row opens its chat");
		assert_eq!(lit_id(&ids, None), None, "with no row lit Return opens nothing");
	}

	#[test]
	fn the_words_for_none_are_compared_only_when_no_rows_are_listed() {
		let row = |id: &str| MatchedLesson { id: id.to_owned().into(), title: id.to_owned().into(), day: SharedString::default(), highlights: Vec::new() };
		let group = SearchGroup { space_id: Some("spc".into()), space_name: "Space".into(), lessons: vec![row("a")] };
		let results = |groups: Vec<SearchGroup>, empty| Results { groups: groups.into(), heads: true, empty, seen: Seen::default() };
		assert!(results(vec![group.clone()], NO_CHATS).same_rows(&results(vec![group], NO_MATCHES)), "the same rows changed because the unseen words did");
		assert!(!results(Vec::new(), NO_CHATS).same_rows(&results(Vec::new(), NO_MATCHES)), "two different lines of words for none are one");
	}

	#[test]
	fn child_of_row_skips_group_heads_only_when_all_chats_are_grouped() {
		let row = |id: &str| MatchedLesson { id: id.to_owned().into(), title: id.to_owned().into(), day: SharedString::default(), highlights: Vec::new() };
		let groups = vec![
			SearchGroup { space_id: Some("spc_prob".into()), space_name: "Probability".into(), lessons: vec![row("a"), row("b")] },
			SearchGroup { space_id: None, space_name: "Unsorted".into(), lessons: vec![row("c")] },
		];
		assert_eq!([0, 1, 2].map(|at| child_of_row(&groups, false, at)), [1, 2, 4]);
		assert_eq!([0, 1, 2].map(|at| child_of_row(&groups, true, at)), [0, 1, 2]);
	}
}
