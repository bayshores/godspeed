//! Search: the sheet under the top bar's magnifier. A field, then the chats whose titles match,
//! grouped under their space's name, each with its day at the row's end. The Menu's Unsorted chats
//! opens it holding only the chats in no space. One row is lit at a time,
//! by the pointer or by Up and Down, with the menu's cursor and row; Return opens it. The field
//! keeps the keys, so the rows are not stops of the Tab order. The chats are ranked once each time
//! the typed words or the chat list change, never while the sheet draws. When the chats listed or
//! the words that say there is none change, each row is told by its chat: a chat that stays holds
//! still, one that goes fades where it stands and then its room shuts, and one that comes opens its
//! room and then fades in (`motion/rows.rs`). A row answers a press as a key does.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Context, ElementId, Entity, Focusable as _, FontWeight, Global, HighlightStyle, KeyDownEvent, MouseButton, Pixels, Role as A11yRole, ScrollHandle, SharedString, Subscription, TestSupportExt as _, Window, div, px};

use super::field::{WellSpec, well};
use super::menu::{MenuCursor, row_frame, walked};
use super::placeholder::{block, part};
use super::popup::{self, PopupControl, PopupPhase};
use super::press::{self, Hold};
use super::scroll_edges::under_panel_fades;
use super::words::{Role, TipPlace, Words};
use super::{bar_sheet, bar_tile, ctl, glass, keys, pixel, reg};
use crate::derive::leaving_rows::moved_rows;
use crate::derive::search::{MatchedLesson, SearchGroup, search_groups};
use crate::frame::Frame;
use crate::look::ActiveLook as _;
use crate::motion::scroll::{self, Glide};
use crate::motion::fill;
use crate::motion::rows::{drawn_last_frame, listed};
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

/// One line of the list: a space's name, a chat under it, or the words that say there are no chats.
#[derive(Clone)]
enum Line {
	Head { space: SharedString, name: SharedString },
	Chat(MatchedLesson),
	None(&'static str),
}

impl Line {
	/// What tells the line from the others across changes of the list, so a chat that stays is the
	/// same line wherever it stands.
	fn key(&self) -> SharedString {
		match self {
			Line::Head { space, .. } => format!("head:{space}").into(),
			Line::Chat(lesson) => format!("chat:{}", lesson.id).into(),
			Line::None(words) => format!("none:{words}").into(),
		}
	}
}

/// A line with the key that tells it from the others while the list changes.
#[derive(Clone)]
struct Placed {
	key: SharedString,
	line: Line,
}

/// The lines as last listed, and how many times each has moved among the others that stayed.
#[derive(Clone, Default)]
struct Order {
	scope: SharedString,
	keys: Vec<SharedString>,
	turns: HashMap<SharedString, u32>,
}

/// `lines` with a key each. A line that stays in the list but changes its order among those that
/// stay gets a new key, so it goes where it stood and comes where it stands now, and no row jumps.
fn tell_apart(lines: Vec<Line>, scope: &SharedString, window: &mut Window, cx: &mut App) -> Vec<Placed> {
	let kept = window.use_keyed_state(ElementId::Name("search:order".into()), cx, |_, _| Order::default());
	let bases: Vec<SharedString> = lines.iter().map(Line::key).collect();
	let mut order = kept.read(cx).clone();
	if order.scope != *scope || order.keys != bases {
		if order.scope != *scope {
			order = Order { scope: scope.clone(), ..Order::default() };
		}
		for at in moved_rows(&order.keys, &bases) {
			*order.turns.entry(bases[at].clone()).or_default() += 1;
		}
		order.keys = bases.clone();
		kept.update(cx, |kept, _| *kept = order.clone());
	}
	lines.into_iter().zip(bases).map(|(line, base)| Placed { key: order.turns.get(&base).map_or(base.clone(), |turn| format!("{base}~{turn}").into()), line }).collect()
}

/// What the sheet holds while it is drawn: its field, the chats ranked for the field's words, the
/// lit row and the list's scroll.
struct SearchState {
	feed: Entity<Feed>,
	field: Entity<InputState>,
	/// Opened from the Menu's Unsorted chats: only the chats in no space.
	only_unsorted: bool,
	groups: Vec<SearchGroup>,
	/// The feed's chat list and space list versions the groups were ranked from.
	ranked_from: (u64, u64),
	now_ms: i64,
	cursor: MenuCursor,
	scroll: ScrollHandle,
	/// Sends the list's view to its top as the typed words change the chats.
	glide: Glide,
	_subs: [Subscription; 2],
}

impl SearchState {
	fn new(feed: &Entity<Feed>, now_ms: i64, window: &mut Window, cx: &mut Context<SearchState>) -> SearchState {
		let field = cx.new(|cx| InputState::new(window, cx).placeholder(TITLE));
		let typed = cx.subscribe(&field, |state: &mut SearchState, _, event: &InputEvent, cx| {
			if matches!(event, InputEvent::Change) {
				state.rank(cx);
				state.glide.to(px(0.));
				cx.notify();
			}
		});
		let read = cx.observe(feed, |state: &mut SearchState, feed, cx| {
			let versions = feed.read(cx).versions();
			if state.ranked_from != (versions.lessons, versions.spaces) {
				state.rerank(cx);
				cx.notify();
			}
		});
		let mut state = SearchState {
			feed: feed.clone(),
			field,
			only_unsorted: false,
			groups: Vec::new(),
			ranked_from: (0, 0),
			now_ms,
			cursor: MenuCursor::default(),
			scroll: ScrollHandle::new(),
			glide: Glide::default(),
			_subs: [typed, read],
		};
		state.rank(cx);
		state
	}

