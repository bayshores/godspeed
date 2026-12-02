//! The right-edge strip's **Peek sheet** (`reg:teacher-popover`): slides horizontally out from
//! top-right beside the 28 px right-edge strip (`top: bar_h, right: strip_w`) in 220 ms ease-out
//! (110 ms exit), with top-left & bottom-right 8×8 px stepped concave nooks, flush top/right
//! edges + stepped bottom-left corner, and staggered rows (`50 ms + 28 ms * i`, `8 px` from right).
//! Opens on hovering the right strip, or from the keyboard on its key, and closes on Esc, outside
//! press, or pointer leave.

use std::time::Duration;

use gpui_kit::base::actions::Cancel;
use gpui_kit::base::Selectable as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
	AnyElement, App, Context, ElementId, Entity, FocusHandle, Global, MouseButton, SharedString, TestSupportExt as _, WeakEntity, Window, anchored, deferred, div, point, px,
};

use super::dialog;
use super::keys::{Key, KeyKind};
use super::marks::square;
use super::pixel::{self, NOOK_SIZE, NookKind, SHEET_STEP};
use super::pixel_icon::{PixelGlyph, PixelIcon};
use super::popup::OnAction;
use super::words::{Role, Words};
use super::{ctl, reg};
use crate::motion::fill;
use crate::frame::Frame;
use crate::look::ActiveLook as _;
use crate::motion::Travel;
use crate::motion::moment::Moment;
use crate::pages::Place;
use crate::pages::activity::TeacherPopoverModel;

pub(crate) const POPOVER_ID: &str = "teacher-popover";
const POPOVER_W: f32 = 300.;
/// Drawn over page & docked Activity, under dialogs (10).
const PEEK_LAYER: usize = 8;

/// Live state for the window's single right-strip Peek sheet.
struct PeekState {
	open: bool,
	passive: bool,
	strip_hover: bool,
	sheet_hover: bool,
	opened: Option<Moment>,
	closing: Option<Moment>,
	focus: FocusHandle,
	back_to: Option<FocusHandle>,
}

impl PeekState {
	fn new(cx: &mut App) -> PeekState {
		PeekState {
			open: false,
			passive: false,
			strip_hover: false,
			sheet_hover: false,
			opened: None,
			closing: None,
			focus: cx.focus_handle(),
			back_to: None,
		}
	}

	fn is_shown(&self) -> bool {
		self.open || self.closing.is_some()
	}

	fn open_click(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.open && !self.passive {
			self.close(window, cx);
			return;
		}
		if !self.open {
			self.back_to = window.focused(cx);
			self.opened = Some(Moment::now(cx));
		}
		self.open = true;
		self.passive = false;
		self.closing = None;
		window.focus(&self.focus, cx);
		cx.notify();
	}

	fn set_strip_hover(&mut self, over: bool, has_items: bool, window: &mut Window, cx: &mut Context<Self>) {
		self.strip_hover = over;
		if over && has_items && !self.open {
			self.open = true;
			self.passive = true;
			self.opened = Some(Moment::now(cx));
			self.closing = None;
			cx.notify();
		} else if !over && !self.sheet_hover && self.passive && self.open {
			self.close(window, cx);
		}
	}

	fn set_sheet_hover(&mut self, over: bool, window: &mut Window, cx: &mut Context<Self>) {
		self.sheet_hover = over;
		if !over && !self.strip_hover && self.passive && self.open {
			self.close(window, cx);
		}
	}

	fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if !self.open {
			return;
		}
		self.open = false;
		self.passive = false;
		self.closing = Some(Moment::now(cx));
		let restore = self.back_to.take();
		if self.focus.contains_focused(window, cx) {
			match restore {
				Some(back) => window.focus(&back, cx),
				None => window.blur(cx),
			}
		}
		cx.notify();
	}
}

#[derive(Default)]
struct PeekSlot(Option<(WeakEntity<PeekState>, gpui_kit::EntityId)>);

impl Global for PeekSlot {}

fn register_peek(state: &Entity<PeekState>, parent: gpui_kit::EntityId, cx: &mut App) {
	cx.set_global(PeekSlot(Some((state.downgrade(), parent))));
}

