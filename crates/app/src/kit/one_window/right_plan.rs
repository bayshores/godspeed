//! Right-column `Plan` tab: the open problem's card, the `Plan` card (vertical step list or
//! homework problem list with optional `Map` fallback, compact/expand toggle, and
//! bottom drag handle), the hug-content `Kept` takeaways card, and the inline branching `Plan map`
//! card when room below fits cleanly.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, Hsla, SharedString, TestSupportExt as _, Window, div, px};

use super::files_column::KeyCallback;
use super::right_col_w;
use super::right_plan_resize::{
	DragAperture, DragHandleSpec, OnPlanSize, RowsMode, plan_drag_capture, plan_drag_handle, plan_drag_state, resolve_drag_mode, tucked_rail_cues,
};
use super::right_plan_rows::{StepRowStyle, render_idle_rows, render_visual_rows};
use crate::derive::plan_map::{INLINE_MAP_GAP, InlineMapFit, PlanLayout, RankDir, inline_map_fit, plan_branches};
use crate::derive::plan_window::{PlanCardSize, homework_focus_index, plan_focus_index, step_shown, visible_plan_window};
use crate::kit::changing::crossing;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::lesson::plan_map::{InlinePlanMap, compact_layout_of, inline_plan_map_card};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::sheet::{inset, sheet};
use crate::kit::tool_words::tool_words;
use crate::kit::words::{Role, Words, width_of};
use crate::kit::writing_row::OnPress;
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::motion::redraw_next_frame;
use crate::motion::room::Presence;
use crate::reading::cite::file_label;
use crate::records::lesson::KeptItem;

/// One step rendered inside the right-column `Plan` card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RightPlanStep {
	pub(crate) id: SharedString,
	pub(crate) title: SharedString,
	pub(crate) done: bool,
	pub(crate) current: bool,
	pub(crate) jump_to: Option<SharedString>,
	pub(crate) graded_right: Option<(usize, usize)>,
}

/// One homework problem rendered in the right-column `Plan` slot when working on a problem set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RightHomeworkItem {
	pub(crate) number: SharedString,
	pub(crate) title: SharedString,
	pub(crate) done: bool,
	pub(crate) open: bool,
}

/// Data and callbacks for the right-column `Plan` tab (study plan steps or homework problems).
#[derive(Clone)]
pub(crate) struct RightPlanData {
	pub(crate) steps: Vec<RightPlanStep>,
	/// Directed prerequisite links between step indices (used to decide branching and draw the map).
	pub(crate) links: Vec<(usize, usize)>,
	pub(crate) done: usize,
	pub(crate) total: usize,
	pub(crate) current: Option<usize>,
	pub(crate) is_homework: bool,
	pub(crate) problems: Vec<RightHomeworkItem>,
	pub(crate) problems_blocked: Option<&'static str>,
	pub(crate) on_map: Option<OnPress>,
	pub(crate) on_jump_step: Option<KeyCallback>,
	pub(crate) on_pick_problem: Option<KeyCallback>,
}

impl RightPlanData {
	/// True when this study plan branches (and is not a homework problem list).
	pub(crate) fn branches(&self) -> bool {
		!self.is_homework && plan_branches(self.steps.len(), &self.links)
	}

	/// Compact `done/total` progress badge for the `Plan` switcher tab, when counts exist.
	pub(crate) fn badge_text(&self) -> Option<SharedString> {
		let (done, total) = if self.is_homework && !self.problems.is_empty() {
			(self.problems.iter().filter(|p| p.done).count(), self.problems.len())
		} else {
			(self.done, self.total)
		};
		(total > 0).then(|| SharedString::from(format!("{done}/{total}")))
	}

	fn step_shown(&self) -> Option<usize> {
		step_shown(self.current, self.steps.iter().map(|step| step.done))
	}

