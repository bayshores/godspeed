//! The page's large words: the nearest deadline and its day, ending in a glass tile with an arrow
//! that opens it, how ready the learner is for it, the teacher's note on one line (a longer one
//! unfolds in place from a chevron tile at the line's end), up to three more deadlines as
//! rows (the rest behind "2 more"), and the "Add a deadline" tile. With no deadline the space's name
//! and the note or else when it was last worked in; in an empty space only one question, over the
//! Ask box. On a tab switch each line slides with the line it replaces and the tile holds still,
//! fading and folding away toward an empty space.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::base::ElementExt as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Div, ElementId, SharedString, TestSupportExt as _, Window, div, px};

use super::{CHEVRON, OnDeadline, PAGE, WordKeys, with_the_words};
use crate::derive::space_page::{DeadlineLine, EMPTY_QUESTION, Large, MORE_ROWS, SpaceWords};
use crate::kit::glass;
use crate::kit::key_ranks::washed_tile;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::words::{Role, Words, width_of};
use crate::kit::writing_row::OnPress;
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::motion::glide::glide;
use crate::motion::words::Layer;
use crate::motion::{self, Travel, inert};

/// A row's words sit this far in from its glass, so the large words, the lines under them and the
/// rows' words all start at the same place.
pub(super) const ROW_SIDE: f32 = 14.;
/// Above and below the large words inside their key.
const LARGE_Y: f32 = 6.;
/// From the large words' last line to the arrow tile after it.
const ARROW_GAP: f32 = 14.;
/// From the large words to the line under them.
const UNDER: f32 = 26.;
/// From how ready the learner is to the teacher's note under it.
const NOTE_ABOVE: f32 = 4.;
/// Above the rows, and above the "Add a deadline" tile.
const ROWS_ABOVE: f32 = 18.;
/// Above "2 more", under the last row.
const MORE_ABOVE: f32 = 6.;
/// Between a row's title and its day, and between a tile's words and its chevron.
const ROW_GAP: f32 = 16.;
const TILE_GAP: f32 = 8.;

/// `heading` takes the height the words glide to this frame: the newest layer's, which stands in
/// the flow while the layers it replaces lie over it.
pub(super) fn words(layers: Vec<Layer<Rc<SpaceWords>>>, width: f32, keys: WordKeys, (hanging, heading): (&Rc<Cell<f32>>, &Rc<Cell<f32>>), window: &mut Window, cx: &mut App) -> AnyElement {
	let WordKeys { on_deadline, on_add_deadline, all_deadlines, whole_note } = keys;
	let open = on_deadline.clone();
	let turn = motion::to("progress-note-chevron", if whole_note.0 { 270. } else { 90. }, cx.look().moves.turn, Travel::Place, window, cx);
	let empty = layers.last().is_some_and(|layer| layer.words.large == Large::Empty);
	let tall = ROWS_ABOVE + f32::from(cx.look().tokens.size.key);
	heading.set(if empty { 0. } else { tall });
	let adds = |part: Div| {
		let heading = heading.clone();
		part.on_prepaint(move |bounds, _, _| heading.set(heading.get() + f32::from(bounds.size.height)))
	};
	let large = adds(changing(&layers, |words, named, cx| Some(large_words(&words.large, named.live.then_some(&open), &named.page, cx)), cx));
	// The lines under the large words stand inside their side room at both ends.
	let room = width - ROW_SIDE;
	let drawn: &Window = window;
	let fits = |note: &str, cx: &App| f32::from(width_of(note, Role::Section, drawn, cx)) <= room + 0.5;
	let note_row = Rc::new(Cell::new(None));
	let fold = NoteFold { fits: &fits, whole: &whole_note, turn, note_row: &note_row };
	let under = adds(changing(&layers, |words, named, cx| under_lines(&words.large, named, &fold, cx), cx));
	let rows = adds(changing(&layers, |words, named, cx| deadline_rows(&words.large, &named.page, named.live.then_some((&on_deadline, &all_deadlines)), cx), cx));
	let shows = with_the_words("add-deadline", if empty { 0. } else { 1. }, &layers, window, cx);
	let starts = (shows > 0.).then(|| {
		let add = keys::plain(PAGE, "add-deadline", "Add a deadline", cx).when(!empty, |key| key.on_click(move |_, window, cx| on_add_deadline(window, cx)));
		div().h(px(tall * shows)).overflow_hidden().opacity(shows).child(h_flex().pt(px(ROWS_ABOVE)).pl(px(ROW_SIDE)).child(add))
	});
	v_flex()
		.id(reg(&format!("{PAGE}:words")))
		.w(px(width + ROW_SIDE))
		.child(glide(&format!("{PAGE}-large"), large, window, cx))
		.child(hang_from(glide(&format!("{PAGE}-under"), under, window, cx), note_row, hanging.clone(), cx))
		.child(glide(&format!("{PAGE}-rows"), rows, window, cx))
		.children(starts)
		.test_support()
		.into_any_element()
}

