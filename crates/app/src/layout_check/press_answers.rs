//! Every pressable part answers a press. On the screens below, each enabled part with a pressable
//! role that is drawn (a part scrolled out of sight is scrolled in first) is hovered, then held down,
//! then let go away from it, and its drawn pixels are compared: held, the part must differ from under
//! the pointer, and let go, it must look as it did at rest. A part whose press opens a pop-up is
//! judged by the press apart from the open look when it is a select (its press is its own); a key
//! looks pressed while its pop-up is open, so a key is judged held against hovered only. Under
//! Reduce Motion the squeeze is gone and the tone alone must show the press. A part with no role,
//! or one drawn only on a screen not listed here, is not seen. Search rows and Graph topics are
//! checked where those screens are.

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::prelude::*;
use gpui_kit::test::ElementSnapshot;
use gpui_kit::{AnyWindowHandle, Bounds, Context, ElementId, HeadlessAppContext, MouseButton, MouseMoveEvent, Pixels, PlatformInput, Role, ScrollDelta, Window, div, point, px, size};
use gs_base::clock;

use super::hover_contrast::{hover_at, press_at, release_at};
use super::lesson_fixture::CHAT_ID;
use super::lesson_keys::picture_png;
use super::lesson_views::{self, LessonShows, load_arrival, play_for};
use super::pixels::differing_from;
use super::progress_views::{FULL, progress_full};
use super::reach::{click_in_sight, press_counted, scroll_to};
use super::screens_diagrams::{DIAGRAM_PASSAGE, open_lesson_with_passage};
use super::screens_fields::open_fields;
use super::screens_lesson_panels::seed_panels;
use super::{HEIGHT, WIDE, click_and_settle, open, open_in, screens_settings, settle, views};
use crate::derive::learner_files::LearnerFile;
use crate::headless::{self, Picture};
use crate::kit::{ctl, keys, reg};
use crate::pages::lesson::Block;
use crate::pages::{Place, SpacePage};

/// A pixel counts as changed past this many levels in a channel.
const LEVELS: u8 = 3;
/// A part answers a press when at least this many of its pixels change; a squeeze alone moves only its edge.
const AT_LEAST: usize = 12;

/// A part a learner presses: its id, the name it goes by in findings and pictures, and its role.
#[derive(Clone)]
struct Part {
	id: ElementId,
	name: String,
	role: Option<Role>,
}

/// Whether a part with `role` is one a learner presses.
fn presses(role: Option<Role>) -> bool {
	matches!(role, Some(Role::Button | Role::Tab | Role::MenuItem | Role::MenuItemRadio | Role::CheckBox | Role::Switch | Role::RadioButton | Role::ComboBox | Role::ListBoxOption | Role::TreeItem | Role::Link))
}

/// The name a part goes by, and whether it has one: a plain name, or a numbered one as `name-n`.
fn name_of(id: &ElementId) -> Option<String> {
	match id {
		ElementId::Name(name) => Some(name.to_string()),
		ElementId::NamedInteger(name, number) => Some(format!("{name}-{number}")),
		_ => None,
	}
}

/// The part of `element` in sight: inside the window and inside its scroll region, big enough to press.
fn shown(window: &Window, element: &ElementSnapshot) -> Option<Bounds<Pixels>> {
	let mut part = element.bounds().intersect(&Bounds::new(point(px(0.), px(0.)), window.viewport_size()));
	if let Some(region) = element.path().iter().rev().find(|id| matches!(id, ElementId::Name(name) if name.starts_with("reg:scroll:"))) {
		part = part.intersect(&window.find_all(region.clone()).first()?.bounds());
	}
	(element.visible() && part.size.width >= px(8.) && part.size.height >= px(8.)).then_some(part)
}

/// The part of `id` in sight, if any is; of a repeated id, the first.
fn locate(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: &ElementId) -> Option<Bounds<Pixels>> {
	cx.update_window(window, |_, window, _| window.find_all(id.clone()).iter().find_map(|element| shown(window, element))).unwrap()
}