	/// Header word inside the `Plan` card (`Step N`, `Done` once every step is, or `Problems`: the
	/// open one's card above names it), never repeating `Plan` or the `done/total` count shown in
	/// the switcher tab above.
	fn header_label(&self) -> SharedString {
		if self.is_homework && !self.problems.is_empty() {
			return SharedString::from("Problems");
		}
		match self.step_shown() {
			None if self.total > 0 => SharedString::from("Done"),
			shown => SharedString::from(format!("Step {}", shown.map_or(1, |at| at + 1))),
		}
	}
}

/// Viewport room, resize state, and measurement hooks for `right_plan_tab_body`.
pub(crate) struct PlanRoom<'a> {
	/// Available height for the scrollable Plan body (`tall - switcher_and_gap`), or `None` on
	/// unseen Frame 0 or non-scrollable test probes.
	pub(crate) viewport_h: Option<f32>,
	/// Bottom scroll padding (`24 + corner_room::height`) kept clear below the last card.
	pub(crate) bottom_pad: f32,
	/// True when the right column scrolls inside a fixed viewport height.
	pub(crate) scrollable: bool,
	/// True while the whole right column glides shut (`End plan`); freezes inline map visibility.
	pub(crate) leaving: bool,
	/// Measured height of `[problem, Plan, Kept]` (excluding the inline map), updated on prepaint.
	pub(crate) non_map_h: Option<&'a Rc<Cell<Option<f32>>>>,
	/// Saved compact state and preferred compact row count for the Plan card.
	pub(crate) plan_size: PlanCardSize,
	/// Persists compact/expand toggle or resize drag changes to `view_state`.
	pub(crate) on_plan_size: OnPlanSize,
}

/// Hovered step index plus whether the hover came from the inline plan map (`true`) or a Plan row
/// (`false`), so clickable `KeyKind::Row` steps never stack a second hover wash over their own.
pub(crate) type HoveredStep = Option<(usize, bool)>;

/// Snapshot kept while the inline map card fades out so its diagram stays still during exit.
#[derive(Clone)]
struct FrozenInlineMap {
	layout: Rc<PlanLayout>,
	fit: InlineMapFit,
	steps: Vec<RightPlanStep>,
	accent: Hsla,
}

/// Renders the `Plan` tab body: the open problem's card, the `Plan` card, and the `Kept` card
/// inside one measured `non_map_stack`, followed by the inline branching `Plan map` card when
/// vertical room below permits (otherwise falling back to the `Map` button in the `Plan` header).
pub(crate) fn right_plan_tab_body(
	problem: Option<AnyElement>,
	plan: Option<&RightPlanData>,
	kept: &[KeptItem],
	space_color: Option<usize>,
	plan_room: PlanRoom<'_>,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let kept_id = ElementId::Name("ow-right:kept-room".into());
	let kept_presence = Presence::of(&kept_id, !kept.is_empty(), window, cx);
	let last_kept = window.use_keyed_state("ow-right:kept-last", cx, |_, _| Vec::<KeptItem>::new());
	if !kept.is_empty() && last_kept.read(cx).as_slice() != kept {
		last_kept.update(cx, |last, _| *last = kept.to_vec());
	}
	let going = (kept.is_empty() && kept_presence.drawn()).then(|| last_kept.read(cx).clone());
	let items = if kept.is_empty() { going.as_deref().unwrap_or_default() } else { kept };
	let kept_el = kept_presence
		.drawn()
		.then(|| right_kept_card(items, window, cx))
		.flatten()
		.and_then(|card| kept_presence.row(&kept_id, px(12.), card, window, cx));

	let hovered_step = window.use_keyed_state("ow-right:hovered-step", cx, |_, _| None::<(usize, bool)>);
	let drag_state = plan_drag_state(window, cx);
	let is_dragging = drag_state.read(cx).is_dragging();
	let (show_header_map_btn, inline_map_shown, inline_map_el) = inline_map_slot(plan, space_color, &plan_room, is_dragging, &hovered_step, window, cx);

	let non_map_stack = v_flex()
		.w_full()
		.gap(px(12.))
		.children(problem)
		.children(plan.map(|plan| {
			right_plan_card(
				plan,
				space_color,
				(show_header_map_btn, inline_map_shown),
				&hovered_step,
				(plan_room.plan_size, &plan_room.on_plan_size),
				window,
				cx,
			)
		}))
		.children(kept_el);

	let measured_non_map: AnyElement = if let Some(non_map_cell) = plan_room.non_map_h.cloned() {
		let drag_state_ref = drag_state.clone();
		div()
			.w_full()
			.on_children_prepainted(move |children, window, cx| {
				if drag_state_ref.read(cx).is_dragging() {
					return;
				}
				let Some(h) = children.first().map(|child| f32::from(child.size.height)) else { return };
				if non_map_cell.get().is_none_or(|prev| (prev - h).abs() > 0.5) {
					non_map_cell.set(Some(h));
					redraw_next_frame(window);
				}
			})
			.child(non_map_stack)
			.into_any_element()
	} else {
		non_map_stack.into_any_element()
	};

	v_flex().w_full().gap(px(INLINE_MAP_GAP)).child(measured_non_map).children(inline_map_el).into_any_element()
}

