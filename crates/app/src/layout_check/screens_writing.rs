//! Headless checks of the writing row's box and the boxes for several lines: a press in the room
//! around the words gives the box the keyboard, and the first line holds its place as more come.

use gpui_kit::component::input::TextareaState;
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, Entity, Focusable as _, HeadlessAppContext, Pixels, point, px, size};
use gpui_kit::test::TestWindowExt as _;
use gs_base::clock;

use super::hover_contrast::{press_at, release_at};
use super::lesson_fixture::{self, CHAT_ID};
use super::lesson_views::type_into;
use super::progress_views::{FULL, progress_full};
use super::{open_in, settle, views};
use crate::kit::ctl;
use crate::pages::{Place, SpacePage};
use crate::view_state::TEXT_SIZES;

fn bounds_of(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) -> Bounds<Pixels> {
	cx.update_window(window, |_, window, _| window.find(id).bounds()).unwrap()
}

/// Presses 2 points in from the box's bottom edge, under its words, and reads whether the box has the keyboard.
fn takes_a_press_under_its_words(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId, input: &Entity<TextareaState>) {
	let (whole, words) = (bounds_of(cx, window, id.clone()), cx.update(|cx| input.read(cx).input_bounds()));
	let at = point(whole.center().x, whole.bottom() - px(2.));
	assert!(at.y > words.bottom(), "{id:?}: the press at {at:?} is on the words' own room {words:?}, so it shows nothing");
	press_at(cx, window, at);
	release_at(cx, window, at);
	settle(cx, window);
	assert!(cx.update_window(window, |_, window, cx| input.read(cx).focus_handle(cx).is_focused(window)).unwrap(), "{id:?}: a press under its words did not give it the keyboard");
}

/// A press under the words of the lesson's writing box and of a dialog's box for several lines gives
/// each the keyboard, and the writing box's first line holds its place as a second comes.
#[test]
fn a_press_anywhere_in_a_box_gives_it_the_keyboard_and_its_first_line_holds_still() {
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	cx.update(|cx| frame.update(cx, |frame, cx| frame.set_text_size(TEXT_SIZES[0], cx)));
	let page = cx.update(|cx| frame.read(cx).lesson().clone());
	cx.update(|cx| page.update(cx, |page, cx| page.apply_record(lesson_fixture::unstarted_record(), false, cx)));
	settle(&mut cx, window);
	let input = cx.update(|cx| page.read(cx).writing.read(cx).input().clone());
	takes_a_press_under_its_words(&mut cx, window, ctl("lesson", "writing"), &input);

	// The row grows upward from the sheet's foot, so the line is measured from the box's top.
	let mut first_line = |words: &str| {
		type_into(&mut cx, window, &input, words);
		settle(&mut cx, window);
		let line = cx.update(|cx| input.read(cx).range_to_bounds(&(0..1))).expect("the first letter is drawn");
		f32::from(line.top() - bounds_of(&mut cx, window, ctl("lesson", "writing")).top())
	};
	let (alone, with_a_second) = (first_line("one"), first_line("\ntwo"));
	assert!((alone - with_a_second).abs() < 0.6, "the first line went from {alone} to {with_a_second} under the box's top as a second came");

	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| progress_full(clock::now_ms()), Place::Space { id: FULL.into(), page: SpacePage::Progress });
	cx.update_window(window, |_, window, cx| frame.update(cx, |frame, cx| frame.open_edit_space(FULL.into(), window, cx))).unwrap();
	settle(&mut cx, window);
	let description = cx.update(|cx| frame.read(cx).space_dialog().expect("Edit space did not open").read(cx).desc_input.clone());
	takes_a_press_under_its_words(&mut cx, window, ctl("space-dialog", "description"), &description);
}

/// Words that wait in the box take more rows at a larger text size, and fewer again at a smaller
/// one, though the box is as wide as before.
#[test]
fn a_waiting_message_shows_whole_after_a_change_of_text_size() {
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
	let page = cx.update(|cx| frame.read(cx).lesson().clone());
	cx.update(|cx| page.update(cx, |page, cx| page.apply_record(lesson_fixture::unstarted_record(), false, cx)));
	let resize = |cx: &mut HeadlessAppContext, text: f32| {
		cx.update(|cx| frame.update(cx, |frame, cx| frame.set_text_size(text, cx)));
		settle(cx, window);
	};
	resize(&mut cx, TEXT_SIZES[0]);
	let input = cx.update(|cx| page.read(cx).writing.read(cx).input().clone());
	type_into(&mut cx, window, &input, "Why does the integral of one over x give a logarithm, when every other power of x only goes up by one and is divided by it? ".repeat(2).trim_end());
	settle(&mut cx, window);
	let rows = |cx: &mut HeadlessAppContext| {
		cx.update(|cx| {
			let input = input.read(cx);
			let line = input.line_height().expect("the box was drawn");
			let end = input.value().len();
			let last = input.range_to_bounds(&(end - 1..end)).expect("the last letter is drawn");
			(input.input_bounds().size.width, (input.input_bounds().size.height / line).round(), ((last.bottom() - input.input_bounds().top()) / line).round())
		})
	};
	let (width, shown, needed) = rows(&mut cx);
	assert_eq!(shown, needed, "the box is not as tall as its words before the change");
	resize(&mut cx, 1.);
	let (wide, larger, needed_larger) = rows(&mut cx);
	assert_eq!(wide, width, "the box's width changed, so this shows nothing");
	assert!(needed_larger > needed, "the words did not wrap further: {needed} and {needed_larger} rows");
	assert_eq!(larger, needed_larger, "the larger words are cut off");
	resize(&mut cx, TEXT_SIZES[0]);
	assert_eq!(rows(&mut cx), (width, needed, needed), "the box kept room for rows that are gone");
}
