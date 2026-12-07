//! Reusable right workspace column (`368 px` wide, shared by Space and Home):
//! stationary `40 px` `Plan / File / Deadlines` mode switcher (omitted when only `Deadlines` is
//! active) with `motion::fill::sliding`, WCAG AA Paper/Dark badges, smooth non-blanking tab body
//! entrance settle (`0.45 -> 1.0`, `4 -> 0 pt`), and fading `motion::inert` `Plan` tab on `End plan`.

use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Pixels, Role as A11yRole, ScrollHandle, SharedString, TestSupportExt as _, Window, div, px};

use super::right_file::{RightFileData, right_file_view};
use super::right_plan::{RightPlanData, right_kept_card, right_plan_tab_body};
use crate::kit::corner_room;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::scroll_edges::{EndRoom, with_edge_fades_past};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::derive_theme::ensure_contrast;
use crate::look::tokens::hex;
use crate::motion::fill::sliding;
use crate::motion::moment::Moment;
use crate::motion::{self, Travel};
use crate::records::lesson::KeptItem;
use crate::view_state::RightTab;

const PAGE: &str = "ow-right";
/// Paper light WCAG AA (`>= 4.8:1`) switcher badge inks and subtle light pill fills.
const PAPER_PLAN_INK: u32 = 0x184f2e;
const PAPER_PLAN_BG: u32 = 0xd0dacd;
const PAPER_URGENT_INK: u32 = 0x6e5105;
const PAPER_URGENT_BG: u32 = 0xe0d9be;

/// Callback invoked when the learner picks a tab in the right-column mode switcher.
pub(crate) type OnSelectRightTab = Rc<dyn Fn(RightTab, &mut Window, &mut App)>;

/// Inputs for the reusable right workspace column (used on Space and Home, both overview and
/// active chat).
pub(crate) struct RightWorkspaceModel<'a> {
	pub(crate) workspace_key: SharedString,
	pub(crate) space_color: Option<usize>,
	pub(crate) active_tab: RightTab,
	pub(crate) plan: Option<RightPlanData>,
	pub(crate) kept: &'a [KeptItem],
	pub(crate) open_file: Option<RightFileData<'a>>,
	pub(crate) deadlines_body: AnyElement,
	/// Urgent deadline pill (`"3d"`, `"today"`, `"late"`) shown on `Deadlines` only within 7 days.
	pub(crate) urgent_deadline_badge: Option<SharedString>,
	pub(crate) on_select_tab: OnSelectRightTab,
	pub(crate) scroll: &'a ScrollHandle,
	pub(crate) scrollable: bool,
}

#[derive(Default)]
struct PlanExitSlot {
	last: Option<RightPlanData>,
	exiting: Option<(RightPlanData, Moment)>,
}

struct TabEnterSlot {
	tab: RightTab,
	entered: Option<Moment>,
}

/// Computes which tabs exist in the switcher (`Plan` if active/exiting, `File` if open, always
/// `Deadlines`).
pub(crate) fn available_right_tabs(has_plan: bool, has_file: bool) -> Vec<RightTab> {
	let mut tabs = Vec::with_capacity(3);
	if has_plan {
		tabs.push(RightTab::Plan);
	}
	if has_file {
		tabs.push(RightTab::File);
	}
	tabs.push(RightTab::Deadlines);
	tabs
}

/// Resolves the effective live tab when requested `active` is unavailable.
pub(crate) fn resolve_right_tab(active: RightTab, has_live_plan: bool, has_file: bool) -> RightTab {
	match active {
		RightTab::Plan if has_live_plan => RightTab::Plan,
		RightTab::File if has_file => RightTab::File,
		RightTab::Deadlines => RightTab::Deadlines,
		_ if has_live_plan => RightTab::Plan,
		_ if has_file => RightTab::File,
		_ => RightTab::Deadlines,
	}
}

