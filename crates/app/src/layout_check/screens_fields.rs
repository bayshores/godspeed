//! Layout, interaction, focus, motion and reduced-motion tests for fields and choices:
//! one-line field with error line, date and time pickers, switch, segmented choice, select list,
//! height-gliding fold, draggable pane edge, and file drop zone.

use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::base::{HourCycle, TimeFieldEvent, TimeFieldState, TimePrecision};
use gpui_kit::component::date_picker::{DatePickerEvent, DatePickerState};
use gpui_kit::component::input::InputState;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{
	AnyElement, AnyWindowHandle, App, Bounds, Context, ElementId, Entity, ExternalPaths, FileDropEvent, FocusHandle, Focusable as _, HeadlessAppContext, Modifiers, MouseButton, MouseDownEvent, MouseExitEvent, MouseMoveEvent,
	MouseUpEvent, PlatformInput, Render, SharedString, Subscription, Task, TestSupportExt as _, Window, div, point, px, size,
};
use jiff::civil::{Date, Time};

use super::rules::{self, Found};
use super::{HEIGHT, WIDTHS, click_and_settle, frames_asked_at_rest, settle};
use crate::headless;
use crate::kit::choice::{self, ChoiceOption, SelectSpec};
use crate::kit::date::{self, date_field, time_field};
use crate::kit::field::field;
use crate::kit::files_in::{DropSpec, PickOptions, drop_zone, pick_paths};
use crate::kit::fold::{FoldSpec, fold};
use crate::kit::keymap::Dismiss;
use crate::kit::keys;
use crate::kit::pane::{OnResize, PaneBounds, PaneEdge, PaneSpec, resizable_pane};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg, reg_fills};
use crate::look::ActiveLook as _;

const PAGE: &str = "fields";
const PANE_BOUNDS: PaneBounds = PaneBounds { initial: 240., min: 180., max: 360. };

pub(super) struct FieldsHarness {
	focus: FocusHandle,
	name_field: Entity<InputState>,
	error_field: Entity<InputState>,
	field_error: Option<SharedString>,
	date_picker: Entity<DatePickerState>,
	time_state: Entity<TimeFieldState>,
	switch_on: bool,
	switch_off: bool,
	segment: usize,
	select_picked: Option<usize>,
	fold_open: bool,
	fold_shut: bool,
	pane_width: f32,
	dropped: Vec<PathBuf>,
	last_date_change: Option<SharedString>,
	last_time_change: Option<Time>,
	_pick: Task<()>,
	_subs: Vec<Subscription>,
}