fn current_peek(cx: &App) -> Option<(Entity<PeekState>, gpui_kit::EntityId)> {
	let (weak, parent) = cx.try_global::<PeekSlot>()?.0.as_ref()?;
	Some((weak.upgrade()?, *parent))
}

/// Whether the strip's Peek sheet is currently open or playing its exit slide.
pub(crate) fn is_peek_shown(cx: &App) -> bool {
	current_peek(cx).is_some_and(|(state, _)| state.read(cx).is_shown())
}

/// Notifies Peek when the pointer enters or leaves the right-edge strip.
pub(crate) fn on_strip_hover(over: bool, has_items: bool, window: &mut Window, cx: &mut App) {
	if let Some((state, parent)) = current_peek(cx) {
		state.update(cx, |s, cx| s.set_strip_hover(over, has_items, window, cx));
		cx.notify(parent);
	}
}

/// Immediately clears Peek when the full Activity panel opens so Peek never lingers over the page.
pub(crate) fn dismiss_peek(window: &mut Window, cx: &mut App) {
	if let Some((state, _)) = current_peek(cx)
		&& state.read(cx).is_shown()
	{
		state.update(cx, |s, cx| {
			s.open = false;
			s.passive = false;
			s.closing = None;
			let restore = s.back_to.take();
			if s.focus.contains_focused(window, cx) {
				match restore {
					Some(back) => window.focus(&back, cx),
					None => window.blur(cx),
				}
			}
			cx.notify();
		});
	}
}

/// Draws the strip's peek trigger button (`ctl:nav:teacher-peek`, with notice-arrival highlight
/// flash) and its horizontally sliding top-right Peek sheet when open or leaving.
/// `on_press` is what a pointer press anywhere on the strip does, this key too.
pub(crate) fn teacher_popover(frame: &Entity<Frame>, model: &TeacherPopoverModel, (flash_lit, on_press): (bool, OnAction), window: &mut Window, cx: &mut App) -> AnyElement {
	let state = window.use_keyed_state(ElementId::Name("peek-state".into()), cx, |_, cx| PeekState::new(cx));
	let parent = window.current_view();
	register_peek(&state, parent, cx);
	let leave_mv = cx.look().moves.pop.leave;
	let gone = state.read(cx).closing.is_some_and(|c| c.at(leave_mv, Duration::ZERO, Travel::Place, window, cx) >= 1.);
	if gone {
		state.update(cx, |s, _| s.closing = None);
	}
	let (is_open, opened, closing, focus) = {
		let s = state.read(cx);
		(s.open, s.opened, s.closing, s.focus.clone())
	};
	let bar_t = cx.look().tokens.bar;
	let badge_count = count_items(model);
	let has_urgent = model.waits_at.is_some();
	let count_box = (badge_count > 0).then(|| {
		let (bg, fg) = if has_urgent || flash_lit { (bar_t.highlight, bar_t.ink) } else { (bar_t.hover, bar_t.ink) };
		div()
			.min_w(px(20.))
			.h(px(20.))
			.px(px(4.))
			.flex()
			.items_center()
			.justify_center()
			.bg(bg)
			.child(Words::new(badge_count.to_string(), Role::Count, fg).named("strip", "waiting"))
	});
	let toggle_state = state.clone();
	let mut trigger = Key::new(ctl("nav", "teacher-peek"), KeyKind::Bar)
		.w_full()
		.py(px(6.))
		.corner(px(0.))
		.flex_col()
		.justify_center()
		.gap(px(4.))
		.selected(is_open)
		.children(count_box)
		.child(PixelIcon::new(PixelGlyph::Chevron).rotate(180).color(if has_urgent { bar_t.soon } else { bar_t.muted }))
		// The pointer opens the peek by hovering the strip; from the keyboard this key opens it.
		.on_click(move |event, window, cx| {
			if event.is_keyboard() {
				toggle_state.update(cx, |s, cx| s.open_click(window, cx));
				cx.notify(parent);
			} else {
				on_press(window, cx);
			}
		});
	if !is_open {
		trigger = trigger.tip(format!("{} updates", model.teacher));
	}
	let overlay = (is_open || closing.is_some()).then(|| peek_overlay(frame, model, (&state, parent, &focus), (is_open, opened, closing), window, cx));
	div().w_full().child(trigger).children(overlay).into_any_element()
}

