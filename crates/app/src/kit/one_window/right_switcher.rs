//! A space's right workspace column (`368 px` wide at the usual text size):
//! stationary `40 px` `Plan / File / Deadlines` mode switcher (omitted when only one tab has
//! something) with `motion::fill::sliding`, status-colored badges, smooth non-blanking tab body
//! entrance settle (`0.45 -> 1.0`, `4 -> 0 pt`), and fading `motion::inert` `Plan` tab on `End plan`.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, Pixels, Role as A11yRole, ScrollHandle, SharedString, TestSupportExt as _, Window, div, px};

use super::right_file::{RightFileData, right_file_view};
use super::right_plan::{PlanRoom, RightPlanData, right_kept_card, right_plan_tab_body};
use super::right_plan_resize::OnPlanSize;
use crate::derive::plan_window::PlanCardSize;
use crate::kit::corner_room;
use crate::kit::changing::crossing;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::scroll_edges::{EndRoom, SCROLL_GUTTER, with_edge_fades_past};
use crate::kit::words::{Role, Words, width_of};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::derive_theme::ensure_contrast;
use crate::motion::fill::sliding_glass;
use crate::motion::moment::Moment;
use crate::motion::{self, Travel};
use crate::records::lesson::KeptItem;
use crate::view_state::RightTab;

const PAGE: &str = "ow-right";

/// Callback invoked when the learner picks a tab in the right-column mode switcher.
pub(crate) type OnSelectRightTab = Rc<dyn Fn(RightTab, &mut Window, &mut App)>;

/// Inputs for a space's right workspace column, on its page and beside its chats.
pub(crate) struct RightWorkspaceModel<'a> {
	pub(crate) workspace_key: SharedString,
	pub(crate) space_color: Option<usize>,
	pub(crate) active_tab: RightTab,
	pub(crate) plan: Option<RightPlanData>,
	/// Whether the Plan tab has something to show, as the lesson page decides it.
	pub(crate) has_plan: bool,
	/// The open problem's card, first in the Plan tab, built only while that tab shows.
	pub(crate) problem: Option<AnyElement>,
	pub(crate) kept: &'a [KeptItem],
	pub(crate) open_file: Option<RightFileData<'a>>,
	pub(crate) deadlines_body: AnyElement,
	/// Whether the `Deadlines` tab has something to show: a deadline, the teacher's question, or
	/// kept takeaways once no plan runs.
	pub(crate) has_deadlines: bool,
	/// The column has nothing left, and its room glides shut with what it last showed in it.
	pub(crate) leaving: bool,
	/// Urgent deadline pill (`"3d"`, `"today"`, `"late"`) shown on `Deadlines` only within 7 days.
	pub(crate) urgent_deadline_badge: Option<SharedString>,
	pub(crate) on_select_tab: OnSelectRightTab,
	pub(crate) scroll: &'a ScrollHandle,
	pub(crate) scrollable: bool,
	/// Available height of the scrollable Plan tab viewport (`tall - switcher_and_gap`), or `None`
	/// on unseen Frame 0 or non-scrollable probes.
	pub(crate) plan_viewport_h: Option<f32>,
	/// Chat-scoped measured height of non-map cards in the Plan tab (never includes inline map).
	pub(crate) non_map_h: Option<&'a Rc<Cell<Option<f32>>>>,
	/// Output: height occupied by the inline plan map this frame for `pair_glass`.
	pub(crate) inline_map_h: Option<&'a Cell<f32>>,
	/// Saved compact state and preferred compact row count for the Plan card.
	pub(crate) plan_size: PlanCardSize,
	/// Persists compact/expand toggle or resize drag changes to `view_state`.
	pub(crate) on_plan_size: Option<OnPlanSize>,
	/// Chat-scoped flag true while dragging the Plan card's bottom resize handle.
	pub(crate) plan_dragging: Option<Entity<bool>>,
}

/// Height taken by the right-column mode switcher plus the gap beneath it (`0` when `< 2` tabs).
pub(crate) fn right_switcher_height(has_plan: bool, has_file: bool, has_deadlines: bool, cx: &App) -> f32 {
	if available_right_tabs(has_plan, has_file, has_deadlines).len() >= 2 { f32::from(cx.look().tokens.size.key) + 8. + 10. } else { 0. }
}