impl FieldsHarness {
	fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
		let name_field = cx.new(|cx| InputState::new(window, cx).placeholder("Space name"));
		let error_field = cx.new(|cx| InputState::new(window, cx).placeholder("Course code").default_value(""));
		let date_picker = cx.new(|cx| {
			let mut state = DatePickerState::new(window, cx).time_precision(TimePrecision::Minute).hour_cycle(HourCycle::H23).default_time(Time::constant(14, 0, 0, 0));
			state.set_date(Date::constant(2026, 11, 29), window, cx);
			state
		});
		let time_state = cx.new(|cx| {
			let mut state = TimeFieldState::new(window, cx).precision(TimePrecision::Minute).hour_cycle(HourCycle::H23);
			state.set_time(Time::constant(9, 30, 0, 0), window, cx);
			state
		});
		let _subs = vec![
			cx.subscribe(&date_picker, |this, _, event: &DatePickerEvent, cx| match event {
				DatePickerEvent::Change(value) => { this.last_date_change = value.format("%Y-%m-%d %H:%M"); cx.notify(); }
			}),
			cx.subscribe(&time_state, |this, _, event: &TimeFieldEvent, cx| match event {
				TimeFieldEvent::Change(time) => { this.last_time_change = Some(*time); cx.notify(); }
			}),
		];
		Self {
			focus: cx.focus_handle(), name_field, error_field, field_error: Some("Enter a course code before saving.".into()),
			date_picker, time_state, switch_on: true, switch_off: false, segment: 0, select_picked: Some(0),
			fold_open: true, fold_shut: false, pane_width: PANE_BOUNDS.initial,
			dropped: Vec::new(), last_date_change: None, last_time_change: None, _pick: Task::ready(()), _subs,
		}
	}

	fn render_choices(&self, entity: &Entity<Self>, window: &mut Window, cx: &mut App) -> AnyElement {
		let text_two = cx.look().tokens.text.two;
		let e1 = entity.clone();
		let sw_on = choice::switch(PAGE, "follow", self.switch_on, "Follow teacher", Rc::new(move |next, _, cx| e1.update(cx, |this, cx| { this.switch_on = next; cx.notify(); })), window, cx);
		let e2 = entity.clone();
		let sw_off = choice::switch(PAGE, "sounds", self.switch_off, "Sounds", Rc::new(move |next, _, cx| e2.update(cx, |this, cx| { this.switch_off = next; cx.notify(); })), window, cx);
		let e3 = entity.clone();
		let seg = choice::segmented(
			"theme", PAGE,
			vec![ChoiceOption { id: "seg-quiet".into(), label: "Quiet".into() }, ChoiceOption { id: "seg-medium".into(), label: "Medium".into() }, ChoiceOption { id: "seg-large".into(), label: "Large".into() }],
			self.segment,
			Rc::new(move |idx, _, cx| e3.update(cx, |this, cx| { this.segment = idx; cx.notify(); })),
			window, cx,
		);
		let e4 = entity.clone();
		let sel = choice::select(
			SelectSpec {
				id: "model-select".into(), page: PAGE, thing: "model".into(), name: "Model".into(), placeholder: "Choose a model".into(),
				options: vec![
					ChoiceOption { id: "opt-sonnet".into(), label: "Claude Sonnet".into() },
					ChoiceOption { id: "opt-opus".into(), label: "Claude Opus".into() },
					ChoiceOption { id: "opt-haiku".into(), label: "Claude Haiku".into() },
				],
				picked: self.select_picked,
			},
			Rc::new(move |idx, _, cx| e4.update(cx, |this, cx| { this.select_picked = Some(idx); cx.notify(); })),
			window, cx,
		);
		h_flex().w_full().gap(px(16.)).items_center().flex_wrap()
			.child(h_flex().gap(px(8.)).items_center().child(sw_on).child(Words::new("Follow", Role::Ui, text_two).named(PAGE, "follow-label")))
			.child(h_flex().gap(px(8.)).items_center().child(sw_off).child(Words::new("Sounds", Role::Ui, text_two).named(PAGE, "sounds-label")))
			.child(seg)
			.child(div().w(px(200.)).flex_none().child(sel))
			.into_any_element()
	}

	fn render_folds_and_drop(&self, entity: &Entity<Self>, window: &mut Window, cx: &mut App) -> AnyElement {
		let tokens = &cx.look().tokens;
		let (raised_bg, text_one, text_two) = (tokens.surface.raised, tokens.text.one, tokens.text.two);
		let e1 = entity.clone();
		let open_fold = fold(
			FoldSpec { page: PAGE, thing: "fold-open".into(), motion_key: "fields:fold-open".into(), title: "Study notes".into(), count: Some("2".into()), open: self.fold_open, card: false },
			v_flex().w_full().px(px(12.)).py(px(8.)).gap(px(4.))
				.child(Words::new("Lecture 1 — Bayes' rule", Role::Body, text_one).named(PAGE, "fold-row-1"))
				.child(Words::new("Lecture 2 — Conditional probability", Role::Body, text_two).named(PAGE, "fold-row-2")),
			move |_, _, cx| e1.update(cx, |this, cx| { this.fold_open = !this.fold_open; cx.notify(); }),
			window, cx,
		);
		let e2 = entity.clone();
		let shut_fold = fold(
			FoldSpec { page: PAGE, thing: "fold-shut".into(), motion_key: "fields:fold-shut".into(), title: "Earlier weeks".into(), count: Some("3".into()), open: self.fold_shut, card: false },
			div().px(px(12.)).py(px(8.)).child(Words::new("Archived notes", Role::Body, text_two).named(PAGE, "fold-shut-row")),
			move |_, _, cx| e2.update(cx, |this, cx| { this.fold_shut = !this.fold_shut; cx.notify(); }),
			window, cx,
		);
		let e3 = entity.clone();
		let pick_btn = keys::plain(PAGE, "pick-files", "Choose files", cx).on_click(move |_, _, cx| {
			let target = e3.clone();
			let task = pick_paths(
				PickOptions { files: true, directories: false, multiple: true, prompt: Some("Add study files".into()) },
				Rc::new(move |paths, cx| target.update(cx, |this, cx| { this.dropped = paths; cx.notify(); })),
				|_, _| {},
				cx,
			);
			e3.update(cx, |this, _| this._pick = task);
		});
		let e4 = entity.clone();
		let drop_box = drop_zone(
			DropSpec { id: ElementId::Name("drop-zone:fields:files".into()), page: PAGE, thing: "files".into(), label: "Drop files to add them".into() },
			h_flex().w_full().p(px(16.)).gap(px(12.)).items_center().justify_between().rounded(px(8.)).bg(raised_bg)
				.child(Words::new("Drag PDFs, slides or notes here.", Role::Body, text_two).named(PAGE, "drop-hint"))
				.child(pick_btn),
			Rc::new(move |paths, cx| e4.update(cx, |this, cx| { this.dropped = paths; cx.notify(); })),
			cx,
		);
		v_flex().w_full().gap(px(12.)).child(open_fold).child(shut_fold).child(drop_box).into_any_element()
	}
}

