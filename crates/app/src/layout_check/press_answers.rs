//! Every pressable part answers a press. On a handful of screens (the space page, an open chat,
//! Settings, an open menu) each enabled part with a pressable role is hovered, then held down, then
//! let go away from it, and its drawn pixels are compared: held, the part must differ from under
//! the pointer, and let go, it must look as it did at rest.

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, HeadlessAppContext, Pixels, Role, ScrollDelta, point, px, size};
use gs_base::clock;

use super::hover_contrast::{hover_at, press_at, release_at};
use super::lesson_fixture::CHAT_ID;
use super::lesson_views::{self, LessonShows, load_arrival, play_for};
use super::pixels::differing_from;
use super::progress_views::{FULL, progress_full};
use super::reach::{click_in_sight, scroll_to};
use super::screens_diagrams::{DIAGRAM_PASSAGE, open_lesson_with_passage};
use super::screens_fields::open_fields;
use super::screens_lesson_panels::seed_panels;
use super::{HEIGHT, WIDE, click_and_settle, open, open_in, screens_settings, settle, views};
use crate::derive::learner_files::LearnerFile;
use crate::headless::{self, Picture};
use crate::kit::{ctl, reg};
use crate::pages::lesson::Block;
use crate::pages::{Place, SpacePage};

/// A pixel counts as changed past this many levels in a channel.
const LEVELS: u8 = 3;
/// A part answers a press when at least this many of its pixels change; a squeeze alone moves only its edge.
const AT_LEAST: usize = 12;

/// Whether a part with `role` is one a learner presses.
fn presses(role: Option<Role>) -> bool {
	matches!(role, Some(Role::Button | Role::Tab | Role::MenuItem | Role::CheckBox | Role::Switch | Role::RadioButton | Role::ComboBox | Role::ListBoxOption | Role::TreeItem | Role::Link))
}

/// Every enabled, drawn, pressable part of the frame whose name starts with `kind`: its name and the box it is drawn in.
fn pressables(cx: &mut HeadlessAppContext, window: AnyWindowHandle, kind: &str) -> Vec<(String, Bounds<Pixels>)> {
	let (elements, view) = cx.update_window(window, |_, window, _| (window.elements(), window.viewport_size())).unwrap();
	let mut found: Vec<(String, Bounds<Pixels>)> = Vec::new();
	for element in &elements {
		let Some(ElementId::Name(name)) = element.path().last() else { continue };
		let bounds = element.bounds();
		let inside = bounds.left() >= px(0.) && bounds.top() >= px(0.) && bounds.right() <= view.width && bounds.bottom() <= view.height;
		if name.starts_with(kind) && presses(element.role()) && element.visible() && element.disabled() != Some(true) && inside && !found.iter().any(|(seen, _)| seen == name.as_ref()) {
			found.push((name.to_string(), bounds));
		}
	}
	found
}

/// Where the pointer rests between parts: the window's bottom left corner.
fn away() -> gpui_kit::Point<Pixels> {
	point(px(2.), px(HEIGHT - 4.))
}