/// Evaluates whether the inline plan map fits in the available room below `non_map_stack`, builds
/// its `Presence`-glided card (or frozen exit copy), and returns
/// `(show_header_map_btn, inline_map_shown, card)`.
fn inline_map_slot(
	plan: Option<&RightPlanData>,
	space_color: Option<usize>,
	plan_room: &PlanRoom<'_>,
	is_dragging: bool,
	hovered_step: &Entity<HoveredStep>,
	window: &mut Window,
	cx: &mut App,
) -> (bool, bool, Option<AnyElement>) {
	let was_dir = window.use_keyed_state("ow-right:plan-map-shown", cx, |_, _| None::<RankDir>);
	let frozen_map = window.use_keyed_state("ow-right:plan-map-frozen", cx, |_, _| None::<FrozenInlineMap>);
	let (card_chrome_h, card_inner_w, accent) = {
		let tokens = &cx.look().tokens;
		let head_h = f32::from(tokens.size.key).max(f32::from(tokens.type_.section.line));
		let chrome = (32. + 10. + head_h + 2.).ceil();
		let inner_w = (right_col_w(cx) - 32.).max(1.);
		let accent = space_color.map_or(tokens.text.one, |i| tokens.spaces[i % tokens.spaces.len()].fill);
		(chrome, inner_w, accent)
	};
	let branches = plan.is_some_and(RightPlanData::branches);
	let frozen_card = |frozen: &FrozenInlineMap, cx: &App| {
		inline_plan_map_card(
			InlinePlanMap { layout: &frozen.layout, fit: frozen.fit, steps: &frozen.steps, accent: frozen.accent, hovered: hovered_step, on_expand: None, on_jump: None, leaving: true },
			cx,
		)
	};
	if plan_room.leaving {
		let prev_shown = was_dir.read(cx).is_some();
		if prev_shown && let Some(frozen) = frozen_map.read(cx).clone() {
			return (false, false, Some(frozen_card(&frozen, cx)));
		}
		return (branches && !prev_shown, false, None);
	}
	let map_id = ElementId::Name("ow-right:plan-map-room".into());
	if is_dragging {
		// Keep `Presence` keyed state alive across the drag so newly revealed or hidden inline
		// maps glide smoothly via `Presence` on release rather than popping in one frame.
		let prev_shown = was_dir.read(cx).is_some();
		let presence = Presence::of(&map_id, prev_shown, window, cx).following();
		if presence.drawn() && let Some(frozen) = frozen_map.read(cx).clone() {
			let el = presence.row(&map_id, px(INLINE_MAP_GAP), frozen_card(&frozen, cx), window, cx);
			return (false, false, el);
		}
		return (branches && !prev_shown, false, None);
	}
	if !plan_room.scrollable {
		return (branches, false, None);
	}
	let (Some(viewport_h), Some(non_map_h)) = (plan_room.viewport_h, plan_room.non_map_h.and_then(|c| c.get())) else {
		// Unseen Frame 0 or 1-frame initial tab measurement: suppress fallback header button flash
		// and defer `Presence::of` until measured so Frame 1 starts at rest in the true state.
		return (false, false, None);
	};
	let avail_card_h = (viewport_h - non_map_h - plan_room.bottom_pad - INLINE_MAP_GAP).max(0.).floor();
	let prev_dir = *was_dir.read(cx);
	let live_fit: Option<(RankDir, Rc<PlanLayout>, InlineMapFit)> = plan.filter(|p| p.branches()).and_then(|p| {
		// Try left-to-right first so <= 10-rank plans keep the modal's orientation; when LR drops
		// below readability scale, fall back to top-to-bottom matching the vertical step list above.
		let lr = compact_layout_of(p.steps.len(), &p.links, RankDir::LR, cx).ok()?;
		if let Some(fit) = inline_map_fit(&lr, card_inner_w, avail_card_h, card_chrome_h, prev_dir == Some(RankDir::LR)) {
			return Some((RankDir::LR, lr, fit));
		}
		let tb = compact_layout_of(p.steps.len(), &p.links, RankDir::TB, cx).ok()?;
		let fit = inline_map_fit(&tb, card_inner_w, avail_card_h, card_chrome_h, prev_dir == Some(RankDir::TB))?;
		Some((RankDir::TB, tb, fit))
	});
	let next_dir = live_fit.as_ref().map(|(dir, _, _)| *dir);
	let shown = next_dir.is_some();
	if next_dir != prev_dir {
		was_dir.update(cx, |slot, _| *slot = next_dir);
	}
	if !shown && hovered_step.read(cx).is_some() {
		hovered_step.update(cx, |slot, _| *slot = None);
	}
	if let (Some((_, layout, fit)), Some(p)) = (&live_fit, plan) {
		let changed = frozen_map
			.read(cx)
			.as_ref()
			.is_none_or(|prev| !Rc::ptr_eq(&prev.layout, layout) || prev.fit != *fit || prev.steps != p.steps || prev.accent != accent);
		if changed {
			frozen_map.update(cx, |slot, _| *slot = Some(FrozenInlineMap { layout: layout.clone(), fit: *fit, steps: p.steps.clone(), accent }));
		}
	}
	let presence = Presence::of(&map_id, shown, window, cx).following();
	let map_el = if !presence.drawn() {
		None
	} else if let (Some((_, layout, fit)), Some(p)) = (&live_fit, plan) {
		let card = inline_plan_map_card(
			InlinePlanMap { layout, fit: *fit, steps: &p.steps, accent, hovered: hovered_step, on_expand: p.on_map.clone(), on_jump: p.on_jump_step.clone(), leaving: false },
			cx,
		);
		presence.row(&map_id, px(INLINE_MAP_GAP), card, window, cx)
	} else if let Some(frozen) = frozen_map.read(cx).clone() {
		presence.row(&map_id, px(INLINE_MAP_GAP), frozen_card(&frozen, cx), window, cx)
	} else {
		None
	};
	(branches && !shown, shown, map_el)
}