impl Render for FieldsHarness {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let entity = cx.entity();
		let tokens = &cx.look().tokens;
		let (frame_bg, page_bg, text_one, text_three) = (tokens.surface.bar, tokens.surface.page, tokens.text.one, tokens.text.three);
		let plain_input = field(PAGE, "name", "Name", &self.name_field, None, window, cx);
		let errored_input = field(PAGE, "code", "Code", &self.error_field, self.field_error.clone(), window, cx);
		let date_input = date_field(PAGE, "due-date", &self.date_picker, "Pick a date", None, window, cx);
		let time_input = time_field(PAGE, "due-time", &self.time_state, None, window, cx);
		let choices = self.render_choices(&entity, window, cx);
		let folds_and_drop = self.render_folds_and_drop(&entity, window, cx);
		let form = v_flex()
			.id(reg_fills("fields:form", "main form column fills the page beside the resizable pane"))
			.flex_1().min_w_0().h_full().p(px(24.)).gap(px(16.)).bg(page_bg)
			.child(Words::new("Fields and choices", Role::Title, text_one).named(PAGE, "title"))
			.child(h_flex().w_full().gap(px(12.)).items_start().child(div().flex_1().min_w_0().child(plain_input)).child(div().flex_1().min_w_0().child(errored_input)))
			.child(h_flex().w_full().gap(px(12.)).items_center().child(div().flex_1().min_w_0().child(date_input)).child(time_input))
			.child(choices)
			.child(folds_and_drop)
			.test_support();
		let pane_body = v_flex()
			.id(reg_fills("fields:pane", "docked side pane stretches to the window's height"))
			.size_full().p(px(20.)).gap(px(8.)).bg(page_bg)
			.child(Words::new("Side pane", Role::Section, text_one).named(PAGE, "pane-title"))
			.child(Words::new(format!("{} pt wide", self.pane_width.round() as i32), Role::Ui, text_three).named(PAGE, "pane-width"))
			.test_support();
		let set_width: OnResize = Rc::new(move |next, _, cx| entity.update(cx, |this, cx| { this.pane_width = next; cx.notify(); }));
		let pane = resizable_pane(
			PaneSpec { page: PAGE, thing: "edge".into(), width: self.pane_width, bounds: PANE_BOUNDS },
			pane_body,
			PaneEdge { resize: set_width.clone(), reset: set_width, grab: Rc::new(|_| {}) },
			window, cx,
		);
		h_flex()
			.id(reg_fills("fields:shell", "outer window frame fills the viewport"))
			.key_context(crate::kit::keymap::FRAME)
			.test_support()
			.track_focus(&self.focus)
			.on_action(cx.listener(|this, _: &Dismiss, window, cx| {
				if window.context_stack().iter().any(|c| c.contains("Input") || c.contains("TimeField")) {
					window.focus(&this.focus, cx);
				}
			}))
			.size_full().p(px(8.)).gap(px(8.)).bg(frame_bg).child(form).child(pane)
	}
}