/// How many pop-ups, sheets and dialogs the frame shows.
fn layers(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> usize {
	let elements = cx.update_window(window, |_, window, _| window.elements()).unwrap();
	let layer = |id: &ElementId| matches!(id, ElementId::Name(name) if ["reg:popup:", "reg:hang:", "reg:dialog:", "reg:menu:"].iter().any(|kind| name.starts_with(kind)));
	elements.iter().filter(|element| element.path().last().is_some_and(layer)).count()
}

/// What is wrong with how the part `id` (the first of them, when a text repeats it), called `name` in pictures and findings, answers a press, if anything.
fn answers(cx: &mut HeadlessAppContext, window: AnyWindowHandle, (id, name): (ElementId, &str), (rest, layers_at_rest): (&Picture, usize)) -> Option<String> {
	let bounds = cx.update_window(window, |_, window, _| window.find_all(id.clone()).first().map(|element| element.bounds())).unwrap()?;
	let shot = name.replace(':', "-");
	hover_at(cx, window, bounds.center());
	let hovered = headless::picture(cx, window, &format!("press-{shot}-hover"));
	press_at(cx, window, bounds.center());
	let held = headless::picture(cx, window, &format!("press-{shot}-held"));
	release_at(cx, window, away());
	hover_at(cx, window, away());
	// A part that opens something on the press (a menu, a sheet) shows pressed while it is open, as
	// a key does; Esc closes it, and the part's look after the press is not judged.
	let opened = layers(cx, window) > layers_at_rest;
	if opened {
		cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
		settle(cx, window);
		hover_at(cx, window, away());
	}
	let after = headless::picture(cx, window, "press-answers-after");
	// What the part does on a press may take it away; that is the part's own business.
	let bounds = cx.update_window(window, |_, window, _| window.find_all(id).first().map(|element| element.bounds())).unwrap()?;
	let answered = differing_from(&hovered, &held, bounds, LEVELS);
	let left = differing_from(rest, &after, bounds, LEVELS);
	if answered < AT_LEAST {
		return Some(format!("{name} looks the same held as under the pointer ({answered} pixels changed of at least {AT_LEAST})"));
	}
	(!opened && left >= answered / 2 + AT_LEAST).then(|| format!("{name} still looks held after the button is let go ({left} pixels differ from rest, {answered} changed when held)"))
}

/// Presses every pressable part of the screen the window shows and returns what is wrong.
fn press_every_part(cx: &mut HeadlessAppContext, window: AnyWindowHandle, (screen, kind, least): (&str, &str, usize)) -> Vec<String> {
	settle(cx, window);
	hover_at(cx, window, away());
	let rest = (headless::picture(cx, window, "press-answers-rest"), layers(cx, window));
	let parts = pressables(cx, window, kind);
	assert!(parts.len() >= least, "{screen}: found only {} pressable parts, not {least}", parts.len());
	parts.iter().filter_map(|(name, _)| answers(cx, window, (ElementId::Name(name.clone().into()), name), (&rest.0, rest.1)).map(|why| format!("{screen}: {why}"))).collect()
}

fn check(screen: &str, faults: Vec<String>) {
	assert!(faults.is_empty(), "{screen}: parts that do not answer a press:\n{}", faults.join("\n"));
}

#[test]
fn every_part_of_the_space_page_answers_a_press() {
	let (mut cx, window, _) = open(WIDE, |_| progress_full(clock::now_ms()), Place::Space { id: FULL.into(), page: SpacePage::Progress });
	check("the space page", press_every_part(&mut cx, window, ("the space page", "ctl:", 30)));
}

#[test]
fn every_part_of_an_open_chat_answers_a_press() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open(WIDE, move |_| views::with_data(now), Place::SavedLesson(CHAT_ID.into()));
	lesson_views::prepare(LessonShows::Picked, &mut cx, window, &frame);
	// The open question's choices and its confidence blocks are at the foot of the chat.
	cx.update_window(window, |_, window, cx| {
		let scroll = frame.read(cx).lesson().read(cx).column.clone();
		scroll.set_offset(point(px(0.), -scroll.max_offset().y));
		window.render_frame(cx);
		window.render_frame(cx);
	})
	.unwrap();
	check("an open chat", press_every_part(&mut cx, window, ("an open chat", "ctl:", 20)));
}

#[test]
fn every_part_of_settings_answers_a_press() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now), Place::Settings);
	screens_settings::prepare_settings(&mut cx, window, &frame);
	check("Settings", press_every_part(&mut cx, window, ("Settings", "ctl:", 15)));
}