/// Bottom padding added inside `scrollable_cards` (`24 + corner_room::height`).
pub(crate) fn right_cards_bottom_pad(scrollable: bool, cx: &App) -> f32 {
	let corner_h = if scrollable { f32::from(corner_room::height(cx)) } else { 0. };
	24. + corner_h
}

#[derive(Default)]
struct PlanExitSlot {
	last: Option<RightPlanData>,
	exiting: Option<(RightPlanData, Moment)>,
	/// The column left holding `last`, which does not fade out again when it comes back.
	left: bool,
}

struct TabEnterSlot {
	tab: RightTab,
	entered: Option<Moment>,
}

/// Computes which tabs exist in the switcher: `Plan` while a plan runs or leaves, `File` while a
/// file is open, `Deadlines` while it has something.
fn available_right_tabs(has_plan: bool, has_file: bool, has_deadlines: bool) -> Vec<RightTab> {
	[(RightTab::Plan, has_plan), (RightTab::File, has_file), (RightTab::Deadlines, has_deadlines)].into_iter().filter_map(|(tab, has)| has.then_some(tab)).collect()
}

/// Resolves the effective live tab when requested `active` has nothing to show.
pub(crate) fn resolve_right_tab(active: RightTab, has_live_plan: bool, has_file: bool, has_deadlines: bool) -> RightTab {
	match active {
		RightTab::Plan if has_live_plan => RightTab::Plan,
		RightTab::File if has_file => RightTab::File,
		RightTab::Deadlines if has_deadlines => RightTab::Deadlines,
		_ if has_live_plan => RightTab::Plan,
		_ if has_file => RightTab::File,
		_ => RightTab::Deadlines,
	}
}

/// Whether the right-side file viewer is visible with no plan running: a file is open, and the
/// resolved tab is `File`, which a `Deadlines` tab with nothing gives way to.
pub(crate) fn shows_right_file(right_tab: RightTab, has_file: bool, has_deadlines: bool) -> bool {
	has_file && resolve_right_tab(right_tab, false, has_file, has_deadlines) == RightTab::File
}

/// The plan that ended, while its Plan tab fades out, and how much of it still shows: or, while
/// the column glides shut with nothing left beside it, the whole plan it last showed.
fn exiting_plan(model: &RightWorkspaceModel<'_>, window: &mut Window, cx: &mut App) -> Option<(RightPlanData, f32)> {
	let leave_mv = cx.look().moves.page.leave;
	let exit_slot = window.use_keyed_state(ElementId::Name(format!("ow-right-plan-exit:{}", model.workspace_key).into()), cx, |_, _| PlanExitSlot::default());
	exit_slot.update(cx, |slot, cx| {
		if let Some(live) = &model.plan {
			slot.last = Some(live.clone());
			slot.exiting = None;
			slot.left = false;
			return None;
		}
		if model.leaving {
			slot.left = true;
			// A plan that ends with nothing left beside it stays whole while the column glides shut.
			if let Some(plan) = &slot.last {
				return Some((plan.clone(), 1.));
			}
		} else if std::mem::take(&mut slot.left) {
			(slot.last, slot.exiting) = (None, None);
		}
		if let Some(prev) = slot.last.take() {
			slot.exiting = Some((prev, Moment::now(cx)));
		}
		let (prev, started) = slot.exiting.as_ref()?;
		let out = started.at(leave_mv, Duration::ZERO, Travel::Tone, window, cx);
		if out >= 1. {
			slot.exiting = None;
			None
		} else {
			Some((prev.clone(), 1. - out))
		}
	})
}

