//! Getting around, clicked as a learner would: rule 7, every place reached from a control on
//! screen, with the sidebar docked and with it slid in over a narrow page; the narrow
//! sidebar and its dim; and the top bar's height.


use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, HeadlessAppContext, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, NavigationDirection, Pixels, PlatformInput, ScrollDelta, ScrollEvent, Window, point, px};
use gs_base::clock;

use super::rules;
use super::{click_and_settle, open, settle, views};
use crate::headless;
use crate::kit::{ctl, reg};
use crate::pages::{Place, SpacePage};

/// Each step's clicks, and the place they land at.
fn steps() -> Vec<(Vec<ElementId>, Place)> {
	let space = |id: &str, page| Place::Space { id: id.into(), page };
	let linear = space("spc_lin", SpacePage::Progress);
	let mut steps = vec![
		(vec![ctl("nav", "space-spc_prob")], space("spc_prob", SpacePage::Progress)),
		(vec![ctl("head", "space-graph")], space("spc_prob", SpacePage::Graph)),
		(vec![ctl("head", "space-graph")], space("spc_prob", SpacePage::Progress)),
		(vec![ctl("nav", "space-more-spc_prob"), ctl("menu", "edit-space")], space("spc_prob", SpacePage::Progress)),
		(vec![ctl("nav", "space-spc_lin")], linear.clone()),
	];
	for (thing, place) in [("settings", Place::Settings), ("keyboard-shortcuts", linear.clone()), ("release-notes", linear.clone()), ("report-a-bug", linear.clone())] {
		steps.push((vec![ctl("nav", "space-spc_lin"), ctl("nav", "app"), ctl("menu", thing)], place));
	}
	steps.push((vec![ctl("nav", "space-spc_lin"), ctl("nav", "search")], linear));
	// A chat in no space is found from the Menu's Unsorted chats.
	steps.push((vec![ctl("nav", "app"), ctl("menu", "unsorted-chats"), ctl("search", "lesson-chat_loose")], Place::SavedLesson("chat_loose".into())));
	steps
}

/// Scrolls the region `control` is in until the control is wholly in sight (and clear of any
/// floating corner card), as a learner scrolls a long page: with the pointer on the page clear of the
/// card, which takes the wheel itself, to the middle of the region's room above the card when it
/// stands across its column, else to the region's middle. A click lands on a control's middle, which
/// a half-shown control may not show. A control its region cannot scroll out from under a corner
/// card is a breach: the page's scroll lacks `corner_room::foot`.
pub(super) fn scroll_to(cx: &mut HeadlessAppContext, window: AnyWindowHandle, control: &ElementId) {
	let still_covered = cx
		.update_window(window, |_, window, cx| {
			// A card the control is part of does not cover it.
			let under = |window: &Window, own: &[ElementId], wanted: Bounds<Pixels>, notices: bool| {
				// The notices that leave by themselves: a control is shown clear of them but may end under them.
				let covers = |path: &[ElementId], name: &str| rules::corner_card(path).is_some_and(|card| card == name) || (notices && name == rules::NOTICES);
				window.elements().iter().any(|el| {
					el.path().last().is_some_and(|id| !own.contains(id) && matches!(id, ElementId::Name(name) if covers(el.path(), name.as_ref()))) && el.bounds().intersects(&wanted)
				})
			};
			for tries in 0..=4 {
				let found = window.try_find(control.clone())?;
				let region = found.path().iter().rev().find(|id| matches!(id, ElementId::Name(name) if name.starts_with("reg:scroll:"))).cloned()?;
				let scroll = window.find(region.clone());
				assert!(scroll.visible(), "{control:?} is in {region:?}, which is not shown");
				let (shown, wanted) = (scroll.bounds(), found.bounds());
				// A card the control is part of holds its region, so it takes no room from it.
				let card = window.try_find(reg("corner-card")).filter(|_| rules::corner_card(found.path()).is_none()).map(|card| card.bounds());
				// The foot of the room the region shows above the card where it stands across `left..right`.
				let clear_bottom = |left: Pixels, right: Pixels| card.filter(|card| card.left() < right && card.right() > left).map_or(shown.bottom(), |card| shown.bottom().min(card.top()).max(shown.top()));
				let clear_mid = |left: Pixels, right: Pixels| shown.top() + (clear_bottom(left, right) - shown.top()) / 2.;
				if found.visible() && wanted.top() >= shown.top() && wanted.bottom() <= shown.bottom() && !under(window, found.path(), wanted, true) {
					return None;
				}
				if tries == 4 {
					return under(window, found.path(), wanted, false).then(|| format!("{control:?}"));
				}
				let delta = clear_mid(wanted.left(), wanted.right()) - (wanted.top() + wanted.size.height / 2.);
				let x = shown.center().x;
				let position = point(x, clear_mid(x, x + px(1.)));
				window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position, ..Default::default() }), cx);
				window.dispatch_event(PlatformInput::Scroll(ScrollEvent { position, delta: ScrollDelta::Pixels(point(px(0.), delta)), ..Default::default() }), cx);
				window.render_frame(cx);
				window.render_frame(cx);
			}
			None
		})
		.unwrap();
	if let Some(name) = still_covered {
		panic!("{name} stays under a corner card at the end of its scroll: give its page's scroll corner_room::foot");
	}
}