/// What a layer's parts are named in: the newest layer's, live, in the page; one a switch replaces
/// in a name of its own from the change that brought it, so no two parts of a frame share a name.
pub(super) struct Named {
	pub(super) live: bool,
	pub(super) page: String,
}

impl Named {
	pub(super) fn of<T>(layer: &Layer<T>, live: bool) -> Named {
		let page = if live { PAGE.to_owned() } else { format!("{PAGE}-leaving-{}", layer.change) };
		Named { live, page }
	}
}

/// One place of words changing by `layers`: the newest in its place, the ones it replaces over it,
/// each moved sideways by its shift and faded. Only the newest answers the pointer; `build` makes
/// the others with no keys, each named apart.
pub(super) fn changing(layers: &[Layer<Rc<SpaceWords>>], build: impl Fn(&SpaceWords, &Named, &App) -> Option<AnyElement>, cx: &App) -> Div {
	let last = layers.len().saturating_sub(1);
	let mut place = div().relative().w_full();
	for (at, layer) in layers.iter().enumerate() {
		let Some(words) = build(&layer.words, &Named::of(layer, at == last), cx) else { continue };
		let moved = div().w_full().opacity(layer.opacity).child(words);
		place = place.child(if at == last {
			moved.relative().left(px(layer.shift))
		} else {
			inert(moved.absolute().top_0().left(px(layer.shift)).whitespace_nowrap())
		});
	}
	place
}

/// The large words; with a deadline they end in the arrow tile. Only the newest layer's have a key
/// (`open`), whose hover and press show on its row and on the tile.
fn large_words(large: &Large, open: Option<&OnDeadline>, page: &str, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let words = |text, thing| Words::new(text, Role::Large, tokens.text.one).named(page, thing);
	// A name or a title can be any length, so it stops at two lines. The question is the app's own
	// short sentence: at a larger text size or on a narrower page it takes every line it needs.
	let line = |text, thing| words(text, thing).clamped(2);
	let Large::Deadline { nearest, .. } = large else {
		let only = match large {
			Large::Space { name, .. } => line(name.clone(), "space-name"),
			_ => words(EMPTY_QUESTION.into(), "question").wraps(),
		};
		return div().px(px(ROW_SIDE)).py(px(LARGE_Y)).child(only).into_any_element();
	};
	let title = line(nearest.title.clone(), "nearest-title");
	let (first, last) = match nearest.day.clone() {
		Some(day) => (Some(title), line(day, "nearest-day")),
		None => (None, title),
	};
	let arrow = format!("{page}:nearest-arrow");
	// The arrow ends the last line, or goes under it where the line leaves no room. The line takes only
	// its words' width, which clamped words would not by themselves.
	let lines = move |wash: f32, cx: &App| {
		let last = div().max_w_full().child(last);
		v_flex().w_full().children(first).child(h_flex().w_full().flex_wrap().items_center().gap_x(px(ARROW_GAP)).child(last).child(arrow_tile(arrow, wash, cx))).into_any_element()
	};
	match open {
		Some(open) => {
			let (open, id) = (open.clone(), nearest.id.clone());
			Key::new(ctl(PAGE, "nearest"), KeyKind::Row)
				.aria_label(nearest.title.clone())
				.w_full()
				.px(px(ROW_SIDE))
				.py(px(LARGE_Y))
				.corner(tokens.radius.large)
				.part_with_wash(lines)
				.on_click(move |_, window, cx| open(id.clone(), window, cx))
				.into_any_element()
		}
		None => div().px(px(ROW_SIDE)).py(px(LARGE_Y)).child(lines(0., cx)).into_any_element(),
	}
}