	/// The lines of the list now: the ranked chats under their spaces' names, or the words that say
	/// there are none.
	fn lines(&self, cx: &App) -> Vec<Line> {
		if self.groups.is_empty() {
			return vec![Line::None(if self.field.read(cx).value().trim().is_empty() { NO_CHATS } else { NO_MATCHES })];
		}
		let mut lines = Vec::new();
		for group in self.groups.iter() {
			if !self.only_unsorted {
				lines.push(Line::Head { space: group.space_id.clone().unwrap_or_else(|| "none".into()), name: group.space_name.clone() });
			}
			lines.extend(group.lessons.iter().cloned().map(Line::Chat));
		}
		lines
	}

	/// Ranks the chats for the field's words and lights the first row.
	fn rank(&mut self, cx: &App) {
		let feed = self.feed.clone();
		let feed = feed.read(cx);
		let versions = feed.versions();
		let data = feed.data();
		let query = self.field.read(cx).value().to_string();
		let spaces = data.spaces.ready().map(Vec::as_slice).unwrap_or(&[]);
		self.groups = data.lessons.ready().map(|lessons| search_groups(lessons, spaces, (&query, self.only_unsorted), self.now_ms)).unwrap_or_default();
		self.ranked_from = (versions.lessons, versions.spaces);
		self.cursor.lit = (self.count() > 0).then_some(0);
		self.cursor.keyed = true;
	}

