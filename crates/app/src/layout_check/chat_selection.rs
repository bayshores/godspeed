//! Selecting text across the chat, in the whole window: a drag or a Shift+click from any message to
//! any other copies every text between its two ends in reading order, also where the chat is too
//! long to be built whole, and a chat with nothing selected still builds only what is near its view.

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, ElementId, HeadlessAppContext, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput, Point, ScrollHandle, point, px};

use super::reach::press_in_sight;
use super::reading_place::{PASSAGES, at_end_of, in_view, passages};
use super::screens_tool_rows::burst_group;
use super::scroll_glides::{bounds, down, next_frame, wheel};
use super::settle;
use crate::kit::{ctl, reg};
use crate::records::lesson_items::RecordItem;

/// A turn of the wheel, in points: less than a passage is tall, so none is passed unseen.
const TURN: f32 = 200.;

fn send(cx: &mut HeadlessAppContext, window: AnyWindowHandle, event: PlatformInput) {
	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(event, cx);
		window.render_frame(cx);
	})
	.unwrap();
}

fn press(cx: &mut HeadlessAppContext, window: AnyWindowHandle, position: Point<Pixels>, modifiers: Modifiers) {
	send(cx, window, PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position, modifiers, click_count: 1, ..Default::default() }));
}

fn release(cx: &mut HeadlessAppContext, window: AnyWindowHandle, position: Point<Pixels>) {
	send(cx, window, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position, click_count: 1, ..Default::default() }));
}

fn drag_on(cx: &mut HeadlessAppContext, window: AnyWindowHandle, position: Point<Pixels>) {
	send(cx, window, PlatformInput::MouseMove(MouseMoveEvent { position, pressed_button: Some(MouseButton::Left), ..Default::default() }));
}