/// A key-high glass tile with an arrow, as a key shows it at `wash`.
fn arrow_tile(name: String, wash: f32, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	div()
		.id(ElementId::Name(name.into()))
		.relative()
		.flex_none()
		.size(tokens.size.key)
		.flex()
		.items_center()
		.justify_center()
		.child(glass::backdrop(washed_tile(wash, cx)))
		.child(PixelIcon::new(PixelGlyph::Chevron).size(px(CHEVRON)).color(tokens.text.two))
		.test_support()
		.into_any_element()
}

/// How the teacher's note shows: whether it fits on its line, whether it shows whole and what folds
/// it, and how far its chevron has turned.
struct NoteFold<'a> {
	fits: &'a dyn Fn(&str, &App) -> bool,
	whole: &'a (bool, OnPress),
	turn: f32,
	/// The top of the newest note's row this frame, when it has a tile.
	note_row: &'a Rc<Cell<Option<f32>>>,
}

/// The lines under the large words, gliding to their height, measuring how far they show below the
/// note's one line this frame (`hanging`), unfolding or folding, which the page is not centered by.
/// The note's row has told where it stands by then, being drawn inside them.
fn hang_from(under: AnyElement, note_row: Rc<Cell<Option<f32>>>, hanging: Rc<Cell<f32>>, cx: &App) -> AnyElement {
	let key = f32::from(cx.look().tokens.size.key);
	div()
		.child(under)
		.on_prepaint(move |bounds, _, _| {
			if let Some(top) = note_row.get() {
				hanging.set((f32::from(bounds.bottom()) - top - key).max(0.));
			}
		})
		.into_any_element()
}

/// How ready the learner is for the nearest deadline, or when a space with none was last worked in,
/// and the teacher's note on the space.
fn under_lines(large: &Large, named: &Named, fold: &NoteFold, cx: &App) -> Option<AnyElement> {
	let page = named.page.as_str();
	let (first, note) = match large {
		Large::Deadline { ready, note, .. } => (ready.clone().map(|ready| (ready, "ready")), note),
		Large::Space { last, note, .. } => (last.clone().map(|last| (last, "last-worked")), note),
		Large::Empty => return None,
	};
	if first.is_none() && note.is_none() {
		return None;
	}
	let tokens = &cx.look().tokens;
	let note_above = if first.is_some() { NOTE_ABOVE } else { 0. };
	let first = first.map(|(text, thing)| Words::new(text, Role::Section, tokens.text.two).named(page, thing).wraps());
	let note = note.clone().map(|note| div().pt(px(note_above)).child(note_line(note, named, fold, cx)));
	Some(v_flex().pt(px(UNDER - LARGE_Y)).px(px(ROW_SIDE)).children(first).children(note).into_any_element())
}