	/// Ranks again for a changed chat or space list while the typed words stay. The lit chat stays
	/// lit, and the list keeps its scroll, while that chat is still listed.
	fn rerank(&mut self, cx: &App) {
		let lit = lit_id(&self.ids(), self.cursor.lit);
		let (scrolled, keyed) = (-self.scroll.offset().y, self.cursor.keyed);
		self.rank(cx);
		let Some(at) = lit.and_then(|lit| self.ids().iter().position(|id| *id == lit)) else { return self.glide.to(px(0.)) };
		self.cursor.lit = Some(at);
		self.cursor.keyed = keyed;
		// The rows changed under the view, so it keeps the lit row in sight at once.
		scroll::place(&self.scroll, self.lit_in_sight(cx.look().tokens.menu.row, scrolled).unwrap_or(scrolled));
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

	/// Where the list's view goes from `scrolled` so the lit row is whole in it, if it is not;
	/// every head and row is `row_h` tall.
	fn lit_in_sight(&self, row_h: Pixels, scrolled: Pixels) -> Option<Pixels> {
		let top = row_h * self.child_of(self.cursor.lit?) as f32;
		let view = self.scroll.bounds().size.height;
		if top < scrolled {
			Some(top)
		} else if top + row_h > scrolled + view {
			Some(top + row_h - view)
		} else {
			None
		}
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
			scroll::place(&state.scroll, px(0.));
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
	// The list scrolls in what the sheet's height leaves under the field, and glides to a row walked
	// out of sight.
	let scroll = state.read(cx).scroll.clone();
	let glide = state.read(cx).glide.clone();
	glide.drive(&scroll, window, cx);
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
				if let Some(to) = state.lit_in_sight(row_h, glide.resting(&state.scroll)) {
					glide.to(to);
				}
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

/// The list as `listed` draws it: each line in its own room, the chats that stay where they stand,
/// those that go fading in place before their room shuts and those that come opening theirs first.
/// The lit row is behind the menu's gliding fill, which goes where its row goes.
fn list(state: &Entity<SearchState>, (control, on_pick): (&PopupControl, &OnPick), window: &mut Window, cx: &mut App) -> AnyElement {
	let (lines, scope, lit, row_hover) = {
		let state = state.read(cx);
		(state.lines(cx), SharedString::from(state.cursor.open_gen.to_string()), lit_id(&state.ids(), state.cursor.lit), cx.look().tokens.menu.row_hover)
	};
	let listed_height = cx.look().tokens.menu.row * lines.len() as f32;
	let placed = tell_apart(lines, &scope, window, cx);
	let now: Vec<(&Placed, bool)> = placed.iter().map(|line| (line, true)).collect();
	let moving = Cell::new(false);
	let slots = listed((NAME, &scope, true, false), &now, |line| line.key.clone(), |key| ElementId::Name(format!("room:{NAME}:{key}").into()), &moving, window, cx);
	if moving.get() {
		window.request_animation_frame();
	}
	// The fill is measured on the frame before, so it is told the row's place in that frame's list:
	// rows shut and gone since then do not move it onto another row.
	let before = drawn_last_frame(NAME, slots.iter().map(|slot| slot.row.key.clone()).collect(), window, cx);
	let lit_slot = slots.iter().position(|slot| slot.shown && matches!((&slot.row.line, &lit), (Line::Chat(lesson), Some(lit)) if lesson.id == *lit));
	let picked = lit_slot.and_then(|at| before.as_ref()?.iter().position(|key| *key == slots[at].row.key));
	let lit_fade = lit_slot.map_or(0., |at| slots[at].room.fade);
	let parent = window.current_view();
	let (mut index, mut lit_press, mut above) = (0_usize, 0., 0_f32);
	let mut rows: Vec<AnyElement> = Vec::new();
	for (at, slot) in slots.into_iter().enumerate() {
		let id = ElementId::Name(format!("room:{NAME}:{}", slot.row.key).into());
		let line = match &slot.row.line {
			Line::Head { name, .. } => group_head(name.clone(), tag_of(&slot.row.key), cx),
			Line::Chat(lesson) if slot.shown => {
				let lit_here = lit_slot == Some(at);
				let (row, press) = chat_row(lesson.clone(), (index, lit_here, tag_of(&slot.row.key)), (state, parent), (control, on_pick), window, cx);
				if lit_here {
					lit_press = press;
				}
				index += 1;
				row
			}
			Line::Chat(lesson) => {
				let (title, day) = row_words(lesson.clone(), tag_of(&slot.row.key), cx);
				row_frame(cx).gap(px(12.)).child(title).children(day).into_any_element()
			}
			Line::None(words) => empty_words(words, cx),
		};
		rows.extend(slot.room.row_in_list(&id, px(0.), line, &mut above, window, cx));
	}
	// A held row takes the key's pressed white whole, so the menu's fill under it fades as that
	// white comes in, and the squeezed row is the only box. The fill comes in with a row that comes.
	// The box is as tall as the lines it lists at least, so a list that grows has the sheet's edge
	// ahead of the rows as their rooms open and none of their letters show cut; a shorter one holds
	// its height while its rows leave.
	fill::sliding_hover(NAME, v_flex().w_full().min_h(listed_height).children(rows), picked, row_hover.opacity((1. - lit_press) * lit_fade), window, cx)
}

/// What names a line's parts: its chat's id or its space's, and after a `~` how many times it has
/// moved.
fn tag_of(key: &str) -> &str {
	key.split_once(':').map_or(key, |(_, tag)| tag)
}

/// The words that say there are no chats to list, on a line as tall as a row.
fn empty_words(words: &'static str, cx: &App) -> AnyElement {
	// Named by its words, so the line that leaves and the one that comes in never share a name.
	let tag = if words == NO_CHATS { "empty-none" } else { "empty-match" };
	row_frame(cx).child(Words::new(words, Role::Ui, cx.look().tokens.text.two).named(NAME, tag)).into_any_element()
}

/// A space's name over its chats, in the part named for `tag`.
fn group_head(name: SharedString, tag: &str, cx: &App) -> AnyElement {
	row_frame(cx).child(Words::new(name, Role::Ui, cx.look().tokens.text.one).named(NAME, &format!("group-{tag}")).cut()).into_any_element()
}

/// The chat `lesson`'s title, the words found in it brighter, and its day at its end, as the
/// parts of its row, named for `tag`.
fn row_words(lesson: MatchedLesson, tag: &str, cx: &App) -> (AnyElement, Option<AnyElement>) {
	let tokens = &cx.look().tokens;
	let (ink, quiet) = (tokens.text.one, tokens.text.two);
	let found = HighlightStyle { color: Some(ink), font_weight: Some(FontWeight::MEDIUM), ..Default::default() };
	let title = if lesson.highlights.is_empty() {
		Words::new(lesson.title.clone(), Role::Ui, ink)
	} else {
		Words::new(lesson.title.clone(), Role::Ui, quiet).highlighted(lesson.highlights.into_iter().map(|range| (range, found)).collect())
	};
	let title = title.named(NAME, &format!("lesson-{tag}")).cut().tip_place(TipPlace::AboveWithin);
	let day = (!lesson.day.is_empty()).then(|| div().flex_none().child(Words::new(lesson.day, Role::Ui, quiet).named(NAME, &format!("day-{tag}"))).into_any_element());
	(div().flex_1().min_w_0().flex().child(title).into_any_element(), day)
}

/// The chat `lesson` as row `index` of the list, `lit` or not: its title, the words found in it
/// brighter, and its day at its end, and how far it is pressed. The pointer over it lights it; a
/// press squeezes it as a key is squeezed and whitens it as a key is whitened, then opens the chat,
/// and keeps the keys in the field.
fn chat_row(lesson: MatchedLesson, (index, lit, tag): (usize, bool, &str), (state, parent): (&Entity<SearchState>, gpui_kit::EntityId), (control, on_pick): (&PopupControl, &OnPick), window: &mut Window, cx: &mut App) -> (AnyElement, f32) {
	let id = ctl(NAME, &format!("lesson-{}", lesson.id));
	let (state, control, on_pick, chat_id, label) = (state.clone(), control.clone(), on_pick.clone(), lesson.id.clone(), lesson.title.clone());
	let (title, day) = row_words(lesson, tag, cx);
	let hold = Hold::new(&id, window, cx);
	let press = hold.amount(window, cx);
	let wash = (press > 0.).then(|| pixel::notched_backdrop(press::white(press, cx), None));
	let row = row_frame(cx).gap(px(12.)).children(wash).child(title).children(day);
	let row = div()
		.id(id)
		.role(A11yRole::ListBoxOption)
		.aria_selected(lit)
		.aria_label(label)
		.cursor_pointer()
		.w_full()
		.on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
		.on_click(move |_, window, cx| {
			control.close(window, cx);
			on_pick(chat_id.clone(), window, cx);
		})
		.child(glass::scaled(row, press::scale(press, cx)));
	let row = hold.wire_hover(row, move |over, cx| {
		// A hover from a frame drawn before the list shortened names a row that is gone.
		if state.update(cx, |state, _| index < state.count() && state.cursor.pointer(index, over, true)) {
			cx.notify(parent);
		}
	});
	(row.test_support().into_any_element(), press)
}

#[cfg(test)]
mod tests {
	use gpui_kit::SharedString;

	use super::{MatchedLesson, SearchGroup, child_of_row, lit_id};

	#[test]
	fn return_opens_nothing_when_the_lit_row_is_past_a_shortened_list() {
		let ids = ["a", "b", "c"].map(SharedString::from);
		assert_eq!(lit_id(&ids, Some(8)), None, "a row lit in the longer list opens nothing in the shorter one");
		assert_eq!(lit_id(&ids, Some(2)), Some("c".into()), "the last row opens its chat");
		assert_eq!(lit_id(&ids, None), None, "with no row lit Return opens nothing");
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