/// Scrolls every key inside a shown page's scroll into sight, so `scroll_to` fails on any key its
/// page leaves under a corner card. A scroll hidden whole, as the space page under a file open over a
/// narrow window, draws no key.
pub(super) fn every_key_clears_the_corner(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
	let keys: Vec<ElementId> = cx
		.update_window(window, |_, window, _| {
			let shown_scroll = |path: &[ElementId]| {
				path.iter().rev().find(|id| matches!(id, ElementId::Name(name) if name.starts_with("reg:scroll:"))).is_some_and(|region| window.try_find(region.clone()).is_some_and(|region| region.visible()))
			};
			window
				.elements()
				.iter()
				.filter(|el| el.path().last().is_some_and(|id| matches!(id, ElementId::Name(name) if name.starts_with("ctl:"))) && shown_scroll(el.path()))
				.filter_map(|el| el.path().last().cloned())
				.collect()
		})
		.unwrap();
	for key in &keys {
		scroll_to(cx, window, key);
	}
}

/// Opens the corner card from its title where it rests as one, as a learner presses the title row,
/// and lets it grow; a card resting whole is left as it is.
pub(super) fn open_the_corner_card(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
	let title = ctl("corner-title", "open");
	if cx.update_window(window, |_, window, _| window.try_find(title.clone()).is_some()).unwrap() {
		click_in_sight(cx, window, title);
		settle(cx, window);
	}
}

/// Shows the open problem whole, as a learner would: it stands in the right column already, or
/// the plan bar's Open shows it over the chat.
pub(super) fn show_open_problem(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
	let open = ctl("lesson", "problem-open");
	if cx.update_window(window, |_, window, _| window.try_find(open.clone()).is_some()).unwrap() {
		click_and_settle(cx, window, open);
	}
}

/// Clicks `control` once its region has scrolled it into sight, where it is drawn.
pub(super) fn click_in_sight(cx: &mut HeadlessAppContext, window: AnyWindowHandle, control: ElementId) {
	scroll_to(cx, window, &control);
	cx.update_window(window, |_, window, cx| match sized_up(window, &control).map(|drawn| drawn.center()) {
		Some(position) => {
			window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position, ..Default::default() }), cx);
			window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position, click_count: 1, ..Default::default() }), cx);
			window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position, click_count: 1, ..Default::default() }), cx);
		}
		None => window.click(control, cx),
	})
	.unwrap();
}

/// Clicks `control` where it is drawn, once in sight, and lets the page settle.
pub(super) fn press_in_sight(cx: &mut HeadlessAppContext, window: AnyWindowHandle, control: ElementId) {
	click_in_sight(cx, window, control);
	settle(cx, window);
}

/// Presses `control` once in sight as the press number `click_count` of a double-click.
pub(super) fn press_counted(cx: &mut HeadlessAppContext, window: AnyWindowHandle, control: &ElementId, click_count: usize) {
	scroll_to(cx, window, control);
	cx.update_window(window, |_, window, cx| {
		let position = window.find(control.clone()).bounds().center();
		for event in [
			PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position, click_count, ..Default::default() }),
			PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position, click_count, ..Default::default() }),
		] {
			window.dispatch_event(event, cx);
			window.render_frame(cx);
		}
	})
	.unwrap();
	settle(cx, window);
}

/// Where `control` is drawn when it is among a space page's parts drawn one size up about their
/// corner: a test sees an element where it was laid out, before the size up.
pub(super) fn sized_up(window: &Window, control: &ElementId) -> Option<Bounds<Pixels>> {
	rules::SizedUp::of(&window.elements())?.drawn(&window.try_find(control.clone())?)
}