pub(super) fn open_fields(width: f32) -> (HeadlessAppContext, AnyWindowHandle, Entity<FieldsHarness>) {
	let mut cx = headless::context();
	let (window, view) = headless::open(&mut cx, size(px(width), px(HEIGHT)), |window, cx| cx.new(|cx| FieldsHarness::new(window, cx)));
	settle(&mut cx, window);
	(cx, window, view)
}

fn press(cx: &mut HeadlessAppContext, window: AnyWindowHandle, key: &str) { cx.update_window(window, |_, window, cx| window.press(key, cx)).unwrap(); }
fn shows(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) -> bool { cx.update_window(window, |_, window, _| window.try_find(id).is_some()).unwrap() }
fn focused_handle(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Option<FocusHandle> { cx.update_window(window, |_, window, cx| window.focused(cx)).unwrap() }

fn focused_ctl(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Option<String> {
	cx.update_window(window, |_, window, _| {
		window.elements().into_iter().filter(|el| el.focused() == Some(true)).flat_map(|el| el.path().iter().rev().cloned().collect::<Vec<_>>()).find_map(|id| match id {
			ElementId::Name(name) if name.starts_with("ctl:fields:") => Some(name.to_string()),
			_ => None,
		})
	}).unwrap()
}

fn focus_ctl(cx: &mut HeadlessAppContext, window: AnyWindowHandle, target: &str) {
	for _ in 0..32 {
		if focused_ctl(cx, window).as_deref() == Some(target) {
			settle(cx, window);
			return;
		}
		press(cx, window, "tab");
	}
	panic!("Tab did not reach {target}; ended at {:?}", focused_ctl(cx, window));
}

#[test]
fn field_types_steps_fill_shows_error_and_esc_blurs() {
	let (mut cx, window, view) = open_fields(1500.);
	assert!(shows(&mut cx, window, ElementId::Name("txt:fields:code-error".into())), "error line not shown");
	let (bounds, rest_tone, focused_tone) = cx.update_window(window, |_, window, cx| {
		let look = &cx.look().tokens.glass;
		(window.find(ctl(PAGE, "name")).bounds(), headless::pixel_of(look.well.fill), headless::pixel_of(look.well_focus.fill))
	}).unwrap();
	let corner = Bounds::new(point(bounds.left() + px(6.), bounds.top() + px(6.)), size(px(6.), px(6.)));
	assert_eq!(headless::differing(&headless::picture(&mut cx, window, "fields-input-rest"), corner, rest_tone, 4), 0, "unfocused field did not paint rest fill");
	cx.update_window(window, |_, window, cx| { let s = view.read(cx).name_field.clone(); s.update(cx, |i, cx| i.focus(window, cx)); }).unwrap();
	settle(&mut cx, window);
	assert_eq!(headless::differing(&headless::picture(&mut cx, window, "fields-input-focused"), corner, focused_tone, 4), 0, "focused field did not step fill up");
	cx.update_window(window, |_, window, cx| window.input("Linear Algebra", cx)).unwrap();
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| view.read(cx).name_field.read(cx).value().to_string()), "Linear Algebra");
	press(&mut cx, window, "escape");
	settle(&mut cx, window);
	assert!(!cx.update_window(window, |_, window, cx| view.read(cx).name_field.read(cx).focus_handle(cx).is_focused(window)).unwrap(), "Esc did not blur field");
}