/// Renders the right workspace column: stationary `40 px` switcher (only when >= 2 modes exist)
/// above the smoothly entering body (`Plan` + `Kept`, warm-paper `File`, or `Deadlines`). Never
/// blanks the column to an empty background frame during tab switches.
pub(crate) fn right_workspace_column(model: RightWorkspaceModel<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	let ws_key = model.workspace_key.clone();
	let leave_mv = cx.look().moves.page.leave;
	let enter_mv = cx.look().moves.page.enter;

	let exit_slot = window.use_keyed_state(ElementId::Name(format!("ow-right-plan-exit:{ws_key}").into()), cx, |_, _| PlanExitSlot::default());
	let exiting_plan: Option<(RightPlanData, f32)> = exit_slot.update(cx, |slot, cx| {
		if let Some(live) = &model.plan {
			slot.last = Some(live.clone());
			slot.exiting = None;
			return None;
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
	});

	let has_live_plan = model.plan.is_some();
	let has_plan_tab = has_live_plan || exiting_plan.is_some();
	let has_file = model.open_file.is_some();
	let tabs = available_right_tabs(has_plan_tab, has_file);
	let target_tab = resolve_right_tab(model.active_tab, has_live_plan, has_file);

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

	let body: AnyElement = match (target_tab, &model.open_file, model.plan.as_ref()) {
		(RightTab::File, Some(file), _) => {
			let view = right_file_view(file, model.space_color, model.scrollable, window, cx);
			wrap_swapped(view, body_opacity, body_top, model.scrollable)
		}
		(RightTab::Plan, _, Some(plan)) => {
			let content = right_plan_tab_body(plan, model.kept, model.space_color, cx);
			let scrolled = scrollable_cards(content, model.scroll, model.scrollable, cx);
			wrap_swapped(scrolled, body_opacity, body_top, model.scrollable)
		}
		_ => {
			// Preserve earned kept takeaways at the top of Deadlines once a plan ends.
			let kept_top = (!has_live_plan).then(|| right_kept_card(model.kept, cx)).flatten();
			let combined = match kept_top {
				Some(kept_card) => v_flex().w_full().gap(px(12.)).child(kept_card).child(model.deadlines_body).into_any_element(),
				None => model.deadlines_body,
			};
			let scrolled = scrollable_cards(combined, model.scroll, model.scrollable, cx);
			wrap_swapped(scrolled, body_opacity, body_top, model.scrollable)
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
	let padded = div().w_full().pb(px(24.) + corner_h).child(content);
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
		with_edge_fades_past(scroller, scroll, page_bg, room).size_full().into_any_element()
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
	let (track_bg, indicator_bg, radius_outer) = {
		let tokens = &cx.look().tokens;
		if tokens.is_light {
			(tokens.surface.page.blend(tokens.text.one.opacity(0.06)), tokens.surface.raised, tokens.radius.raised)
		} else {
			(tokens.surface.sheet, tokens.surface.hover, tokens.radius.raised)
		}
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
			let tokens = &cx.look().tokens;
			let ink = if picked { tokens.text.one } else { tokens.text.two };
			let word = Words::new(label, Role::Key, ink).named(PAGE, thing);
			let word = if picked { word.medium() } else { word };
			let badge_el = badge.map(|(text, is_plan)| switcher_badge(text, is_plan, thing, cx));
			let mut key = Key::new(ctl(PAGE, thing), KeyKind::Flat)
				.role(A11yRole::Tab)
				.aria_label(label)
				.slid(picked)
				.h(px(32.))
				.px(px(10.))
				.gap(px(6.))
				.justify_center()
				.corner(px(6.))
				.flex_grow(grow)
				.flex_shrink(1.)
				.min_w_0()
				.child(word)
				.children(badge_el);
			if exiting_op.is_none() {
				let on_select = spec.on_select.clone();
				key = key.on_click(move |_, window, cx| on_select(tab, window, cx));
			}
			if !picked && tokens.is_light {
				key = key.on_well();
			}
			if let Some(op) = exiting_op {
				motion::inert(div().flex_grow(grow).flex_shrink(1.).min_w_0().opacity(op).child(key.w_full())).into_any_element()
			} else {
				key.into_any_element()
			}
		})
		.collect();

	let row = h_flex().w_full().items_center().gap(px(4.)).children(tab_els);
	let slid = sliding(&format!("ow-right-sw:{}", spec.workspace_key), row, active_idx, indicator_bg, px(6.), window, cx);

	div()
		.id(reg("ow-right:switcher"))
		.w_full()
		.flex_none()
		.h(px(40.))
		.p(px(4.))
		.rounded(radius_outer)
		.bg(track_bg)
		.child(slid)
		.test_support()
		.into_any_element()
}

fn switcher_badge(text: SharedString, is_plan: bool, thing: &str, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (bg, ink) = if tokens.is_light {
		if is_plan {
			(hex(PAPER_PLAN_BG), hex(PAPER_PLAN_INK))
		} else {
			(hex(PAPER_URGENT_BG), hex(PAPER_URGENT_INK))
		}
	} else if is_plan {
		let pill_bg = tokens.status.right_wash;
		(pill_bg, ensure_contrast(tokens.status.right, &[pill_bg], 5.0))
	} else {
		let pill_bg = tokens.surface.page.blend(tokens.status.soon.opacity(0.18));
		(pill_bg, ensure_contrast(tokens.status.soon, &[pill_bg], 5.0))
	};
	div()
		.flex_none()
		.h(px(20.))
		.px(px(6.))
		.rounded(px(4.))
		.bg(bg)
		.flex()
		.items_center()
		.child(Words::new(text, Role::Small, ink).named(PAGE, &format!("{thing}-badge")))
		.into_any_element()
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::look::derive_theme::{contrast_ratio, parse_hex_rgb};

	#[test]
	fn available_and_resolved_tabs_hide_switcher_at_one_mode_and_fall_back_cleanly() {
		assert_eq!(available_right_tabs(false, false), vec![RightTab::Deadlines]);
		assert_eq!(available_right_tabs(true, false), vec![RightTab::Plan, RightTab::Deadlines]);
		assert_eq!(available_right_tabs(false, true), vec![RightTab::File, RightTab::Deadlines]);
		assert_eq!(available_right_tabs(true, true), vec![RightTab::Plan, RightTab::File, RightTab::Deadlines]);

		assert_eq!(resolve_right_tab(RightTab::File, true, false), RightTab::Plan);
		assert_eq!(resolve_right_tab(RightTab::File, false, false), RightTab::Deadlines);
		assert_eq!(resolve_right_tab(RightTab::Plan, false, true), RightTab::File);
		assert_eq!(resolve_right_tab(RightTab::Plan, false, false), RightTab::Deadlines);
		assert_eq!(resolve_right_tab(RightTab::Deadlines, true, true), RightTab::Deadlines);
	}

	#[test]
	fn paper_switcher_badges_meet_wcag_aa_contrast() {
		let plan_ink = parse_hex_rgb("#184f2e").unwrap();
		let plan_bg = parse_hex_rgb("#d0dacd").unwrap();
		assert!(contrast_ratio(plan_ink, plan_bg) >= 4.8, "Paper Plan badge contrast fell below 4.8:1");

		let urgent_ink = parse_hex_rgb("#6e5105").unwrap();
		let urgent_bg = parse_hex_rgb("#e0d9be").unwrap();
		assert!(contrast_ratio(urgent_ink, urgent_bg) >= 4.8, "Paper Deadlines badge contrast fell below 4.8:1");
	}
}