/// Walks every step in a window `width` wide.
fn walk(width: f32) -> (HeadlessAppContext, AnyWindowHandle) {
	let (mut cx, window, frame) = open(width, |_| views::with_data(clock::now_ms()), Place::Settings);
	for (clicks, place) in steps() {
		for control in &clicks {
			scroll_to(&mut cx, window, control);
			click_and_settle(&mut cx, window, control.clone());
		}
		assert_eq!(cx.update(|cx| frame.read(cx).place()), place, "after clicking {clicks:?} in a window {width} wide");
		// Close any dialog opened by the step (Search chats, Keyboard shortcuts) before the next
		// click; leave Graph open so the following step tests closing it via its top-bar toggle.
		if !matches!(place, Place::Space { page: SpacePage::Graph, .. }) {
			cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
			settle(&mut cx, window);
		}
	}
	(cx, window)
}

/// ⌘[ goes back through the places visited, past one whose space is gone, and ⌘] forward again,
/// also from a page where no field holds the keys.
#[test]
fn back_and_forward_keys_walk_the_places_visited() {
	let (mut cx, window, frame) = open(1100., |_| views::with_data(clock::now_ms()), Place::Settings);
	let space = |id: &str| Place::Space { id: id.into(), page: SpacePage::Progress };
	// `spc_span` lists only `chat_pret`, so opening its tab lands straight in that chat.
	let span = Place::SavedLesson("chat_pret".into());
	click_and_settle(&mut cx, window, ctl("nav", "space-spc_span"));
	// A space closed since its page was visited.
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(space("spc_closed"), cx)));
	// The row settles before the next click, as a learner sees a tab before clicking it.
	settle(&mut cx, window);
	click_and_settle(&mut cx, window, ctl("nav", "space-spc_prob"));
	for (key, to) in [("cmd-[", span.clone()), ("cmd-[", Place::Settings), ("cmd-]", span.clone()), ("cmd-]", space("spc_prob"))] {
		cx.update_window(window, |_, window, cx| window.press(key, cx)).unwrap();
		settle(&mut cx, window);
		assert_eq!(cx.update(|cx| frame.read(cx).place()), to, "after {key}");
	}
	// A mouse's side buttons do the same, even over floating glass panels.
	for (button, to) in [(NavigationDirection::Back, span), (NavigationDirection::Forward, space("spc_prob"))] {
		cx.update_window(window, |_, window, cx| {
			let position = window.bounds().size.center();
			window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Navigate(button), position, modifiers: Modifiers::default(), click_count: 1, first_mouse: false }), cx);
		})
		.unwrap();
		settle(&mut cx, window);
		assert_eq!(cx.update(|cx| frame.read(cx).place()), to, "after the {button:?} button");
	}
	// An open top-bar sheet or modal occludes mouse Back/Forward so it never navigates behind the overlay.
	click_and_settle(&mut cx, window, ctl("nav", "search"));
	cx.update_window(window, |_, window, cx| {
		let position = window.bounds().size.center();
		window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Navigate(NavigationDirection::Back), position, modifiers: Modifiers::default(), click_count: 1, first_mouse: false }), cx);
	})
	.unwrap();
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).place()), space("spc_prob"), "mouse Back navigated behind an open bar sheet");
	cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
	settle(&mut cx, window);
	click_and_settle(&mut cx, window, ctl("nav", "app"));
	click_and_settle(&mut cx, window, ctl("menu", "keyboard-shortcuts"));
	cx.update_window(window, |_, window, cx| {
		let position = window.bounds().size.center();
		window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Navigate(NavigationDirection::Back), position, modifiers: Modifiers::default(), click_count: 1, first_mouse: false }), cx);
	})
	.unwrap();
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).place()), space("spc_prob"), "mouse Back navigated behind an open modal dialog");
}

#[test]
fn every_place_is_reachable() {
	let (mut cx, window) = walk(1100.);
	click_and_settle(&mut cx, window, ctl("nav", "app"));
	headless::save_picture(&mut cx, window, "app-menu");
}

#[test]
fn every_place_is_reachable_at_narrow_width() {
	walk(720.);
}

#[test]
fn the_top_bar_holds_its_height_across_widths() {
	for width in [720., 900., 1100., 1500., 2200.] {
		let (mut cx, window, _frame) = open(width, |_| views::with_data(clock::now_ms()), Place::Settings);
		settle(&mut cx, window);
		let bar_h = cx.update_window(window, |_, window, _| f32::from(region_bounds(window, "reg:top-bar").expect("top-bar region").size.height)).unwrap();
		assert!((bar_h - 48.).abs() <= 1., "top bar at {width} was {bar_h}, expected 48");
	}
}

/// Where the region `name` lies, when it is drawn.
pub(super) fn region_bounds(window: &Window, name: &str) -> Option<Bounds<Pixels>> {
	window.elements().into_iter().find(|element| element.path().last().is_some_and(|id| rules::is_region(id, name))).map(|found| found.bounds())
}