/// Renders the right workspace column: stationary `40 px` switcher (only when >= 2 modes exist)
/// above the smoothly entering body (`Plan` + `Kept`, warm-paper `File`, or `Deadlines`). Never
/// blanks the column to an empty background frame during tab switches.
pub(crate) fn right_workspace_column(model: RightWorkspaceModel<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	let ws_key = model.workspace_key.clone();
	let enter_mv = cx.look().moves.page.enter;

	let exiting_plan = exiting_plan(&model, window, cx);

	let has_live_plan = model.has_plan;
	let has_plan_tab = has_live_plan || exiting_plan.is_some();
	let has_file = model.open_file.is_some();
	let tabs = available_right_tabs(has_plan_tab, has_file, model.has_deadlines);
	let leaving_plan = exiting_plan.as_ref().filter(|_| model.leaving);
	let target_tab = if leaving_plan.is_some() { RightTab::Plan } else { resolve_right_tab(model.active_tab, has_live_plan, has_file, model.has_deadlines) };

	let enter_slot = window.use_keyed_state(ElementId::Name(format!("ow-right-enter:{ws_key}").into()), cx, |_, _| TabEnterSlot { tab: target_tab, entered: None });
	let (body_opacity, body_top) = enter_slot.update(cx, |slot, cx| {
		if slot.tab != target_tab {
			slot.tab = target_tab;
			slot.entered = Some(Moment::now(cx));
		}
		let Some(started) = slot.entered else {
			return (1., px(0.));
		};
		let tone = started.at(enter_mv, Duration::ZERO, Travel::Tone, window, cx);
		let place = started.at(enter_mv, Duration::ZERO, Travel::Place, window, cx);
		if tone >= 1. && place >= 1. {
			slot.entered = None;
			(1., px(0.))
		} else {
			(0.45 + 0.55 * tone, px(4. * (1. - place)))
		}
	});

	let plan_badge = model
		.plan
		.as_ref()
		.or_else(|| exiting_plan.as_ref().map(|(p, _)| p))
		.and_then(RightPlanData::badge_text);
	let plan_exiting_opacity = (!has_live_plan).then(|| exiting_plan.as_ref().map(|(_, op)| *op)).flatten();

	let switcher = (tabs.len() >= 2).then(|| {
		mode_switcher(
			SwitcherSpec {
				workspace_key: &ws_key,
				tabs: &tabs,
				active: target_tab,
				plan_badge,
				plan_exiting_opacity,
				urgent_badge: model.urgent_deadline_badge.clone(),
				on_select: &model.on_select_tab,
			},
			window,
			cx,
		)
	});

	let bottom_pad = right_cards_bottom_pad(model.scrollable, cx);
	let plan_room = |leaving: bool| PlanRoom {
		viewport_h: model.plan_viewport_h,
		bottom_pad,
		scrollable: model.scrollable,
		leaving,
		non_map_h: model.non_map_h,
		inline_map_h: model.inline_map_h,
		plan_size: model.plan_size,
		on_plan_size: model.on_plan_size.clone(),
		plan_dragging: model.plan_dragging.clone(),
	};
	let body: AnyElement = match (target_tab, &model.open_file, has_live_plan) {
		(RightTab::Plan, _, false) if let Some((plan, opacity)) = leaving_plan => {
			let content = right_plan_tab_body(None, Some(plan), model.kept, model.space_color, plan_room(true), window, cx);
			wrap_swapped(scrollable_cards(content, model.scroll, model.scrollable, cx), *opacity, px(0.), model.scrollable)
		}
		(RightTab::File, Some(file), _) => {
			if let Some(cell) = model.inline_map_h {
				cell.set(0.);
			}
			wrap_swapped(right_file_view(file, model.space_color, model.scrollable, window, cx), body_opacity, body_top, model.scrollable)
		}
		(RightTab::Plan, _, true) => {
			let content = right_plan_tab_body(model.problem, model.plan.as_ref(), model.kept, model.space_color, plan_room(model.leaving), window, cx);
			wrap_swapped(scrollable_cards(content, model.scroll, model.scrollable, cx), body_opacity, body_top, model.scrollable)
		}
		_ => {
			if let Some(cell) = model.inline_map_h {
				cell.set(0.);
			}
			// Preserve earned kept takeaways at the top of Deadlines once a plan ends.
			let combined = match (!has_live_plan).then(|| right_kept_card(model.kept, window, cx)).flatten() {
				Some(kept_card) => v_flex().w_full().gap(px(12.)).child(kept_card).child(model.deadlines_body).into_any_element(),
				None => model.deadlines_body,
			};
			wrap_swapped(scrollable_cards(combined, model.scroll, model.scrollable, cx), body_opacity, body_top, model.scrollable)
		}
	};

	let col = v_flex()
		.w_full()
		.min_w_0()
		.gap(px(10.))
		.children(switcher)
		.child(body);
	if model.scrollable {
		col.size_full().min_h_0().into_any_element()
	} else {
		col.into_any_element()
	}
}

