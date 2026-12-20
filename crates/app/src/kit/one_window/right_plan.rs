//! Right-column `Plan` tab: the open problem's card, the `Plan` card (vertical step list or
//! homework problem list with optional `Plan map` fallback and `End plan`), the hug-content `Kept`
//! takeaways card, and the inline branching `Plan map` card when room below fits cleanly.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, Hsla, Pixels, SharedString, TestSupportExt as _, Window, div, px};

use super::files_column::KeyCallback;
use super::right_col_w;
use crate::derive::plan_map::{INLINE_MAP_GAP, InlineMapFit, PlanLayout, inline_map_fit, plan_branches};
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
use crate::look::tint::mix;
use crate::motion::fill::sliding;
use crate::motion::room::Presence;
use crate::motion::{Travel, redraw_next_frame, to};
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
	pub(crate) busy: bool,
	pub(crate) on_map: Option<OnPress>,
	pub(crate) on_end_plan: Option<OnPress>,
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

	/// Header word inside the `Plan` card (`Step N`, or `Problems`: the open one's card above
	/// names it), never repeating `Plan` or the `done/total` count shown in the switcher tab above.
	fn header_label(&self) -> SharedString {
		if self.is_homework && !self.problems.is_empty() {
			return SharedString::from("Problems");
		}
		let step_n = self.current.map(|i| i + 1).unwrap_or_else(|| (self.done + 1).min(self.total.max(1)));
		SharedString::from(format!("Step {step_n}"))
	}
}