fn plan_card_head(
	plan: &RightPlanData,
	show_header_map_btn: bool,
	(can_resize, total, plan_size, on_plan_size): (bool, usize, PlanCardSize, &OnPlanSize),
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let (one, two) = {
		let tokens = &cx.look().tokens;
		(tokens.text.one, tokens.text.two)
	};
	let map_btn = show_header_map_btn
		.then(|| {
			let on_map = plan.on_map.as_ref()?.clone();
			Some(
				Key::new(ctl("lesson", "plan-map-open"), KeyKind::Tile)
					.snug()
					.px(px(10.))
					.gap(px(6.))
					.tip("Plan map")
					.child(PixelIcon::new(PixelGlyph::Branch).size(px(13.)).color(two))
					.child(Words::new("Map", Role::Key, one).named("lesson", "plan-map-label"))
					.on_click(move |_, window, cx| on_map(window, cx)),
			)
		})
		.flatten();

	let compact_btn = can_resize.then(|| {
		let compacted = plan_size.is_compacted(total);
		let icon = if compacted { IconName::ChevronDown } else { IconName::ChevronUp };
		let label = if compacted { "Expand plan" } else { "Compact plan" };
		let on_size = on_plan_size.clone();
		Key::new(ctl("lesson", "plan-toggle-compact"), KeyKind::Tile)
			.size(cx.look().tokens.size.key)
			.justify_center()
			.aria_label(label)
			.aria_expanded(!compacted)
			.tip(label)
			.child(Icon::new(icon).size(px(18.)).text_color(one))
			.on_click(move |_, window, cx| on_size(plan_size.toggled(), window, cx))
	});

	let head_words = crossing("ow-right", "plan-head", &plan.header_label(), |text, named| Some(named.words(Words::new(text.clone(), Role::Section, one), "plan-head")), window, cx);
	let controls = (map_btn.is_some() || compact_btn.is_some()).then(|| h_flex().flex_none().items_center().gap(px(6.)).children(map_btn).children(compact_btn));
	h_flex()
		.w_full()
		.flex_wrap()
		.items_center()
		.justify_between()
		.gap(px(8.))
		.child(div().flex_none().child(head_words))
		.children(controls)
		.into_any_element()
}