#[test]
fn date_and_time_open_calendar_pick_date_edit_time_and_esc_restores_focus() {
	let (mut cx, window, view) = open_fields(1500.);
	let trigger_focus = cx.update(|cx| view.read(cx).date_picker.read(cx).focus_handle(cx));
	cx.update_window(window, |_, window, cx| trigger_focus.focus(window, cx)).unwrap();
	settle(&mut cx, window);
	press(&mut cx, window, "enter");
	settle(&mut cx, window);
	// The calendar hangs level with the field's own left edge, as a select's list does. The Kit's
	// pop-up is not among the drawn elements, so its glass is read off the picture.
	let (field, sheet) = cx.update_window(window, |_, window, cx| (window.find(ctl(PAGE, "due-date")).bounds(), headless::pixel_of(cx.theme().popover))).unwrap();
	let edge = Bounds::new(point(field.left() + px(4.), field.bottom() + px(30.)), size(px(6.), px(40.)));
	let picture = headless::picture(&mut cx, window, "fields-date-open-1500");
	assert_eq!(headless::differing(&picture, edge, sheet, 4), 0, "the calendar does not begin at the field's left edge");
	cx.update_window(window, |_, window, cx| {
		let picker = view.read(cx).date_picker.clone();
		picker.update(cx, |s, cx| s.set_date_time(Date::constant(2026, 12, 3).to_datetime(Time::constant(15, 45, 0, 0)), window, cx));
	}).unwrap();
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| date::format_date_time(view.read(cx).date_picker.read(cx).date_time().start().expect("date set"), TimePrecision::Minute, HourCycle::H23)), "2026-12-03 15:45");
	press(&mut cx, window, "enter");
	settle(&mut cx, window);
	press(&mut cx, window, "escape");
	settle(&mut cx, window);
	assert_eq!(focused_handle(&mut cx, window), Some(trigger_focus), "Esc did not keep focus on date trigger");
	cx.update_window(window, |_, window, cx| { let f = view.read(cx).time_state.read(cx).focus_handle(cx); f.focus(window, cx); }).unwrap();
	settle(&mut cx, window);
	press(&mut cx, window, "up");
	press(&mut cx, window, "right");
	press(&mut cx, window, "up");
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| view.read(cx).time_state.read(cx).time()), Time::constant(10, 31, 0, 0));
	assert_eq!(cx.update(|cx| view.read(cx).last_time_change), Some(Time::constant(10, 31, 0, 0)));
}

#[test]
fn switch_and_segmented_toggle_by_click_and_keyboard_and_settle_at_rest() {
	let (mut cx, window, view) = open_fields(1500.);
	click_and_settle(&mut cx, window, ctl(PAGE, "follow"));
	assert!(!cx.update(|cx| view.read(cx).switch_on));
	focus_ctl(&mut cx, window, "ctl:fields:follow");
	press(&mut cx, window, "space");
	settle(&mut cx, window);
	assert!(cx.update(|cx| view.read(cx).switch_on));
	press(&mut cx, window, "enter");
	settle(&mut cx, window);
	assert!(!cx.update(|cx| view.read(cx).switch_on));
	click_and_settle(&mut cx, window, ctl(PAGE, "seg-medium"));
	assert_eq!(cx.update(|cx| view.read(cx).segment), 1);
	focus_ctl(&mut cx, window, "ctl:fields:seg-medium");
	press(&mut cx, window, "right");
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| view.read(cx).segment), 2);
	assert_eq!(focused_ctl(&mut cx, window).as_deref(), Some("ctl:fields:seg-large"));
	press(&mut cx, window, "left");
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| view.read(cx).segment), 1);
	assert_eq!(focused_ctl(&mut cx, window).as_deref(), Some("ctl:fields:seg-medium"));
	// Wrapping Left from index 0 moves both selection and focus to the last option.
	press(&mut cx, window, "left");
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| view.read(cx).segment), 0);
	assert_eq!(focused_ctl(&mut cx, window).as_deref(), Some("ctl:fields:seg-quiet"));
	press(&mut cx, window, "left");
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| view.read(cx).segment), 2, "Left from index 0 did not wrap selection");
	assert_eq!(focused_ctl(&mut cx, window).as_deref(), Some("ctl:fields:seg-large"), "Left from index 0 did not wrap focus");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0);
}

#[test]
fn select_opens_menu_picks_by_arrows_and_enter_and_esc_restores_focus() {
	let (mut cx, window, view) = open_fields(1500.);
	focus_ctl(&mut cx, window, "ctl:fields:model");
	let before = focused_handle(&mut cx, window);
	click_and_settle(&mut cx, window, ctl(PAGE, "model"));
	assert!(shows(&mut cx, window, reg("menu:model-select")));
	headless::save_picture(&mut cx, window, "fields-select-open-1500");
	press(&mut cx, window, "escape");
	settle(&mut cx, window);
	assert!(!shows(&mut cx, window, reg("menu:model-select")));
	assert_eq!(focused_handle(&mut cx, window), before);
	click_and_settle(&mut cx, window, ctl(PAGE, "model"));
	// No row is lit on open: the first Down lights the first row, the second the next.
	press(&mut cx, window, "down");
	press(&mut cx, window, "down");
	press(&mut cx, window, "enter");
	settle(&mut cx, window);
	assert!(!shows(&mut cx, window, reg("menu:model-select")));
	assert_eq!(cx.update(|cx| view.read(cx).select_picked), Some(1));
}