/// Viewport room and measurement hooks for the inline plan map inside `right_plan_tab_body`.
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
	/// Output: height currently occupied by the inline map (`gap + card`) for `pair_tall`.
	pub(crate) inline_map_h: Option<&'a Cell<f32>>,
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
/// vertical room below permits (otherwise falling back to the `Plan map` button in `Plan` header).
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
	// A card on its way out keeps the takeaways it had, held only when they change.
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
	let (show_header_map_btn, inline_map_shown, inline_map_el, occupied_h) = inline_map_slot(plan, space_color, &plan_room, &hovered_step, window, cx);
	if let Some(cell) = plan_room.inline_map_h {
		cell.set(occupied_h);
	}

	let non_map_stack = v_flex()
		.w_full()
		.gap(px(12.))
		.children(problem)
		.children(plan.map(|plan| right_plan_card(plan, space_color, (show_header_map_btn, inline_map_shown), &hovered_step, window, cx)))
		.children(kept_el);

	let measured_non_map: AnyElement = if let Some(non_map_cell) = plan_room.non_map_h.cloned() {
		div()
			.w_full()
			.on_children_prepainted(move |children, window, _| {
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

	v_flex().w_full().block_mouse_except_scroll().gap(px(INLINE_MAP_GAP)).child(measured_non_map).children(inline_map_el).into_any_element()
}

/// Evaluates whether the inline plan map fits in the available room below `non_map_stack`, builds
/// its `Presence`-glided card (or frozen exit copy), and returns
/// `(show_header_map_btn, inline_map_shown, card, occupied_h)`.
fn inline_map_slot(
	plan: Option<&RightPlanData>,
	space_color: Option<usize>,
	plan_room: &PlanRoom<'_>,
	hovered_step: &Entity<HoveredStep>,
	window: &mut Window,
	cx: &mut App,
) -> (bool, bool, Option<AnyElement>, f32) {
	let was_shown = window.use_keyed_state("ow-right:plan-map-shown", cx, |_, _| false);
	let frozen_map = window.use_keyed_state("ow-right:plan-map-frozen", cx, |_, _| None::<FrozenInlineMap>);
	let (card_chrome_h, card_inner_w, accent) = {
		let tokens = &cx.look().tokens;
		let head_h = f32::from(tokens.size.key).max(f32::from(tokens.type_.section.line));
		// 16 top + 16 bottom + 10 gap + head + 2 pt cushion so subpixel rounding never overflows.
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
		let prev_shown = *was_shown.read(cx);
		if prev_shown && let Some(frozen) = frozen_map.read(cx).clone() {
			return (false, false, Some(frozen_card(&frozen, cx)), INLINE_MAP_GAP + card_chrome_h + frozen.fit.well_h);
		}
		return (branches && !prev_shown, false, None, 0.);
	}
	if !plan_room.scrollable {
		return (branches, false, None, 0.);
	}
	let (Some(viewport_h), Some(non_map_h)) = (plan_room.viewport_h, plan_room.non_map_h.and_then(|c| c.get())) else {
		// Unseen Frame 0 or 1-frame initial tab measurement: suppress fallback header button flash
		// and defer `Presence::of` until measured so Frame 1 starts at rest in the true state.
		return (false, false, None, 0.);
	};
	let avail_card_h = (viewport_h - non_map_h - plan_room.bottom_pad - INLINE_MAP_GAP).max(0.).floor();
	let prev_shown = *was_shown.read(cx);
	let live_fit: Option<(Rc<PlanLayout>, InlineMapFit)> = plan.filter(|p| p.branches()).and_then(|p| {
		let layout = compact_layout_of(p.steps.len(), &p.links, cx).ok()?;
		let fit = inline_map_fit(&layout, card_inner_w, avail_card_h, card_chrome_h, prev_shown)?;
		Some((layout, fit))
	});
	let shown = live_fit.is_some();
	if shown != prev_shown {
		was_shown.update(cx, |slot, _| *slot = shown);
	}
	if !shown && hovered_step.read(cx).is_some() {
		hovered_step.update(cx, |slot, _| *slot = None);
	}
	if let (Some((layout, fit)), Some(p)) = (&live_fit, plan) {
		let changed = frozen_map
			.read(cx)
			.as_ref()
			.is_none_or(|prev| !Rc::ptr_eq(&prev.layout, layout) || prev.fit != *fit || prev.steps != p.steps || prev.accent != accent);
		if changed {
			frozen_map.update(cx, |slot, _| *slot = Some(FrozenInlineMap { layout: layout.clone(), fit: *fit, steps: p.steps.clone(), accent }));
		}
	}
	let map_id = ElementId::Name("ow-right:plan-map-room".into());
	let presence = Presence::of(&map_id, shown, window, cx).following();
	let (map_el, occ) = if !presence.drawn() {
		(None, 0.)
	} else if let (Some((layout, fit)), Some(p)) = (&live_fit, plan) {
		let card = inline_plan_map_card(
			InlinePlanMap { layout, fit: *fit, steps: &p.steps, accent, hovered: hovered_step, on_expand: p.on_map.clone(), on_jump: p.on_jump_step.clone(), leaving: false },
			cx,
		);
		(presence.row(&map_id, px(INLINE_MAP_GAP), card, window, cx), (INLINE_MAP_GAP + card_chrome_h + fit.well_h) * presence.room)
	} else if let Some(frozen) = frozen_map.read(cx).clone() {
		(presence.row(&map_id, px(INLINE_MAP_GAP), frozen_card(&frozen, cx), window, cx), (INLINE_MAP_GAP + card_chrome_h + frozen.fit.well_h) * presence.room)
	} else {
		(None, 0.)
	};
	(branches && !shown, shown, map_el, occ)
}

/// Renders the hug-content `Plan` card (`Step N` header, optional `Plan map` fallback,
/// permanent `End plan`, and aligned vertical step or homework problem rows). The lit row's fill
/// slides to the next as the current step moves on.
pub(crate) fn right_plan_card(
	plan: &RightPlanData,
	space_color: Option<usize>,
	(show_header_map_btn, tether_hover): (bool, bool),
	hovered_step: &Entity<HoveredStep>,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let (one, two, space_fill, well, radius_row) = {
		let tokens = &cx.look().tokens;
		(tokens.text.one, tokens.text.two, space_color.map_or(tokens.text.one, |i| tokens.spaces[i % tokens.spaces.len()].fill), tokens.surface.well, tokens.radius.row)
	};

	let map_btn = show_header_map_btn
		.then(|| {
			let on_map = plan.on_map.as_ref()?.clone();
			Some(
				Key::new(ctl("lesson", "plan-map-open"), KeyKind::Tile)
					.snug()
					.px(px(10.))
					.gap(px(6.))
					.child(PixelIcon::new(PixelGlyph::Branch).size(px(13.)).color(two))
					.child(Words::new("Plan map", Role::Key, one).named("lesson", "plan-map-label"))
					.on_click(move |_, window, cx| on_map(window, cx)),
			)
		})
		.flatten();

	let end_btn = plan.on_end_plan.as_ref().map(|cb| {
		let on_end = cb.clone();
		let mut k = Key::new(ctl("lesson", "end-plan"), KeyKind::Tile)
			.snug()
			.px(px(10.))
			.disabled(plan.busy)
			.child(Words::new("End plan", Role::Key, one).named("lesson", "end-plan"));
		if !plan.busy {
			k = k.on_click(move |_, window, cx| on_end(window, cx));
		}
		k
	});

	let head_words = crossing("ow-right", "plan-head", &plan.header_label(), |text, named| Some(named.words(Words::new(text.clone(), Role::Section, one), "plan-head")), window, cx);
	// The words take their own width, so the keys beside them stay on their line.
	let head_words = div().flex_none().child(head_words);
	let head = h_flex()
		.w_full()
		.flex_wrap()
		.items_center()
		.justify_between()
		.gap(px(8.))
		.child(head_words)
		.child(h_flex().flex_none().items_center().gap(px(6.)).children(map_btn).children(end_btn));

	let homework = plan.is_homework && !plan.problems.is_empty();
	let (rows, lit): (Vec<AnyElement>, Option<usize>) = if homework {
		let rows = plan.problems.iter().map(|item| homework_row(item, plan.problems_blocked, space_fill, plan.on_pick_problem.as_ref(), window, cx)).collect();
		(rows, plan.problems.iter().position(|item| item.open))
	} else {
		let branches = plan.branches();
		let num_w = branches.then(|| width_of(if plan.steps.len() >= 10 { "99" } else { "9" }, Role::Count, window, cx));
		let style = StepRowStyle { space_fill, num_w, tether_hover, hovered: hovered_step, on_jump: plan.on_jump_step.as_ref() };
		let rows = plan.steps.iter().enumerate().map(|(idx, step)| plan_step_row(idx, step, style, window, cx)).collect();
		(rows, plan.steps.iter().position(|step| step.current))
	};
	let rows = sliding("plan-lit", v_flex().w_full().gap(px(4.)).children(rows), lit, well, radius_row, window, cx);

	sheet(cx)
		.id(reg("ow-right:plan"))
		.w_full()
		.p(px(16.))
		.gap(px(12.))
		.flex()
		.flex_col()
		.child(head)
		.child(rows)
		.test_support()
		.into_any_element()
}

/// What a step's or problem's mark shows.
#[derive(Clone, Copy, PartialEq)]
enum Mark {
	Done,
	Current,
	Upcoming,
}

/// A step's or problem's mark: a check when done, a dot in the space's color when current, a dot
/// at the edge's tone after. A change fades from one to the other, never in one frame, mixing the
/// dot's color channel by channel so it moves evenly. The dot is drawn over the check, so where
/// they overlap the pixels change by one fade's share a frame, not two. A dot that gives way to the
/// check keeps its color, so it fades out in one move and not two.
fn mark(id: &str, state: Mark, space_fill: Hsla, window: &mut Window, cx: &mut App) -> AnyElement {
	let (edge, check_ink, key) = (cx.look().tokens.surface.edge, cx.look().tokens.text.two, cx.look().moves.key);
	let (done, lit) = window.with_element_namespace(ElementId::Name(format!("plan-mark:{id}").into()), |window| {
		let wanted = if state == Mark::Current { 1. } else { 0. };
		let kept = window.use_keyed_state("lit", cx, |_, _| wanted);
		let lit = if state == Mark::Done { *kept.read(cx) } else { wanted };
		kept.update(cx, |kept, _| *kept = lit);
		let done = to("done", if state == Mark::Done { 1. } else { 0. }, key, Travel::Tone, window, cx);
		(done, to("lit", lit, key, Travel::Tone, window, cx))
	});
	let centered = || div().absolute().top_0().left_0().size_full().flex().items_center().justify_center();
	let check = (done > 0.).then(|| centered().opacity(done).child(PixelIcon::new(PixelGlyph::Check).size(px(13.)).color(check_ink)));
	let dot = (done < 1.).then(|| centered().opacity(1. - done).child(div().size(px(8.)).flex_none().rounded_full().bg(mix(edge, space_fill, lit))));
	div().relative().w(px(16.)).h(px(24.)).flex_none().children(check).children(dot).into_any_element()
}

/// How a step's or problem's words stand.
#[derive(Clone, Copy, PartialEq)]
enum Ink {
	/// The lit row's, in Medium.
	Lit,
	Bright,
	Quiet,
}

/// A step's or problem's words. They cross-fade where they stand when their text changes; their ink
/// eases and their weight changes at once, so no second copy of a title is ever drawn in the other
/// weight, which could wrap onto the next row.
fn label(id: &str, thing: &str, title: SharedString, ink: Ink, window: &mut Window, cx: &mut App) -> AnyElement {
	let (one, two, key) = (cx.look().tokens.text.one, cx.look().tokens.text.two, cx.look().moves.key);
	let lit = window.with_element_namespace(ElementId::Name(format!("plan-label:{id}").into()), |window| to("lit", if ink == Ink::Quiet { 0. } else { 1. }, key, Travel::Tone, window, cx));
	let color = mix(two, one, lit);
	crossing(
		"lesson",
		id,
		&title,
		move |title, named| {
			let words = Words::new(title.clone(), Role::Ui, color).wraps();
			Some(named.words(if ink == Ink::Lit { words.medium() } else { words }, thing))
		},
		window,
		cx,
	)
}

#[derive(Clone, Copy)]
struct StepRowStyle<'a> {
	space_fill: Hsla,
	num_w: Option<Pixels>,
	tether_hover: bool,
	hovered: &'a Entity<HoveredStep>,
	on_jump: Option<&'a KeyCallback>,
}

fn plan_step_row(idx: usize, step: &RightPlanStep, style: StepRowStyle<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	let state = if step.done {
		Mark::Done
	} else if step.current {
		Mark::Current
	} else {
		Mark::Upcoming
	};
	let marker_slot = mark(&step.id, state, style.space_fill, window, cx);

	let ink = if step.current {
		Ink::Lit
	} else if step.done && step.jump_to.is_some() {
		Ink::Bright
	} else {
		Ink::Quiet
	};
	let title = label(&format!("plan-title:{}", step.id), &format!("plan-{idx}"), step.title.clone(), ink, window, cx);
	let (num_ink, hover_fill, radius_row) = {
		let tokens = &cx.look().tokens;
		let base = if step.current { tokens.text.one } else { tokens.text.two };
		let num_ink = tokens.panel_ink(base, tokens.glass.panel.fill, tokens.surface.placeholder);
		(num_ink, tokens.surface.hover, tokens.radius.row)
	};
	let number_slot = style.num_w.map(|w| {
		div()
			.w(w)
			.flex_none()
			.pt(px(2.))
			.child(Words::new((idx + 1).to_string(), Role::Count, num_ink).named("lesson", &format!("plan-{idx}-num")))
	});
	let clickable_jump = step.done && step.jump_to.is_some() && style.on_jump.is_some();
	// Only wash clickable `KeyKind::Row` steps when hovered from the inline map node so direct
	// pointer hover never stacks two hover washes.
	let hovered_val = *style.hovered.read(cx);
	let show_tether_wash = style.tether_hover && !step.current && match hovered_val {
		Some((i, from_map)) if i == idx => from_map || !clickable_jump,
		_ => false,
	};

	let mut row = h_flex()
		.id(reg(&format!("lesson:plan-{idx}-cell")))
		.w_full()
		.min_w_0()
		.items_start()
		.px(px(8.))
		.py(px(6.))
		.gap(px(10.))
		.when(show_tether_wash, |el| el.rounded(radius_row).bg(hover_fill))
		.child(marker_slot)
		.children(number_slot)
		.child(div().flex_1().min_w_0().child(title));

	if style.tether_hover {
		let hovered = style.hovered.clone();
		row = row.on_hover(move |over, _, cx| {
			let next = if *over {
				Some((idx, false))
			} else if *hovered.read(cx) == Some((idx, false)) {
				None
			} else {
				return;
			};
			if *hovered.read(cx) != next {
				hovered.update(cx, |slot, cx| {
					*slot = next;
					cx.notify();
				});
			}
		});
	}
	let row = row.test_support();

	if step.done
		&& let Some(target) = step.jump_to.clone()
		&& let Some(cb) = style.on_jump
	{
		let on_jump = cb.clone();
		let tip = match step.graded_right {
			Some((right, graded)) => format!("{}, {right} of {graded} right", step.title),
			None => step.title.to_string(),
		};
		return Key::new(ctl("lesson", &format!("plan-{idx}-jump")), KeyKind::Row)
			.w_full()
			.min_w_0()
			.p(px(0.))
			.tip(tip)
			.child(row)
			.on_click(move |_, window, cx| on_jump(target.clone(), window, cx))
			.into_any_element();
	}
	row.into_any_element()
}

fn homework_row(
	item: &RightHomeworkItem,
	blocked: Option<&'static str>,
	space_fill: Hsla,
	on_pick: Option<&KeyCallback>,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let state = if item.done {
		Mark::Done
	} else if item.open {
		Mark::Current
	} else {
		Mark::Upcoming
	};
	let marker_slot = mark(&format!("problem-{}", item.number), state, space_fill, window, cx);
	let ink = if item.open { Ink::Lit } else { Ink::Quiet };
	let (one, two, key) = (cx.look().tokens.text.one, cx.look().tokens.text.two, cx.look().moves.key);
	let lit = window.with_element_namespace(ElementId::Name(format!("plan-number:{}", item.number).into()), |window| to("lit", if item.open { 1. } else { 0. }, key, Travel::Tone, window, cx));
	let number_ink = mix(two, one, lit);
	let num = Words::new(item.number.clone(), Role::Count, number_ink).named("lesson", &format!("problem-{}-number", item.number));
	let name = (item.title != item.number).then(|| label(&format!("problem-title:{}", item.number), &format!("problem-{}-title", item.number), item.title.clone(), ink, window, cx));
	let tip = match blocked {
		Some(why) if !item.open => format!("{}. {why}", item.title),
		_ => item.title.to_string(),
	};
	let content = h_flex()
		.w_full()
		.min_w_0()
		.items_start()
		.px(px(8.))
		.py(px(6.))
		.gap(px(10.))
		.child(marker_slot)
		.child(div().flex_none().pt(px(2.)).child(num))
		.children(name.map(|el| div().flex_1().min_w_0().child(el)));

	if let Some(cb) = on_pick {
		let on_pick = cb.clone();
		let number = item.number.clone();
		Key::new(ctl("lesson", &format!("problem-{}", item.number)), KeyKind::Row)
			.w_full()
			.min_w_0()
			.p(px(0.))
			.tip(tip)
			.child(content)
			.on_click(move |_, window, cx| on_pick(number.clone(), window, cx))
			.into_any_element()
	} else {
		content.into_any_element()
	}
}

/// Separate hug-content `Kept` card showing earned takeaway sentences; hidden completely at 0 items.
pub(crate) fn right_kept_card(kept: &[KeptItem], window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	if kept.is_empty() {
		return None;
	}
	let (one, two) = (cx.look().tokens.text.one, cx.look().tokens.text.two);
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
			inset(cx)
				.w_full()
				.px(px(12.))
				.py(px(10.))
				.flex()
				.flex_col()
				.gap(px(4.))
				.children(phrase)
				.child(text)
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