fn wrap_swapped(content: AnyElement, opacity: f32, top: Pixels, fill_height: bool) -> AnyElement {
	let mut box_ = div().w_full().min_w_0().pt(top).opacity(opacity).child(content);
	if fill_height {
		box_ = box_.flex_1().min_h_0().flex().flex_col();
	}
	box_.into_any_element()
}

fn scrollable_cards(content: AnyElement, scroll: &ScrollHandle, scrollable: bool, cx: &App) -> AnyElement {
	let corner_h = if scrollable { corner_room::height(cx) } else { px(0.) };
	let padded = div().w_full().pb(px(right_cards_bottom_pad(scrollable, cx))).child(content);
	if scrollable {
		let page_bg = cx.look().tokens.surface.page;
		let room = EndRoom { top: px(0.), bottom: corner_h };
		let scroller = div()
			.id(reg("scroll:ow-right"))
			.size_full()
			.overflow_y_scroll()
			.track_scroll(scroll)
			.child(padded)
			.test_support();
		// The scrollbar's gutter hangs past the column, so the cards keep the column's whole width
		// and its glass ends where the pair is centered.
		with_edge_fades_past(scroller, scroll, page_bg, room).h_full().mr(px(-SCROLL_GUTTER)).into_any_element()
	} else {
		padded.into_any_element()
	}
}

struct SwitcherSpec<'a> {
	workspace_key: &'a SharedString,
	tabs: &'a [RightTab],
	active: RightTab,
	plan_badge: Option<SharedString>,
	plan_exiting_opacity: Option<f32>,
	urgent_badge: Option<SharedString>,
	on_select: &'a OnSelectRightTab,
}

fn mode_switcher(spec: SwitcherSpec<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	let active_idx = spec.tabs.iter().position(|t| *t == spec.active);
	// The track's corners hug the keys' own, a hand's width (the 4 px padding) larger.
	let (track_bg, indicator, radius_key) = {
		let tokens = &cx.look().tokens;
		(tokens.surface.sheet, tokens.glass.lit, tokens.radius.key)
	};

	let tab_els: Vec<AnyElement> = spec
		.tabs
		.iter()
		.map(|&tab| {
			let picked = tab == spec.active;
			let exiting_op = (tab == RightTab::Plan).then_some(spec.plan_exiting_opacity).flatten();
			let (thing, label, badge, grow) = match tab {
				RightTab::Plan => ("tab-plan", "Plan", spec.plan_badge.as_ref().map(|b| (b.clone(), true)), 1.0_f32),
				RightTab::File => ("tab-file", "File", None, if spec.tabs.len() == 3 { 0.72 } else { 1.0 }),
				RightTab::Deadlines => ("tab-deadlines", "Deadlines", spec.urgent_badge.as_ref().map(|b| (b.clone(), false)), if spec.tabs.len() == 3 { 1.28 } else { 1.0 }),
			};
			let badge_el = badge.map(|(text, is_plan)| switcher_badge(text, is_plan, thing, window, cx));
			let tokens = &cx.look().tokens;
			let ink = if picked { tokens.text.one } else { tokens.text.two };
			let word = Words::new(label, Role::Key, ink).named(PAGE, thing);
			let word = if picked { word.medium() } else { word };
			let mut key = Key::new(ctl(PAGE, thing), KeyKind::Row)
				.role(A11yRole::Tab)
				.aria_label(label)
				.slid(picked)
				.h(tokens.size.key)
				.px(px(10.))
				.gap(px(6.))
				.justify_center()
				.corner(radius_key)
				.flex_grow(grow)
				.flex_shrink(1.)
				.min_w_0()
				.child(word)
				.children(badge_el);
			if exiting_op.is_none() {
				let on_select = spec.on_select.clone();
				key = key.on_click(move |_, window, cx| on_select(tab, window, cx));
			}
			if let Some(op) = exiting_op {
				motion::inert(div().flex_grow(grow).flex_shrink(1.).min_w_0().opacity(op).child(key.w_full())).into_any_element()
			} else {
				key.into_any_element()
			}
		})
		.collect();

	let row = h_flex().w_full().items_center().gap(px(4.)).children(tab_els);
	let slid = sliding_glass(&format!("ow-right-sw:{}", spec.workspace_key), row, active_idx, indicator, window, cx);

	div()
		.id(reg("ow-right:switcher"))
		.w_full()
		.flex_none()
		.p(px(4.))
		.rounded(radius_key + px(4.))
		.bg(track_bg)
		.child(slid)
		.test_support()
		.into_any_element()
}