#[test]
fn fold_toggles_open_and_shut_and_glides_height_to_rest() {
	let (mut cx, window, view) = open_fields(1500.);
	let body_id = ElementId::Name("glide:fields:fold-open".into());
	let open_h = cx.update_window(window, |_, window, _| f32::from(window.find(body_id.clone()).bounds().size.height)).unwrap();
	assert!(open_h > 20.);
	click_and_settle(&mut cx, window, ctl(PAGE, "fold-open"));
	assert!(!cx.update(|cx| view.read(cx).fold_open));
	assert!(cx.update_window(window, |_, window, _| f32::from(window.find(body_id.clone()).bounds().size.height)).unwrap() < 1.);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0);
	click_and_settle(&mut cx, window, ctl(PAGE, "fold-open"));
	assert!((cx.update_window(window, |_, window, _| f32::from(window.find(body_id).bounds().size.height)).unwrap() - open_h).abs() < 1.);
}

#[test]
fn pane_edge_clamps_drag_keyboard_and_double_click_reset() {
	let (mut cx, window, view) = open_fields(1500.);
	focus_ctl(&mut cx, window, "ctl:fields:edge");
	press(&mut cx, window, "left");
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| view.read(cx).pane_width), PANE_BOUNDS.initial + 16.);
	press(&mut cx, window, "home");
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| view.read(cx).pane_width), PANE_BOUNDS.min);
	press(&mut cx, window, "end");
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| view.read(cx).pane_width), PANE_BOUNDS.max);
	press(&mut cx, window, "left");
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| view.read(cx).pane_width), PANE_BOUNDS.max);
	let center = cx.update_window(window, |_, window, _| window.find(ctl(PAGE, "edge")).bounds().center()).unwrap();
	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: center, click_count: 1, ..Default::default() }), cx);
		window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { pressed_button: Some(MouseButton::Left), position: point(center.x + px(40.), center.y), ..Default::default() }), cx);
		window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { pressed_button: Some(MouseButton::Left), position: point(center.x + px(60.), center.y), ..Default::default() }), cx);
		window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: point(center.x + px(60.), center.y), click_count: 1, ..Default::default() }), cx);
	}).unwrap();
	settle(&mut cx, window);
	assert!((PANE_BOUNDS.min..PANE_BOUNDS.max).contains(&cx.update(|cx| view.read(cx).pane_width)));
	let center = cx.update_window(window, |_, window, _| window.find(ctl(PAGE, "edge")).bounds().center()).unwrap();
	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: center, click_count: 2, ..Default::default() }), cx);
		window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: center, click_count: 2, ..Default::default() }), cx);
	}).unwrap();
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| view.read(cx).pane_width), PANE_BOUNDS.initial);
}

/// A pane's edge lights under the pointer and goes dark when the pointer leaves the window, which
/// sends no last move.
#[test]
fn pane_edge_goes_dark_when_the_pointer_leaves_the_window() {
	let (mut cx, window, _) = open_fields(1500.);
	let edge = cx.update_window(window, |_, window, _| window.find(ctl(PAGE, "edge")).bounds()).unwrap();
	let rest = headless::picture(&mut cx, window, "fields-edge-rest");
	super::hover_contrast::hover_at(&mut cx, window, edge.center());
	let lit = super::differing_from(&headless::picture(&mut cx, window, "fields-edge-hovered"), &rest, edge, 8);
	assert!(lit > 0, "the pane's edge does not light under the pointer");
	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(PlatformInput::MouseExited(MouseExitEvent { position: point(px(-40.), edge.center().y), pressed_button: None, modifiers: Modifiers::default() }), cx);
	})
	.unwrap();
	cx.background_executor.advance_clock(std::time::Duration::from_secs(2));
	settle(&mut cx, window);
	let still = super::differing_from(&headless::picture(&mut cx, window, "fields-edge-left"), &rest, edge, 8);
	assert_eq!(still, 0, "the pane's edge stays lit after the pointer left the window");
}