pub(crate) fn count_items(model: &TeacherPopoverModel) -> usize {
	model.ready_lessons.len()
		+ usize::from(model.waits_at.is_some())
		+ usize::from(model.go_offer.is_some())
		+ usize::from(model.due_soon.is_some())
		+ model.background_count
}

fn stagger_side(open: bool, opened: Option<Moment>, closing: Option<Moment>, index: usize, window: &mut Window, cx: &App) -> (f32, gpui_kit::Pixels) {
	let pop = cx.look().moves.pop;
	if !open {
		let left = closing.map_or(1., |m| m.at(pop.leave, Duration::ZERO, Travel::Tone, window, cx));
		return (1. - left, px(0.));
	}
	let Some(at) = opened else { return (1., px(0.)) };
	let delay = Duration::from_millis(50 + 28 * (index.min(3) as u64));
	let op = at.at(pop.enter, delay, Travel::Tone, window, cx);
	let slide = at.at(pop.enter, delay, Travel::Place, window, cx);
	(op, px(8. * (1. - slide)))
}

fn peek_body(
	frame: &Entity<Frame>,
	model: &TeacherPopoverModel,
	close_fn: &OnAction,
	(is_open, opened, closing): (bool, Option<Moment>, Option<Moment>),
	(width, max_h): (gpui_kit::Pixels, gpui_kit::Pixels),
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let bar_t = cx.look().tokens.bar;
	let status_line: SharedString = if model.waits_at.is_some() {
		"Needs your answer".into()
	} else if !model.ready_lessons.is_empty() {
		"Your turn".into()
	} else if model.background_count > 0 {
		format!("{} running in background", model.background_count).into()
	} else {
		"Updates".into()
	};
	let (h_op, h_dx) = stagger_side(is_open, opened, closing, 0, window, cx);
	let head = h_flex()
		.relative()
		.left(h_dx)
		.opacity(h_op)
		.w_full()
		.px(px(16.))
		.py(px(10.))
		.gap(px(8.))
		.items_baseline()
		.child(Words::new(model.teacher.clone(), Role::Key, bar_t.ink).named("teacher-popover", "teacher"))
		.child(div().flex_1())
		.child(Words::new(status_line, Role::Small, if model.waits_at.is_some() { bar_t.soon } else { bar_t.muted }).named("teacher-popover", "status"));
	let (rows, due) = popover_rows(frame, model, close_fn, cx);
	let mut rows: Vec<AnyElement> = rows.into_iter().chain(due).collect();
	let pressable_from = rows.len() - usize::from(model.due_soon.is_some());
	let activity_label = if model.activity_open { "Close Activity" } else { "Open Activity" };
	let (toggle_frame, toggle_close) = (frame.clone(), close_fn.clone());
	let foot = div().w_full().pt(px(4.)).child(
		Key::new(ctl("teacher-popover", "activity"), KeyKind::Bar)
			.w_full()
			.h(px(36.))
			.px(px(16.))
			.gap(px(8.))
			.fill_share(0.)
			.child(PixelIcon::new(PixelGlyph::Chevron).rotate(if model.activity_open { 0 } else { 180 }).color(bar_t.muted))
			.child(Words::new(activity_label, Role::Ui, bar_t.ink).named("teacher-popover", "activity"))
			.on_click(move |_, window, cx| {
				toggle_close(window, cx);
				toggle_frame.update(cx, |f, cx| f.toggle_activity(cx));
			}),
	);
	rows.push(foot.into_any_element());
	let rows: Vec<AnyElement> = rows
		.into_iter()
		.enumerate()
		.map(|(i, row)| {
			let (op, dx) = stagger_side(is_open, opened, closing, i + 1, window, cx);
			div().relative().left(dx).opacity(op).w_full().child(row).into_any_element()
		})
		.collect();
	// The rows that press as a whole (the deadline due soon and Activity) share the menus' gliding highlight.
	let mut rows = rows;
	let pressable = rows.split_off(pressable_from);
	let pressable = fill::hover_list("teacher-popover", pressable, cx.look().tokens.menu.row_hover, window, cx);
	v_flex()
		.id(reg(POPOVER_ID))
		.relative()
		.w(width)
		.max_h(max_h)
		.py(px(4.))
		.child(pixel::stepped_popup_backdrop(bar_t.fill, None, [0., 0., 0., SHEET_STEP]))
		.child(head)
		.children(rows)
		.child(pressable)
		.test_support()
		.into_any_element()
}