/// The teacher's note: one quiet line, the whole note in its tip. A note longer than its line ends
/// in "…" and a glass tile with a chevron, which unfolds the whole note in place and folds it again.
/// Only the newest layer's tile is a key; a layer a switch replaces shows its note folded.
fn note_line(text: SharedString, named: &Named, fold: &NoteFold, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let words = Words::new(text.clone(), Role::Section, tokens.text.three).named(&named.page, "note");
	if (fold.fits)(&text, cx) {
		return words.cut().into_any_element();
	}
	let (whole, turn) = if named.live { (fold.whole.0, fold.turn) } else { (false, 90.) };
	let chevron = PixelIcon::new(PixelGlyph::Chevron).rotate(turn.round() as i32).size(px(CHEVRON)).color(tokens.text.two);
	let tile = if named.live {
		let (label, on_toggle) = (if whole { "Show less" } else { "Show the whole note" }, fold.whole.1.clone());
		Key::new(ctl(PAGE, "whole-note"), KeyKind::Tile)
			.size(tokens.size.key)
			.justify_center()
			.aria_label(label)
			.tip(label)
			.child(chevron)
			.on_click(move |_, window, cx| on_toggle(window, cx))
			.into_any_element()
	} else {
		div().relative().flex_none().size(tokens.size.key).flex().items_center().justify_center().child(glass::backdrop(washed_tile(0., cx))).child(chevron).into_any_element()
	};
	// The line's first row stands level with the tile's middle, folded or not, so it never moves.
	let level = (f32::from(tokens.size.key) - f32::from(Role::Section.of(tokens).line)) / 2.;
	let words = if whole { words.wraps() } else { words.cut() };
	let row = h_flex().w_full().items_start().gap(px(TILE_GAP)).child(div().flex_1().min_w_0().pt(px(level)).child(words)).child(tile);
	if !named.live {
		return row.into_any_element();
	}
	let note_row = fold.note_row.clone();
	row.on_prepaint(move |bounds, _, _| note_row.set(Some(f32::from(bounds.top())))).into_any_element()
}

/// The deadlines after the nearest: three, then the "2 more" tile that unfolds the rest in place.
/// With no keys (`keys` none, a layer a switch replaces) they take no press.
fn deadline_rows(large: &Large, page: &str, keys: Option<(&OnDeadline, &(bool, OnPress))>, cx: &App) -> Option<AnyElement> {
	let Large::Deadline { more, .. } = large else { return None };
	if more.is_empty() {
		return None;
	}
	let all = keys.is_some_and(|(_, (all, _))| *all);
	let shown = if all { more.len() } else { MORE_ROWS };
	let rows = more.iter().take(shown).map(|line| deadline_row(line, page, keys.map(|(open, _)| open), cx));
	let toggle = (more.len() > MORE_ROWS).then(|| {
		let words = if all { "Show fewer".to_owned() } else { format!("{} more", more.len() - MORE_ROWS) };
		let chevron = PixelIcon::new(PixelGlyph::Chevron).rotate(if all { 270 } else { 90 }).size(px(CHEVRON)).color(cx.look().tokens.text.two);
		let key = keys::plain(page, "more-deadlines", words, cx).gap(px(TILE_GAP)).child(chevron);
		let key = match keys {
			Some((_, (_, on_toggle))) => {
				let on_toggle = on_toggle.clone();
				key.on_click(move |_, window, cx| on_toggle(window, cx))
			}
			None => key,
		};
		h_flex().pt(px(MORE_ABOVE)).pl(px(ROW_SIDE)).child(key)
	});
	Some(v_flex().pt(px(ROWS_ABOVE)).children(rows).children(toggle).into_any_element())
}

fn deadline_row(line: &DeadlineLine, page: &str, open: Option<&OnDeadline>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let thing = format!("deadline-{}", line.id);
	let title = Words::new(line.title.clone(), Role::Section, tokens.text.one).named(page, &format!("{thing}-title")).cut();
	let day = line.day.clone().map(|day| Words::new(day, Role::Section, tokens.text.two).named(page, &format!("{thing}-day")));
	match open {
		Some(open) => {
			let (open, id) = (open.clone(), line.id.clone());
			let key = Key::new(ctl(PAGE, &thing), KeyKind::Row).aria_label(line.title.clone()).corner(tokens.radius.row);
			row(key, title, day, cx).on_click(move |_, window, cx| open(id.clone(), window, cx)).into_any_element()
		}
		None => row(h_flex().items_center(), title, day, cx).into_any_element(),
	}
}

/// A deadline row's name at its left and its day at its end, as tall as a key, pressable or not.
fn row<T: Styled + ParentElement>(row: T, title: Words, day: Option<Words>, cx: &App) -> T {
	row.w_full().h(cx.look().tokens.size.key).px(px(ROW_SIDE)).gap(px(ROW_GAP)).child(div().flex_1().min_w_0().flex().child(title)).children(day)
}