#[test]
fn every_row_of_an_open_menu_answers_a_press() {
	let (mut cx, window, _) = open(WIDE, |_| progress_full(clock::now_ms()), Place::Space { id: FULL.into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	click_and_settle(&mut cx, window, ctl("nav", "app"));
	check("the app menu", press_every_part(&mut cx, window, ("the app menu", "ctl:menu:", 5)));
}

#[test]
fn every_row_of_the_move_dialog_answers_a_press() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), move |_| views::with_data(now), Place::SavedLesson(CHAT_ID.into()));
	seed_panels(&mut cx, &frame);
	settle(&mut cx, window);
	click_in_sight(&mut cx, window, ctl("head", "more"));
	settle(&mut cx, window);
	click_in_sight(&mut cx, window, ctl("menu", "lesson-move"));
	settle(&mut cx, window);
	check("the move dialog", press_every_part(&mut cx, window, ("the move dialog", "ctl:move-lesson:space-", 2)));
}

#[test]
fn a_diagram_answers_a_press() {
	let (mut cx, window, _) = open_lesson_with_passage(WIDE, DIAGRAM_PASSAGE);
	check("a diagram", press_every_part(&mut cx, window, ("a diagram", "ctl:reading:mermaid-open-", 1)));
}

#[test]
fn a_sent_picture_and_the_same_picture_full_size_answer_a_press() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open(WIDE, move |_| views::with_data(now), Place::SavedLesson(CHAT_ID.into()));
	let page = load_arrival(&mut cx, &frame);
	play_for(&mut cx, window, 400);
	let mut png = Vec::new();
	image::RgbaImage::from_pixel(120, 64, image::Rgba([200, 60, 60, 255])).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
	let at = cx.update(|cx| {
		page.update(cx, |page, cx| {
			std::rc::Rc::make_mut(&mut page.blocks).push(Block::Plate("Is this right?".into(), vec![LearnerFile::Picture(png.into())]));
			cx.notify();
			page.blocks.len() - 1
		})
	});
	play_for(&mut cx, window, 300);
	let thumb = format!("ctl:lesson:msg-picture-{at}-0");
	scroll_to(&mut cx, window, &ctl("lesson", &format!("msg-picture-{at}-0")));
	check("a sent picture", press_every_part(&mut cx, window, ("a sent picture", &thumb, 1)));
	click_in_sight(&mut cx, window, ctl("lesson", &format!("msg-picture-{at}-0")));
	play_for(&mut cx, window, 400);
	let rest = headless::picture(&mut cx, window, "press-answers-rest");
	let open = layers(&mut cx, window);
	let faults: Vec<String> = answers(&mut cx, window, ("picture-overlay".into(), "picture-overlay"), (&rest, open)).into_iter().collect();
	check("the picture full size", faults);
	let shown = cx.update_window(window, |_, window, _| window.try_find("picture-overlay").is_some()).unwrap();
	assert!(shown, "pressing the picture closed it, so its press was never seen");
}

#[test]
fn a_switch_on_and_off_and_a_select_answer_a_press() {
	let (mut cx, window, _) = open_fields(1500.);
	for part in ["follow", "sounds", "model"] {
		check(part, press_every_part(&mut cx, window, (part, &format!("ctl:fields:{part}"), 1)));
	}
}

#[test]
fn a_source_mark_in_a_chat_answers_a_press() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open(WIDE, move |_| views::with_data(now), Place::SavedLesson(CHAT_ID.into()));
	lesson_views::prepare(LessonShows::Picked, &mut cx, window, &frame);
	let mark = ElementId::from(("source-mark", 1_usize));
	// Twice in this chat the same source is marked; the first mark is in sight at the foot.
	cx.update_window(window, |_, window, cx| {
		window.scroll(reg("scroll:lesson:column"), ScrollDelta::Pixels(point(px(0.), px(20_000.))), cx);
		window.render_frame(cx);
		window.render_frame(cx);
	})
	.unwrap();
	settle(&mut cx, window);
	hover_at(&mut cx, window, away());
	let rest = (headless::picture(&mut cx, window, "press-answers-rest"), layers(&mut cx, window));
	let faults: Vec<String> = answers(&mut cx, window, (mark, "source-mark-1"), (&rest.0, rest.1)).into_iter().collect();
	check("a source mark", faults);
}