fn peek_overlay(
	frame: &Entity<Frame>,
	model: &TeacherPopoverModel,
	(state, parent, focus): (&Entity<PeekState>, gpui_kit::EntityId, &FocusHandle),
	(is_open, opened, closing): (bool, Option<Moment>, Option<Moment>),
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let (enter_mv, leave_mv, bar_h, strip_w, bar_t) = {
		let look = cx.look();
		let room = window.viewport_size();
		let bh = if room.width < px(1100.) { look.tokens.size.bar_h_narrow } else { look.tokens.size.bar_h };
		(look.moves.dialog.enter, look.moves.pop.leave, bh, look.tokens.size.strip_w, look.tokens.bar)
	};
	let reveal = if is_open {
		opened.map_or(1., |m| m.at(enter_mv, Duration::ZERO, Travel::Place, window, cx))
	} else {
		1. - closing.map_or(1., |m| m.at(leave_mv, Duration::ZERO, Travel::Place, window, cx))
	};
	let nook_op = if is_open {
		opened.map_or(1., |m| m.at(cx.look().moves.pop.enter, Duration::ZERO, Travel::Tone, window, cx))
	} else {
		1. - closing.map_or(1., |m| m.at(leave_mv, Duration::ZERO, Travel::Tone, window, cx))
	};
	let room = window.viewport_size();
	let width = px(POPOVER_W).min((room.width - strip_w - px(20.)).max(px(220.)));
	let max_h = (room.height - bar_h - px(16.)).max(px(160.));
	let close_state = state.clone();
	let close_fn: OnAction = std::rc::Rc::new(move |window, cx| {
		close_state.update(cx, |s, cx| s.close(window, cx));
		cx.notify(parent);
	});
	let body = peek_body(frame, model, &close_fn, (is_open, opened, closing), (width, max_h), window, cx);
	let visible_w = width * reveal;
	let clipped = if reveal < 0.999 {
		div().w(visible_w).overflow_hidden().flex().justify_end().child(body)
	} else {
		div().w(width).child(body)
	};
	let top_nook = (nook_op > 0.01).then(|| div().absolute().top_0().left(px(-NOOK_SIZE)).opacity(nook_op).child(pixel::nook(NookKind::TopRight, bar_t.fill)));
	let bot_nook = (nook_op > 0.01).then(|| div().absolute().bottom(px(-NOOK_SIZE)).right_0().opacity(nook_op).child(pixel::nook(NookKind::TopRight, bar_t.fill)));
	let hover_state = state.clone();
	let mut sheet = div()
		.id(ElementId::Name("peek-sheet-host".into()))
		.relative()
		.children(top_nook)
		.children(bot_nook)
		.child(clipped)
		.on_hover(move |over, window, cx| {
			hover_state.update(cx, |s, cx| s.set_sheet_hover(*over, window, cx));
			cx.notify(parent);
		});
	if is_open {
		let esc_state = state.clone();
		let out_state = state.clone();
		sheet = sheet
			.occlude()
			.tab_group()
			.track_focus(focus)
			.key_context("PopoverContent")
			.on_action(move |_: &Cancel, window, cx| {
				cx.stop_propagation();
				esc_state.update(cx, |s, cx| s.close(window, cx));
				cx.notify(parent);
			})
			.on_mouse_down_out(move |_, window, cx| {
				out_state.update(cx, |s, cx| s.close(window, cx));
				cx.notify(parent);
			})
			.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
	}
	let x = (room.width - strip_w - visible_w).max(px(0.));
	deferred(anchored().position(point(x, bar_h)).child(sheet)).with_priority(PEEK_LAYER).into_any_element()
}