/// Every enabled pressable part of the frame whose name starts with one of `kinds`, in sight or in
/// a scroll the frame shows (which scrolls it in), each once.
fn pressables(cx: &mut HeadlessAppContext, window: AnyWindowHandle, kinds: &[&str]) -> Vec<Part> {
	let elements = cx.update_window(window, |_, window, _| window.elements()).unwrap();
	let mut found: Vec<Part> = Vec::new();
	for element in &elements {
		let Some(id) = element.path().last() else { continue };
		let Some(name) = name_of(id) else { continue };
		if !kinds.iter().any(|kind| name.starts_with(kind)) || !presses(element.role()) || element.disabled() == Some(true) || found.iter().any(|seen| seen.name == name) {
			continue;
		}
		let scrolls = unique(cx, window, id) && region_shown(cx, window, element.path());
		if cx.update_window(window, |_, window, _| shown(window, element).is_some()).unwrap() || scrolls {
			found.push(Part { id: id.clone(), name, role: element.role() });
		}
	}
	found
}

/// Whether exactly one part has `id`, so that it can be told from another.
fn unique(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: &ElementId) -> bool {
	cx.update_window(window, |_, window, _| window.find_all(id.clone()).len() == 1).unwrap()
}

/// Whether the part with `path` is in a scroll region the frame shows.
fn region_shown(cx: &mut HeadlessAppContext, window: AnyWindowHandle, path: &[ElementId]) -> bool {
	let Some(region) = path.iter().rev().find(|id| matches!(id, ElementId::Name(name) if name.starts_with("reg:scroll:"))) else { return false };
	cx.update_window(window, |_, window, _| window.find_all(region.clone()).first().is_some_and(|region| region.visible())).unwrap()
}

/// Where the pointer rests between parts: the window's foot, clear of the band at the left edge that peeks the sidebar.
fn away() -> gpui_kit::Point<Pixels> {
	point(px(10.), px(HEIGHT - 4.))
}

/// The pointer moved to `position` with the left button down.
fn drag_to(cx: &mut HeadlessAppContext, window: AnyWindowHandle, position: gpui_kit::Point<Pixels>) {
	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position, pressed_button: Some(MouseButton::Left), ..Default::default() }), cx);
	})
	.unwrap();
	settle(cx, window);
}