/// Renders the hug-content `Plan` card (`Step N` or `Done` header, optional `Map` fallback,
/// compact/expand toggle, k-nearest visible rows, tucked-step rail cues, and bottom drag handle).
pub(crate) fn right_plan_card(
	plan: &RightPlanData,
	space_color: Option<usize>,
	(show_header_map_btn, tether_hover): (bool, bool),
	hovered_step: &Entity<HoveredStep>,
	(plan_size, on_plan_size): (PlanCardSize, &OnPlanSize),
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let (space_fill, well, radius_row) = {
		let tokens = &cx.look().tokens;
		(space_color.map_or(tokens.text.one, |i| tokens.spaces[i % tokens.spaces.len()].fill), tokens.surface.well, tokens.radius.row)
	};

	let homework = plan.is_homework && !plan.problems.is_empty();
	let total = if homework { plan.problems.len() } else { plan.steps.len() };
	let focus = if homework {
		homework_focus_index(plan.problems.iter().position(|p| p.open), plan.problems.iter().position(|p| !p.done), total)
	} else {
		plan_focus_index(total, plan.step_shown(), plan.done)
	};
	let win = visible_plan_window(total, focus, plan_size.effective_max_visible(total));
	let can_resize = total > 1;

	let head = plan_card_head(plan, show_header_map_btn, (can_resize, total, plan_size, on_plan_size), window, cx);
	let (drag_state, mode) = resolve_drag_mode(total, plan_size, window, cx);
	let is_dragging = matches!(mode, RowsMode::Aperture { dragging: true, .. });
	let is_idle = matches!(mode, RowsMode::Idle { .. });

	let num_w = (!homework && plan.branches()).then(|| width_of(if plan.steps.len() >= 10 { "99" } else { "9" }, Role::Count, window, cx));
	let style = StepRowStyle { space_fill, num_w, tether_hover, hovered: hovered_step, on_jump: plan.on_jump_step.as_ref() };

	let rows_el = match mode {
		RowsMode::Idle { drag_gen, idle_rows_h, handoff_lit } => {
			let list = render_idle_rows(plan, (homework, win, drag_gen, handoff_lit), style, (well, radius_row), window, cx);
			div()
				.w_full()
				.on_children_prepainted(move |children, _, _| {
					if let Some(h) = children.first().map(|c| f32::from(c.size.height)) {
						idle_rows_h.set(Some(h));
					}
				})
				.child(list)
				.into_any_element()
		}
		RowsMode::Aperture { aperture_h, focus: drag_focus, settled_view_y, spans, .. } => {
			let visual_rows = render_visual_rows(plan, homework, style, (well, radius_row), cx);
			DragAperture::new(visual_rows, aperture_h, drag_focus, settled_view_y, spans, cx).into_any_element()
		}
	};

	let (top_rail, bot_rail) = tucked_rail_cues(win, is_idle, window, cx);
	let rows_wrap = div().relative().w_full().children(top_rail).child(rows_el).children(bot_rail);

	let handle_spec = can_resize.then(|| DragHandleSpec {
		total,
		focus,
		win_len: win.len().max(1),
		plan_size,
		on_plan_size: on_plan_size.clone(),
		drag_state,
		is_dragging,
	});
	let handle = handle_spec.as_ref().map(|spec| plan_drag_handle(spec, window, cx));
	let capture = handle_spec.as_ref().and_then(plan_drag_capture);

	let body: AnyElement = if let Some(handle) = handle {
		v_flex().w_full().gap(px(2.)).child(rows_wrap).child(handle).into_any_element()
	} else {
		rows_wrap.into_any_element()
	};

	sheet(cx)
		.id(reg("ow-right:plan"))
		.w_full()
		.pt(px(16.))
		.px(px(16.))
		.pb(px(if can_resize { 4. } else { 16. }))
		.gap(px(12.))
		.flex()
		.flex_col()
		.child(head)
		.child(body)
		.children(capture)
		.test_support()
		.into_any_element()
}