/// The key that answers the teacher who needs the learner: a small key in the bar's ink.
fn answer_key(cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	Key::new(ctl("teacher-popover", "answer"), KeyKind::Bar)
		.h(tokens.size.small_key)
		.px(px(10.))
		.fill(tokens.bar.ink)
		.border_1()
		.border_color(tokens.bar.ink)
		.child(Words::new("Answer", Role::Key, tokens.bar.fill).named("teacher-popover", "answer"))
}

/// The pop-up's rows, and apart from them the row of the deadline due soon, which presses as a whole.
fn popover_rows(frame: &Entity<Frame>, model: &TeacherPopoverModel, close: &OnAction, cx: &App) -> (Vec<AnyElement>, Option<AnyElement>) {
	let tokens = &cx.look().tokens;
	let bar_t = tokens.bar;
	let mut rows: Vec<AnyElement> = Vec::new();
	if let Some(place) = model.waits_at.clone() {
		let (frame, close) = (frame.clone(), close.clone());
		rows.push(
			h_flex()
				.w_full()
				.px(px(16.))
				.py(px(8.))
				.gap(px(8.))
				.items_center()
				.bg(bar_t.highlight)
				.child(div().flex_1().min_w_0().flex().child(Words::new(format!("{} needs you", model.teacher), Role::Ui, bar_t.ink).named("teacher-popover", "waits").cut()))
				.child(answer_key(cx).on_click(move |_, window, cx| {
					close(window, cx);
					frame.update(cx, |f, cx| f.go(place.clone(), cx));
				}))
				.into_any_element(),
		);
	}
	for lesson in &model.ready_lessons {
		let (frame, close, id) = (frame.clone(), close.clone(), lesson.id.clone());
		rows.push(
			h_flex()
				.w_full()
				.px(px(16.))
				.py(px(6.))
				.gap(px(8.))
				.items_center()
				.child(
					v_flex()
						.flex_1()
						.min_w_0()
						.gap(px(2.))
						.child(div().w_full().min_w_0().flex().child(Words::new(lesson.title.clone(), Role::Ui, bar_t.ink).named("teacher-popover", &format!("ready-{}", lesson.id)).cut()))
						.child(
							div()
								.px(px(5.))
								.py(px(1.))
								.bg(bar_t.highlight)
								.child(Words::new("your turn", Role::Small, bar_t.ink).named("teacher-popover", &format!("turn-{}", lesson.id))),
						),
				)
				.child(dialog::plain_key("teacher-popover", &format!("open-{}", lesson.id), "Open", cx).on_click(move |_, window, cx| {
					close(window, cx);
					frame.update(cx, |f, cx| f.go(Place::SavedLesson(id.clone()), cx));
				}))
				.into_any_element(),
		);
	}
	if let Some((label, action)) = model.go_offer.clone() {
		let (frame, close) = (frame.clone(), close.clone());
		rows.push(
			h_flex()
				.w_full()
				.px(px(16.))
				.py(px(6.))
				.gap(px(8.))
				.items_center()
				.child(div().flex_1().min_w_0().flex().child(Words::new(action.label.clone(), Role::Ui, bar_t.muted).named("teacher-popover", "offer-label").cut()))
				.child(dialog::plain_key("teacher-popover", "go", label, cx).on_click(move |_, window, cx| {
					close(window, cx);
					frame.update(cx, |f, cx| f.follow_go(action.clone(), cx));
				}))
				.into_any_element(),
		);
	}
	let due_row = model.due_soon.clone().map(|due| {
		let (frame, close, space_id) = (frame.clone(), close.clone(), due.space_id.clone());
			Key::new(ctl("teacher-popover", "due"), KeyKind::Bar)
				.w_full()
				.min_h(px(36.))
				.px(px(16.))
				.py(px(6.))
				.gap(px(8.))
				.fill_share(0.)
				.child(square(due.space_color, cx))
				.child(div().flex_1().min_w_0().flex().child(Words::new(due.name, Role::Ui, bar_t.ink).named("teacher-popover", "due-name").cut()))
				.child(Words::new(due.left, Role::Count, bar_t.soon).named("teacher-popover", "due-left"))
				.on_click(move |_, window, cx| {
					close(window, cx);
					frame.update(cx, |f, cx| f.open_due_soon_space(space_id.clone(), cx));
				})
				.into_any_element()
	});
	(rows, due_row)
}