/// How many pop-ups, sheets and dialogs the frame shows.
fn layers(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> usize {
	let elements = cx.update_window(window, |_, window, _| window.elements()).unwrap();
	let layer = |id: &ElementId| matches!(id, ElementId::Name(name) if ["reg:popup:", "reg:hang:", "reg:dialog:", "reg:menu:"].iter().any(|kind| name.starts_with(kind)));
	elements.iter().filter(|element| element.path().last().is_some_and(layer)).count()
}

/// The frame with the pointer at rest, and how many layers it shows.
fn at_rest(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> (Picture, usize) {
	hover_at(cx, window, away());
	(headless::picture(cx, window, "press-answers-rest"), layers(cx, window))
}

/// What is wrong with how `part` answers a press, if anything.
fn answers(cx: &mut HeadlessAppContext, window: AnyWindowHandle, part: &Part, (rest, layers_at_rest): (&Picture, usize)) -> Option<String> {
	let name = &part.name;
	let bounds = locate(cx, window, &part.id).unwrap_or_else(|| panic!("{name} is not drawn in sight to be pressed"));
	let shot = name.replace(':', "-");
	hover_at(cx, window, bounds.center());
	let hovered = headless::picture(cx, window, &format!("press-{shot}-hover"));
	press_at(cx, window, bounds.center());
	let held = headless::picture(cx, window, &format!("press-{shot}-held"));
	release_at(cx, window, away());
	hover_at(cx, window, away());
	let opened = layers(cx, window) > layers_at_rest;
	let mut why = None;
	if opened {
		// A select's press is its own: held, it must differ from the same select open and let go. A
		// key looks pressed while its pop-up is open, so a key is not asked this.
		if part.role == Some(Role::ComboBox) {
			let open_after = headless::picture(cx, window, "press-answers-open");
			let apart = locate(cx, window, &part.id).map_or(0, |at| differing_from(&held, &open_after, at, LEVELS));
			if apart < AT_LEAST {
				why = Some(format!("{name} looks the same held as open and let go ({apart} pixels changed of at least {AT_LEAST})"));
			}
		}
		cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
		settle(cx, window);
		hover_at(cx, window, away());
	}
	let after = headless::picture(cx, window, "press-answers-after");
	// What the part does on a press may take it away; that is the part's own business.
	let Some(bounds) = locate(cx, window, &part.id) else { return why };
	let answered = differing_from(&hovered, &held, bounds, LEVELS);
	let left = differing_from(rest, &after, bounds, LEVELS);
	if answered < AT_LEAST {
		return Some(format!("{name} looks the same held as under the pointer ({answered} pixels changed of at least {AT_LEAST})"));
	}
	why.or_else(|| (!opened && left >= answered / 2 + AT_LEAST).then(|| format!("{name} still looks held after the button is let go ({left} pixels differ from rest, {answered} changed when held)")))
}

/// Presses every pressable part of the screen the window shows and returns what is wrong.
fn press_every_part(cx: &mut HeadlessAppContext, window: AnyWindowHandle, (screen, kinds, least): (&str, &[&str], usize)) -> Vec<String> {
	settle(cx, window);
	let parts = pressables(cx, window, kinds);
	assert!(parts.len() >= least, "{screen}: found only {} pressable parts, not {least}", parts.len());
	let mut rest = at_rest(cx, window);
	let mut faults = Vec::new();
	for part in &parts {
		if locate(cx, window, &part.id).is_none() {
			scroll_to(cx, window, &part.id);
			// A scroll can set parts going (the chat's Latest key fades out at the chat's end, then
			// its room shuts), so the page comes to rest before its picture.
			settle(cx, window);
			rest = at_rest(cx, window);
		}
		faults.extend(answers(cx, window, part, (&rest.0, rest.1)).map(|why| format!("{screen}: {why}")));
	}
	faults
}

fn check(screen: &str, faults: Vec<String>) {
	assert!(faults.is_empty(), "{screen}: parts that do not answer a press:\n{}", faults.join("\n"));
}

/// Makes the window answer as it does with Reduce Motion on, when `reduced`.
fn reduce_motion_if(reduced: bool, cx: &mut HeadlessAppContext) {
	cx.update(|cx| cx.set_reduce_motion(reduced));
}

fn space_page(reduced: bool) -> Vec<String> {
	let (mut cx, window, _) = open(WIDE, |_| progress_full(clock::now_ms()), Place::Space { id: FULL.into(), page: SpacePage::Progress });
	reduce_motion_if(reduced, &mut cx);
	press_every_part(&mut cx, window, ("the space page", &["ctl:"], 30))
}

fn open_chat(reduced: bool) -> Vec<String> {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open(WIDE, move |_| views::with_data(now), Place::SavedLesson(CHAT_ID.into()));
	reduce_motion_if(reduced, &mut cx);
	lesson_views::prepare(LessonShows::Picked, &mut cx, window, &frame);
	// The open question's choices and its confidence blocks are at the foot of the chat; the source
	// marks drawn there are pressed with them.
	cx.update_window(window, |_, window, cx| {
		window.scroll(reg("scroll:lesson:column"), ScrollDelta::Pixels(point(px(0.), px(20_000.))), cx);
		window.render_frame(cx);
		window.render_frame(cx);
	})
	.unwrap();
	press_every_part(&mut cx, window, ("an open chat", &["ctl:", "source-mark"], 20))
}

fn settings(reduced: bool) -> Vec<String> {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now), Place::Settings);
	reduce_motion_if(reduced, &mut cx);
	screens_settings::prepare_settings(&mut cx, window, &frame);
	press_every_part(&mut cx, window, ("Settings", &["ctl:"], 15))
}