fn switcher_badge(text: SharedString, is_plan: bool, thing: &str, window: &mut Window, cx: &mut App) -> AnyElement {
	let (bg, ink, radius) = {
		let tokens = &cx.look().tokens;
		// The status color's words on its wash, judged as the wash is seen over the window's background.
		let (wash, color) = if is_plan { (tokens.status.right_wash, tokens.status.right) } else { (tokens.status.soon.opacity(0.18), tokens.status.soon) };
		(wash, ensure_contrast(color, &[wash], 5.0, tokens.page()), tokens.radius.mark_key)
	};
	// A count that changes cross-fades where it stands.
	let words = crossing(PAGE, &format!("{thing}-badge"), &text, |text, named| Some(named.words(Words::new(text.clone(), Role::Small, ink), &format!("{thing}-badge"))), window, cx);
	// The pill glides to the width of the new count while the words cross inside it. Under Reduce
	// Motion its width follows the crossing box's own wider strut while the old words fade out, so
	// nothing is drawn past the pill or cut mid-letter, and takes the new width once they are gone.
	let target = f32::from(width_of(&text, Role::Small, window, cx)) + 2. * BADGE_SIDE;
	let (mv, travel) = (cx.look().moves.glide, Travel::Place);
	let width = motion::to(format!("{PAGE}-{thing}-badge-width"), target, mv, travel, window, cx);
	div()
		.flex_none()
		.when(!cx.reduce_motion(), |pill| pill.w(px(width)))
		.h(px(20.))
		.px(px(BADGE_SIDE))
		.rounded(radius)
		.bg(bg)
		.flex()
		.items_center()
		.child(div().flex_none().child(words))
		.into_any_element()
}

const BADGE_SIDE: f32 = 6.;

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn available_and_resolved_tabs_hide_switcher_at_one_mode_and_fall_back_cleanly() {
		assert_eq!(available_right_tabs(false, false, true), vec![RightTab::Deadlines]);
		assert_eq!(available_right_tabs(true, false, true), vec![RightTab::Plan, RightTab::Deadlines]);
		assert_eq!(available_right_tabs(false, true, true), vec![RightTab::File, RightTab::Deadlines]);
		assert_eq!(available_right_tabs(true, true, true), vec![RightTab::Plan, RightTab::File, RightTab::Deadlines]);
		assert_eq!(available_right_tabs(true, true, false), vec![RightTab::Plan, RightTab::File]);

		assert_eq!(resolve_right_tab(RightTab::File, true, false, true), RightTab::Plan);
		assert_eq!(resolve_right_tab(RightTab::File, false, false, true), RightTab::Deadlines);
		assert_eq!(resolve_right_tab(RightTab::Plan, false, true, true), RightTab::File);
		assert_eq!(resolve_right_tab(RightTab::Plan, false, false, true), RightTab::Deadlines);
		assert_eq!(resolve_right_tab(RightTab::Deadlines, true, true, true), RightTab::Deadlines);
		// Deadlines with nothing gives way to the plan or the file.
		assert_eq!(resolve_right_tab(RightTab::Deadlines, true, true, false), RightTab::Plan);
		assert_eq!(resolve_right_tab(RightTab::Deadlines, false, true, false), RightTab::File);
		// The file shows by the same rule, beside a chat and on the space's page.
		assert!(shows_right_file(RightTab::Deadlines, true, false), "a Deadlines tab with nothing hid the open file");
		assert!(!shows_right_file(RightTab::Deadlines, true, true));
		assert!(shows_right_file(RightTab::Plan, true, true), "with no plan the Plan tab gives way to the file");
	}
}