#[test]
fn drop_zone_delivers_dropped_external_paths() {
	let (mut cx, window, view) = open_fields(1500.);
	let drop_label = ElementId::Name("txt:fields:files-drop".into());
	assert!(!shows(&mut cx, window, drop_label.clone()), "drop overlay shown before drag");
	let dropped = vec![PathBuf::from("/tmp/syllabus.pdf"), PathBuf::from("/tmp/notes.md")];
	let (position, drop_bounds) = cx
		.update_window(window, |_, window, _| {
			let bounds = window.find(ElementId::Name("drop-zone:fields:files".into())).bounds();
			(bounds.center(), bounds)
		})
		.unwrap();
	let before = headless::picture(&mut cx, window, "fields-drop-before");
	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(PlatformInput::FileDrop(FileDropEvent::Entered { position, paths: ExternalPaths(dropped.clone().into()) }), cx);
		window.render_frame(cx);
	})
	.unwrap();
	assert!(shows(&mut cx, window, drop_label.clone()), "FileDropEvent::Entered did not mount drop overlay");
	let sample = Bounds::new(point(drop_bounds.left() + px(4.), drop_bounds.top() + px(4.)), size(px(8.), px(8.)));
	// The overlay is see-through, so it shows as a lift of the picture under it, not as one color.
	let lifted = super::differing_from(&headless::picture(&mut cx, window, "fields-drop-entered"), &before, sample, 8);
	assert!(lifted > 0, "drop overlay did not paint tokens.drop.fill over content");
	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(PlatformInput::FileDrop(FileDropEvent::Submit { position }), cx);
		window.render_frame(cx);
	})
	.unwrap();
	assert_eq!(cx.update(|cx| view.read(cx).dropped.clone()), dropped);
	assert!(!shows(&mut cx, window, drop_label), "drop overlay stayed mounted after Submit");
}

#[test]
pub(super) fn all_fields_pass_layout_at_the_four_widths() {
	for (width, _) in WIDTHS {
		let (mut cx, window, _view) = open_fields(width);
		if (width - 1500.).abs() < 1. {
			headless::save_picture(&mut cx, window, "fields-overview-1500");
		}
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "fields at {width} asked for frames at rest");
		check_harness(&mut cx, window, &format!("fields closed at {width}"));
		click_and_settle(&mut cx, window, ctl(PAGE, "model"));
		let (found, viewport) = cx.update_window(window, |_, window, _| (Found::all(&window.elements()), window.viewport_size())).unwrap();
		let part = rules::within(found, "reg:menu:model-select");
		assert!(!part.is_empty(), "select menu at {width} not drawn");
		let breaches = [rules::inside_the_window(&part, viewport), rules::not_covered(&part), rules::no_text_cut_off(&part)].concat();
		assert!(breaches.is_empty(), "select menu at {width}:\n{}", breaches.join("\n"));
		press(&mut cx, window, "escape");
		settle(&mut cx, window);
		cx.update(|cx| cx.set_reduce_motion(true));
		cx.update_window(window, |_, window, cx| window.blur(cx)).unwrap();
		click_and_settle(&mut cx, window, ctl(PAGE, "follow"));
		click_and_settle(&mut cx, window, ctl(PAGE, "fold-open"));
		assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "reduced motion at {width} asked for frames at rest");
		check_harness(&mut cx, window, &format!("fields reduced motion at {width}"));
	}
}

fn check_harness(cx: &mut HeadlessAppContext, window: AnyWindowHandle, label: &str) {
	let (found, viewport) = cx.update_window(window, |_, window, _| (Found::all(&window.elements()), window.viewport_size())).unwrap();
	let breaches = [rules::inside_the_window(&found, viewport), rules::not_covered(&found), rules::no_text_cut_off(&found), rules::hollow_boxes(&found)].concat();
	assert!(breaches.is_empty(), "{label}:\n{}", breaches.join("\n"));
	let mut seen: Vec<String> = Vec::new();
	for _ in 0..24 {
		press(cx, window, "tab");
		if let Some(name) = focused_ctl(cx, window) && !seen.contains(&name) {
			seen.push(name);
		}
	}
	for needed in ["ctl:fields:name", "ctl:fields:due-date", "ctl:fields:due-time", "ctl:fields:follow", "ctl:fields:seg-quiet", "ctl:fields:model", "ctl:fields:fold-open", "ctl:fields:edge"] {
		assert!(seen.iter().any(|got| got == needed), "{label}: Tab never reached {needed}; reached {seen:?}");
	}
}