fn app_menu(reduced: bool) -> Vec<String> {
	let (mut cx, window, _) = open(WIDE, |_| progress_full(clock::now_ms()), Place::Space { id: FULL.into(), page: SpacePage::Progress });
	reduce_motion_if(reduced, &mut cx);
	settle(&mut cx, window);
	click_and_settle(&mut cx, window, ctl("nav", "app"));
	press_every_part(&mut cx, window, ("the app menu", &["ctl:menu:"], 5))
}

/// Search open over a space, its chats listed, each row a result.
fn search(reduced: bool) -> (HeadlessAppContext, AnyWindowHandle) {
	let now = clock::now_ms();
	let (mut cx, window, _) = open(WIDE, move |_| views::with_data(now), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	reduce_motion_if(reduced, &mut cx);
	settle(&mut cx, window);
	click_and_settle(&mut cx, window, ctl("nav", "search"));
	(cx, window)
}

fn rows_of_search(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Vec<Part> {
	settle(cx, window);
	let rows = pressables(cx, window, &["ctl:search:lesson-"]);
	assert!(rows.len() >= 3, "Search: found only {} rows to press", rows.len());
	rows
}

/// Points at `part`. Search keeps the last row the pointer was on lit, so that Return opens it, and
/// a row's rest once the pointer moves away is that lit look.
fn point_at(cx: &mut HeadlessAppContext, window: AnyWindowHandle, part: &Part) {
	let at = locate(cx, window, &part.id).unwrap_or_else(|| panic!("{} is not drawn in sight to be pressed", part.name));
	hover_at(cx, window, at.center());
}

fn search_rows(reduced: bool) -> Vec<String> {
	let (mut cx, window) = search(reduced);
	let mut faults = Vec::new();
	for row in &rows_of_search(&mut cx, window) {
		point_at(&mut cx, window, row);
		let rest = at_rest(&mut cx, window);
		faults.extend(answers(&mut cx, window, row, (&rest.0, rest.1)).map(|why| format!("Search: {why}")));
	}
	faults
}

/// A chat with a picture sent in it, and the id of the picture's key.
fn chat_with_a_picture(reduced: bool) -> (HeadlessAppContext, AnyWindowHandle, ElementId) {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open(WIDE, move |_| views::with_data(now), Place::SavedLesson(CHAT_ID.into()));
	reduce_motion_if(reduced, &mut cx);
	let page = load_arrival(&mut cx, &frame);
	play_for(&mut cx, window, 400);
	let at = cx.update(|cx| {
		page.update(cx, |page, cx| {
			std::rc::Rc::make_mut(&mut page.blocks).push(Block::Plate("Is this right?".into(), vec![LearnerFile::Picture(picture_png().into())]));
			cx.notify();
			page.blocks.len() - 1
		})
	});
	play_for(&mut cx, window, 300);
	(cx, window, ctl("lesson", &format!("msg-picture-{at}-0")))
}

/// What is wrong with the sent picture's key and with the same picture full size.
fn pictures(reduced: bool) -> Vec<String> {
	let (mut cx, window, thumb) = chat_with_a_picture(reduced);
	let name = name_of(&thumb).unwrap();
	let mut faults = press_every_part(&mut cx, window, ("a sent picture", &[&name], 1));
	click_in_sight(&mut cx, window, thumb);
	play_for(&mut cx, window, 400);
	faults.extend(press_every_part(&mut cx, window, ("the picture full size", &["picture-overlay"], 1)));
	let shown = cx.update_window(window, |_, window, _| window.try_find("picture-overlay").is_some()).unwrap();
	assert!(shown, "pressing the picture closed it, so its press was never seen");
	faults
}

fn fields(reduced: bool) -> Vec<String> {
	let (mut cx, window, _) = open_fields(1500.);
	reduce_motion_if(reduced, &mut cx);
	["follow", "sounds", "model"].into_iter().flat_map(|part| press_every_part(&mut cx, window, (part, &[&format!("ctl:fields:{part}")], 1))).collect()
}

#[test]
fn every_part_of_the_space_page_answers_a_press() {
	check("the space page", space_page(false));
}

#[test]
fn every_part_of_an_open_chat_answers_a_press() {
	check("an open chat", open_chat(false));
}

#[test]
fn every_part_of_settings_answers_a_press() {
	check("Settings", settings(false));
}

#[test]
fn every_row_of_an_open_menu_answers_a_press() {
	check("the app menu", app_menu(false));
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
	check("the move dialog", press_every_part(&mut cx, window, ("the move dialog", &["ctl:move-lesson:space-"], 2)));
}

#[test]
fn a_diagram_answers_a_press() {
	let (mut cx, window, _) = open_lesson_with_passage(WIDE, DIAGRAM_PASSAGE);
	check("a diagram", press_every_part(&mut cx, window, ("a diagram", &["ctl:reading:mermaid-open-"], 1)));
}

#[test]
fn a_sent_picture_and_the_same_picture_full_size_answer_a_press() {
	check("the pictures", pictures(false));
}

#[test]
fn a_switch_on_and_off_and_a_select_answer_a_press() {
	check("the fields", fields(false));
}

#[test]
fn every_row_of_search_answers_a_press() {
	check("Search", search_rows(false));
}

#[test]
fn a_source_mark_in_a_chat_answers_a_press() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open(WIDE, move |_| views::with_data(now), Place::SavedLesson(CHAT_ID.into()));
	lesson_views::prepare(LessonShows::Picked, &mut cx, window, &frame);
	cx.update_window(window, |_, window, cx| {
		window.scroll(reg("scroll:lesson:column"), ScrollDelta::Pixels(point(px(0.), px(20_000.))), cx);
		window.render_frame(cx);
		window.render_frame(cx);
	})
	.unwrap();
	check("a source mark", press_every_part(&mut cx, window, ("a source mark", &["source-mark"], 1)));
}

#[test]
fn under_reduce_motion_every_part_still_shows_its_press_by_tone() {
	for (screen, faults) in [("the space page", space_page(true)), ("an open chat", open_chat(true)), ("Settings", settings(true)), ("the app menu", app_menu(true)), ("the pictures", pictures(true)), ("the fields", fields(true)), ("Search", search_rows(true))] {
		check(&format!("{screen} under Reduce Motion"), faults);
	}
}

/// What is wrong with how `part` lets go when the pointer is dragged off it with the button down,
/// and takes hold again when dragged back; `None` for a part whose press opens something.
fn drags_off_and_back(cx: &mut HeadlessAppContext, window: AnyWindowHandle, part: &Part) -> Option<String> {
	let name = &part.name;
	let (rest, layers_at_rest) = at_rest(cx, window);
	let bounds = locate(cx, window, &part.id)?;
	hover_at(cx, window, bounds.center());
	press_at(cx, window, bounds.center());
	if layers(cx, window) > layers_at_rest {
		cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
		release_at(cx, window, away());
		settle(cx, window);
		return None;
	}
	let held = headless::picture(cx, window, "press-drag-held");
	// Off the part sideways, in the same text and window, so that nothing scrolls under the pointer.
	let off_at = point(if bounds.right() + px(60.) < px(1400.) { bounds.right() + px(60.) } else { bounds.left() - px(60.) }, bounds.center().y);
	drag_to(cx, window, off_at);
	let off = headless::picture(cx, window, "press-drag-off");
	let back_at = locate(cx, window, &part.id)?.center();
	drag_to(cx, window, back_at);
	let back = headless::picture(cx, window, "press-drag-back");
	drag_to(cx, window, off_at);
	release_at(cx, window, off_at);
	hover_at(cx, window, away());
	let released = headless::picture(cx, window, "press-drag-released");
	let answered = differing_from(&rest, &held, bounds, LEVELS);
	let (still_held, back_in, left_over) = (differing_from(&held, &off, bounds, LEVELS), differing_from(&off, &back, bounds, LEVELS), differing_from(&rest, &released, bounds, LEVELS));
	if answered < AT_LEAST {
		return None;
	}
	if still_held < AT_LEAST {
		return Some(format!("{name} stays held after the pointer is dragged off it ({still_held} pixels changed of at least {AT_LEAST})"));
	}
	if back_in < AT_LEAST {
		return Some(format!("{name} is not held again when the pointer is dragged back on ({back_in} pixels differ from when it was off)"));
	}
	(left_over >= AT_LEAST).then(|| format!("{name} did something when the button was let go off it ({left_over} pixels differ from rest)"))
}

fn drag_faults(cx: &mut HeadlessAppContext, window: AnyWindowHandle, kinds: &[&str], take: usize) -> Vec<String> {
	settle(cx, window);
	let parts = pressables(cx, window, kinds);
	assert!(parts.len() >= take.min(1), "found no part to drag off: {kinds:?}");
	parts.iter().take(take).filter_map(|part| drags_off_and_back(cx, window, part)).collect()
}

#[test]
fn a_press_dragged_off_a_part_lets_go_and_dragged_back_is_held_again() {
	let mut faults = Vec::new();
	let (mut cx, window, _) = open(WIDE, |_| progress_full(clock::now_ms()), Place::Space { id: FULL.into(), page: SpacePage::Progress });
	faults.extend(drag_faults(&mut cx, window, &["ctl:nav:"], 3));
	click_and_settle(&mut cx, window, ctl("nav", "app"));
	faults.extend(drag_faults(&mut cx, window, &["ctl:menu:"], 3));
	let (mut cx, window, _) = open_fields(1500.);
	faults.extend(drag_faults(&mut cx, window, &["ctl:fields:follow", "ctl:fields:sounds"], 2));
	let (mut cx, window) = search(false);
	for row in rows_of_search(&mut cx, window).iter().take(2) {
		point_at(&mut cx, window, row);
		faults.extend(drags_off_and_back(&mut cx, window, row));
	}
	let now = clock::now_ms();
	let (mut cx, window, frame) = open(WIDE, move |_| views::with_data(now), Place::SavedLesson(CHAT_ID.into()));
	lesson_views::prepare(LessonShows::Picked, &mut cx, window, &frame);
	cx.update_window(window, |_, window, cx| {
		window.scroll(reg("scroll:lesson:column"), ScrollDelta::Pixels(point(px(0.), px(20_000.))), cx);
		window.render_frame(cx);
		window.render_frame(cx);
	})
	.unwrap();
	faults.extend(drag_faults(&mut cx, window, &["ctl:lesson:choice-", "ctl:lesson:sure-", "source-mark"], 6));
	check("a press dragged off", faults);
}

/// Two keys that count their presses: a plain one, and one that steps a number.
struct Counted {
	plain: usize,
	steps: usize,
}

impl Render for Counted {
	fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let plain = keys::plain("probe", "plain", "Mark done", cx).on_click(cx.listener(|this, _, _, _| this.plain += 1));
		let steps = keys::sign("probe", "steps", "+", cx).on_click(cx.listener(|this, _, _, _| this.steps += 1));
		div().flex().gap(px(8.)).p(px(16.)).child(plain).child(steps)
	}
}

#[test]
fn a_fast_run_of_presses_is_one_press_of_a_key_and_as_many_of_one_that_steps() {
	let mut cx = headless::context();
	let (window, counted) = headless::open(&mut cx, size(px(400.), px(120.)), |_, cx| cx.new(|_| Counted { plain: 0, steps: 0 }));
	for thing in ["plain", "steps"] {
		for click_count in [1, 2, 3] {
			press_counted(&mut cx, window, &ctl("probe", thing), click_count);
		}
	}
	assert_eq!(cx.update(|cx| (counted.read(cx).plain, counted.read(cx).steps)), (1, 3));
	press_counted(&mut cx, window, &ctl("probe", "plain"), 1);
	assert_eq!(cx.update(|cx| counted.read(cx).plain), 2, "a press of its own counts again");
}