/// Separate hug-content `Kept` card showing earned takeaway sentences, each with its phrase, what
/// its analogy fits, where that stops and the passage it comes from; hidden completely at 0 items.
pub(crate) fn right_kept_card(kept: &[KeptItem], window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	if kept.is_empty() {
		return None;
	}
	let ink = &cx.look().tokens.text;
	let (one, two, three) = (ink.one, ink.two, ink.three);
	let rows: Vec<AnyElement> = kept
		.iter()
		.enumerate()
		.map(|(idx, item)| {
			let phrase = item
				.phrase
				.as_ref()
				.filter(|p| !p.trim().is_empty())
				.map(|p| Words::new(p.clone(), Role::Ui, one).medium().named("ow-right", &format!("kept-phrase-{idx}")).wraps());
			let body_ink = if phrase.is_some() { two } else { one };
			let text = tool_words("ow-right", &format!("kept-{idx}"), &item.text, (Role::Body, body_ink), window, cx);
			let analogy: Vec<AnyElement> = item
				.analogy
				.iter()
				.flat_map(|(fits, stops)| [("fits", fits), ("stops", stops)])
				.map(|(line, words)| tool_words("ow-right", &format!("kept-{idx}-{line}"), words, (Role::Body, two), window, cx))
				.collect();
			let source = item.source.as_deref().and_then(file_label).map(|label| Words::new(label, Role::Ui, three).named("ow-right", &format!("kept-source-{idx}")).wraps());
			inset(cx)
				.w_full()
				.px(px(12.))
				.py(px(10.))
				.flex()
				.flex_col()
				.gap(px(4.))
				.children(phrase)
				.child(text)
				.children(analogy)
				.children(source)
				.into_any_element()
		})
		.collect();

	Some(
		sheet(cx)
			.id(reg("ow-right:kept"))
			.w_full()
			.p(px(16.))
			.gap(px(10.))
			.flex()
			.flex_col()
			.child(Words::new("Kept", Role::Section, one).named("ow-right", "kept-head"))
			.child(v_flex().w_full().gap(px(8.)).children(rows))
			.test_support()
			.into_any_element(),
	)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_head_names_the_step_in_progress_and_says_done_once_every_step_is() {
		let head = |current: Option<usize>, done: [bool; 3]| {
			let step = |(at, done): (usize, bool)| RightPlanStep {
				id: format!("step-{at}").into(),
				title: "Bayes".into(),
				done,
				current: current == Some(at),
				jump_to: None,
				graded_right: None,
			};
			let plan = RightPlanData {
				steps: done.into_iter().enumerate().map(step).collect(),
				links: Vec::new(),
				done: done.iter().filter(|done| **done).count(),
				total: done.len(),
				current,
				is_homework: false,
				problems: Vec::new(),
				problems_blocked: None,
				on_map: None,
				on_jump_step: None,
				on_pick_problem: None,
			};
			plan.header_label()
		};
		assert_eq!(head(Some(1), [true, false, false]).as_ref(), "Step 2");
		assert_eq!(head(None, [true, true, false]).as_ref(), "Step 3");
		assert_eq!(head(None, [true, true, true]).as_ref(), "Done");
	}
}