/// The words Cmd+C copies, without the line breaks between them.
fn copied(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> String {
	cx.update_window(window, |_, window, cx| window.press("cmd-c", cx)).unwrap();
	let text = cx.update(|cx| cx.read_from_clipboard().and_then(|item| item.text())).unwrap_or_default();
	in_one_line(&text)
}

fn in_one_line(text: &str) -> String {
	text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The words of the passages from `first` up to `end`, which is not one of them.
fn words_of(first: usize, end: usize) -> String {
	let texts = passages().into_iter().take(end).skip(first).map(|item| if let RecordItem::Teacher(text) = item { in_one_line(&text) } else { String::new() });
	texts.collect::<Vec<_>>().join(" ")
}

/// Whether passage `at` is built, in sight or out of it.
fn built(cx: &mut HeadlessAppContext, window: AnyWindowHandle, at: usize) -> bool {
	cx.update_window(window, |_, window, _| window.try_find(reg(&format!("lesson:passage-{at}"))).is_some()).unwrap()
}

/// Just inside the first letter of the text named `id`.
fn first_letter(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) -> Point<Pixels> {
	bounds(cx, window, id).origin + point(px(1.), px(10.))
}

/// Turns the wheel until passage `at` begins well inside the view, and gives where its first letter is.
fn scroll_to_start_of(cx: &mut HeadlessAppContext, window: AnyWindowHandle, column: &ScrollHandle, at: usize) -> Point<Pixels> {
	let view = column.bounds();
	for _ in 0..300 {
		let shown = in_view(cx, window, column);
		let top = shown.get(&at).map(|passage| passage.top());
		if top.is_some_and(|top| top < view.center().y && (top > view.top() + px(60.) || down(column) < 0.5)) {
			return first_letter(cx, window, reg(&format!("lesson:passage-{at}")));
		}
		let is_below = top.map_or_else(|| shown.keys().all(|shown| *shown < at), |top| top >= view.center().y);
		wheel(cx, window, view.center(), if is_below { -TURN } else { TURN });
		next_frame(cx, window);
	}
	panic!("300 turns of the wheel did not bring passage {at} into view");
}

/// The learner's own lines and the tool rows have their place among the replies.
#[test]
fn a_drag_across_replies_own_lines_and_tool_rows_copies_them_in_reading_order() {
	let (first, second) = ("The base rate comes first.\n\nThen comes the test.", "A positive test moves the chance up.");
	let (asked, thanked) = ("Why does the rate matter?", "Now show me the space.");
	let group = burst_group(false);
	let tools: Vec<String> = group.items.iter().flat_map(|item| [&item.input_preview, &item.output_preview]).flatten().map(ToString::to_string).collect();
	let items = vec![
		RecordItem::Teacher(first.into()),
		RecordItem::Learner(asked.into(), Vec::new()),
		RecordItem::Teacher(second.into()),
		RecordItem::Learner(thanked.into(), Vec::new()),
		RecordItem::ToolGroup(group),
	];
	let (mut cx, window, _, _) = at_end_of(items);
	press_in_sight(&mut cx, window, ctl("lesson", "tool-group-4"));

	let named = |name: &str| ElementId::Name(format!("txt:lesson:{name}").into());
	let reply = first_letter(&mut cx, window, reg("lesson:passage-0"));
	let (line, later_line) = (first_letter(&mut cx, window, named("plate-1")), first_letter(&mut cx, window, named("plate-3")));
	let last = bounds(&mut cx, window, named("tool-out-4-1"));
	let tools_end = point(last.right() - px(1.), last.bottom() - px(5.));
	let whole = in_one_line(&format!("{first} {asked} {second} {thanked} {}", tools.join(" ")));
	for (from, to, between) in [(reply, tools_end, whole.clone()), (line, later_line, format!("{asked} {second}")), (tools_end, reply, whole)] {
		press(&mut cx, window, from, Modifiers::default());
		drag_on(&mut cx, window, to);
		release(&mut cx, window, to);
		assert_eq!(copied(&mut cx, window), between);
	}
}

/// The passage a drag began in is far out of sight when the drag ends, and stays selected with all
/// that follows it as the learner scrolls on.
#[test]
fn a_drag_that_scrolls_through_a_long_chat_copies_every_passage_it_crossed() {
	const FROM: usize = 5;
	const TO: usize = 14;
	let (mut cx, window, _, column) = at_end_of(passages());
	let start = scroll_to_start_of(&mut cx, window, &column, FROM);
	press(&mut cx, window, start, Modifiers::default());
	let end = scroll_to_start_of(&mut cx, window, &column, TO);
	drag_on(&mut cx, window, end);
	release(&mut cx, window, end);
	assert!(copied(&mut cx, window) == words_of(FROM, TO), "the drag did not copy passages {FROM} to {TO} whole");

	for away in [PASSAGES - 1, 0] {
		scroll_to_start_of(&mut cx, window, &column, away);
		assert!(copied(&mut cx, window) == words_of(FROM, TO), "the selection changed with passage {away} in view");
	}
}

/// A Shift+click takes in passages the chat has not built. Only the selection keeps them built.
#[test]
fn a_shift_click_far_from_the_click_before_it_copies_all_between_them() {
	const FROM: usize = 1;
	const BETWEEN: usize = PASSAGES / 2;
	let (mut cx, window, _, column) = at_end_of(passages());
	// One turn from edge to edge, so the passages between are never built on the way.
	let leap = |cx: &mut HeadlessAppContext, up: f32| {
		wheel(cx, window, column.bounds().center(), up);
		next_frame(cx, window);
		settle(cx, window);
	};
	leap(&mut cx, down(&column));
	let start = scroll_to_start_of(&mut cx, window, &column, FROM);
	press(&mut cx, window, start, Modifiers::default());
	release(&mut cx, window, start);
	leap(&mut cx, -f32::from(column.max_offset().y));
	let end = scroll_to_start_of(&mut cx, window, &column, PASSAGES - 1);
	assert!(!built(&mut cx, window, BETWEEN), "a click alone keeps passage {BETWEEN} built");

	press(&mut cx, window, end, Modifiers::shift());
	release(&mut cx, window, end);
	settle(&mut cx, window);
	assert!(built(&mut cx, window, BETWEEN), "passage {BETWEEN} is selected and not built");
	assert!(copied(&mut cx, window) == words_of(FROM, PASSAGES - 1), "the Shift+click did not copy every passage between the clicks whole");
	let now = first_letter(&mut cx, window, reg(&format!("lesson:passage-{}", PASSAGES - 1)));
	assert!((now.y - end.y).abs() < px(1.), "the passages built for the selection moved the words from {:?} to {:?}", end.y, now.y);

	press(&mut cx, window, end, Modifiers::default());
	release(&mut cx, window, end);
	settle(&mut cx, window);
	assert!(!built(&mut cx, window, BETWEEN), "passage {BETWEEN} stays built with nothing selected");
}

/// Short lines are guessed far taller than they are, so building them for the selection moves the
/// view up. That is no scrollbar dragged.
#[test]
fn a_shift_click_in_a_reply_being_typed_leaves_the_chat_following_its_end() {
	const LINES: usize = 80;
	let lines = (0..LINES).map(|at| RecordItem::Teacher(format!("Line {at}.").into())).collect();
	let (mut cx, window, page, column) = at_end_of(lines);
	wheel(&mut cx, window, column.bounds().center(), down(&column));
	settle(&mut cx, window);
	let start = scroll_to_start_of(&mut cx, window, &column, 1);
	press(&mut cx, window, start, Modifiers::default());
	release(&mut cx, window, start);
	wheel(&mut cx, window, column.bounds().center(), -f32::from(column.max_offset().y));
	settle(&mut cx, window);

	let type_on = |cx: &mut HeadlessAppContext| {
		cx.update(|cx| page.update(cx, |page, cx| page.push_fixture_text("The base rate still matters for every one of them. ", cx)));
		next_frame(cx, window);
	};
	for _ in 0..20 {
		type_on(&mut cx);
	}
	assert!(!built(&mut cx, window, LINES / 2) && cx.update(|cx| page.read(cx).following), "the chat does not follow its end");
	let end = first_letter(&mut cx, window, reg(&format!("lesson:passage-{}", LINES - 1)));
	press(&mut cx, window, end, Modifiers::shift());
	release(&mut cx, window, end);
	for frame in 0..20 {
		type_on(&mut cx);
		assert!(cx.update(|cx| page.read(cx).following), "frame {frame}: the chat stopped following its end");
	}
	assert!(built(&mut cx, window, LINES / 2), "the Shift+click selected nothing");
}
