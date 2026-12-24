//! The plan as a map. A branching plan shows a compact inline Plan map card below the right-column
//! Plan and Kept cards whenever vertical room permits, falling back to a Plan map key in the Plan
//! header (or narrow plan bar) when room is tight. Clicking Enlarge or Plan map opens "The plan":
//! every step numbered and laid out by dagre with clickable visited nodes that jump straight to
//! their first answer, 2 px connectors, and drag/wheel/pinch/keyboard pan and zoom.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ClickEvent, ElementId, Entity, FontWeight, Global, Hsla, MouseButton, PathBuilder, Pixels, Point, SharedString, TestSupportExt as _, Window, canvas, div, point, px};

use super::plan::{PlanAt, plan_bar_key};
use crate::derive::P;
use crate::derive::plan_map::{ARROW_HEAD, CompactMetrics, HEAD_MOUTH, InlineMapFit, NodeMetrics, PlanLayout, RankDir, Seg, StepBox, compact_plan_layout, plan_branches, plan_layout};
use crate::kit::dialog::{self, Card, Open};
use crate::kit::glass;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::one_window::files_column::KeyCallback;
use crate::kit::one_window::right_plan::{HoveredStep, RightPlanStep};
use crate::kit::pan_zoom::{DRAG_THRESHOLD, FitPicture, FitView, fit_view_with_overlay};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::sheet::{inset, sheet};
use crate::kit::words::{Role, Words, medium_width_of, tip};
use crate::kit::writing_row::OnPress;
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::glass::Glass;
use crate::look::tint::{mix, over};
use crate::magnifier::{Camera, Room};
use crate::pages::lesson::{Enlarged, LessonPage};
use crate::records::lesson::StepJump;

/// Room around the diagram, so the outermost boxes and arrowheads keep breathing room.
const GRAPH_PAD: f32 = 16.;
/// The pop-up's view (canvas plus foot bar) is this tall where the window has room.
const VIEW_H: f32 = 460.;

/// Cached dagre layout keyed by titles, links, and active UI font size bits.
type Laid = (Vec<SharedString>, Vec<(usize, usize)>, u32, Result<Rc<PlanLayout>, String>);

/// Laid out plans kept by their titles, links, and text scale so dagre runs once per plan/zoom.
#[derive(Default)]
struct Layouts(Vec<Laid>);

impl Global for Layouts {}

/// Cached compact inline dagre layouts keyed by step count, links, UI font size bits, and rank dir.
type CompactLaid = (usize, Vec<(usize, usize)>, u32, RankDir, Result<Rc<PlanLayout>, String>);

#[derive(Default)]
struct CompactLayouts(Vec<CompactLaid>);

impl Global for CompactLayouts {}

/// Returns the cached compact layout in `dir` (`LR` or `TB`) for the inline right-column plan map.
pub(crate) fn compact_layout_of(step_count: usize, links: &[(usize, usize)], dir: RankDir, cx: &mut App) -> Result<Rc<PlanLayout>, String> {
	let font_size = f32::from(cx.look().tokens.type_.ui.size);
	let size_bits = font_size.to_bits();
	{
		let kept = cx.default_global::<CompactLayouts>();
		if let Some((_, _, _, _, layout)) = kept.0.iter().find(|(n, l, sb, d, _)| *n == step_count && l == links && *sb == size_bits && *d == dir) {
			return layout.clone();
		}
	}
	let metrics = CompactMetrics::for_scale(font_size, step_count, dir);
	let built = compact_plan_layout(step_count, links, metrics, dir).map(Rc::new);
	let kept = cx.default_global::<CompactLayouts>();
	if kept.0.len() >= 16 {
		drop(kept.0.remove(0));
	}
	kept.0.push((step_count, links.to_vec(), size_bits, dir, built.clone()));
	built
}

fn layout_of(
	titles: &[SharedString],
	links: &[(usize, usize)],
	metrics: NodeMetrics,
	window: &Window,
	cx: &mut App,
) -> Result<Rc<PlanLayout>, String> {
	let size_bits = f32::from(cx.look().tokens.type_.ui.size).to_bits();
	{
		let kept = cx.default_global::<Layouts>();
		if let Some((_, _, _, layout)) = kept.0.iter().find(|(t, l, sb, _)| t == titles && l == links && *sb == size_bits) {
			return layout.clone();
		}
	}
	let names: Vec<&str> = titles.iter().map(SharedString::as_ref).collect();
	let built = plan_layout(&names, links, metrics, |line| f32::from(medium_width_of(line, Role::Ui, window, cx))).map(Rc::new);
	let kept = cx.default_global::<Layouts>();
	if kept.0.len() >= 4 {
		drop(kept.0.remove(0));
	}
	kept.0.push((titles.to_vec(), links.to_vec(), size_bits, built.clone()));
	built
}

/// Where a step stands for the pop-up.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Status {
	Visited,
	Current,
	Upcoming,
}

/// Compact Plan map action key for branching plans (used in both folded bar and unfolded header).
pub(crate) fn plan_map_key(page: &Entity<LessonPage>, at: PlanAt<'_>, cx: &App) -> Option<AnyElement> {
	if !plan_branches(at.steps.len(), at.links) {
		return None;
	}
	let page = page.clone();
	let icon = PixelIcon::new(PixelGlyph::Branch).color(cx.look().tokens.text.two);
	let key = plan_bar_key("plan-map-open", icon, "Plan map", "plan-map-label", cx)
		.on_click(move |_, window, cx| {
			page.update(cx, |page, cx| page.enlarge(Enlarged::Plan, window, cx));
		});
	Some(key.into_any_element())
}

/// The plan's steps, links, jumps, and space accent for the modal diagram.
pub(crate) struct PlanSteps<'a> {
	pub(crate) titles: &'a [SharedString],
	pub(crate) links: &'a [(usize, usize)],
	pub(crate) visited: &'a [bool],
	pub(crate) jumps: &'a [Option<StepJump>],
	pub(crate) current: Option<usize>,
	pub(crate) color: Hsla,
}

/// Callback invoked when the learner clicks a visited step node to jump to its first answer.
pub(crate) type OnJump = Rc<dyn Fn(SharedString, &mut Window, &mut App)>;

/// Shared inputs for building the viewport-space node overlay inside "The plan".
struct NodeDraw<'a> {
	layout: &'a PlanLayout,
	titles: &'a [SharedString],
	status: &'a [Status],
	jumps: &'a [Option<StepJump>],
	accent: Hsla,
	metrics: NodeMetrics,
	cam: Camera,
	view: &'a Entity<FitView>,
	on_jump: &'a OnJump,
}

/// "The plan" modal over the lesson.
pub(crate) fn plan_dialog(
	steps: PlanSteps<'_>,
	open: &Open,
	view: &Entity<FitView>,
	on_jump: OnJump,
	on_close: impl Fn(&mut Window, &mut App) + 'static,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let card_w = dialog::width(px(1080.), window, cx);
	let (muted, wrong, well, ui_size, ui_line, bar_edge) = {
		let tokens = &cx.look().tokens;
		(tokens.bar.muted, tokens.error_ink(), tokens.bar.card, f32::from(tokens.type_.ui.size), f32::from(tokens.type_.ui.line), tokens.bar.edge)
	};
	let shown: AnyElement = if steps.titles.is_empty() {
		Words::new("No plan in this lesson yet.", Role::Ui, muted).named("plan-popup", "empty").into_any_element()
	} else {
		let metrics = NodeMetrics::for_scale(ui_size, ui_line);
		match layout_of(steps.titles, steps.links, metrics, window, cx) {
			Err(_) => Words::new("Could not lay out this plan.", Role::Ui, wrong).named("plan-popup", "error").into_any_element(),
			Ok(layout) => {
				let status: Vec<Status> = (0..steps.titles.len())
					.map(|at| match (Some(at) == steps.current, steps.visited.get(at).copied().unwrap_or(false)) {
						(true, _) => Status::Current,
						(false, true) => Status::Visited,
						(false, false) => Status::Upcoming,
					})
					.collect();
				let size = Room { w: layout.width + 2. * GRAPH_PAD, h: layout.height + 2. * GRAPH_PAD };
				let height = px(VIEW_H.min(f32::from(window.viewport_size().height) - 240.).max(220.));
				let spec = FitPicture { name: "plan-popup", size, fit_tip: "Fit plan to screen", height, fill: well, on_popup: true };
				let links_layout = layout.clone();
				let links_status = status.clone();
				let drawing = canvas(|_, _, _| (), move |bounds, (), window, cx| {
					paint_links_scaled(&links_layout, &links_status, bounds.origin + point(px(GRAPH_PAD), px(GRAPH_PAD)), 1.0, window, cx);
				})
				.size_full();
				let node_titles: Vec<SharedString> = steps.titles.to_vec();
				let node_jumps: Vec<Option<StepJump>> = steps.jumps.to_vec();
				let accent = steps.color;
				let nodes_view = view.clone();
				fit_view_with_overlay(
					spec,
					view,
					drawing.into_any_element(),
					move |cam, cx| {
						let draw = NodeDraw { layout: &layout, titles: &node_titles, status: &status, jumps: &node_jumps, accent, metrics, cam, view: &nodes_view, on_jump: &on_jump };
						Some(node_overlay(&draw, cx))
					},
					window,
					cx,
				)
			}
		}
	};
	let body = v_flex().w_full().gap(px(12.)).child(legend(steps.color, bar_edge, cx)).child(shown).into_any_element();
	let card = Card { name: "plan-popup", title: SharedString::from("The plan"), width: card_w, body, has_cancel: false };
	dialog::draw(open, card, on_close, window, cx)
}

/// Compact legend row matching the strip's exact status symbols (no dot dividers).
fn legend(accent: Hsla, bar_edge: Hsla, cx: &App) -> AnyElement {
	let (bar, corner) = (cx.look().tokens.bar, cx.look().tokens.radius.square);
	let swatch = |fill: Hsla| div().flex_none().size(px(8.)).rounded(corner).bg(fill);
	let item = |mark: AnyElement, label: &'static str, id: &'static str| {
		h_flex().items_center().gap(px(6.)).child(mark).child(Words::new(label, Role::Small, bar.muted).upright().named("plan-popup", id))
	};
	h_flex()
		.w_full()
		.items_center()
		.gap(px(16.))
		.child(item(PixelIcon::new(PixelGlyph::Check).color(bar.ink).into_any_element(), "Done", "legend-done"))
		.child(item(swatch(accent).into_any_element(), "Current", "legend-current"))
		.child(item(swatch(bar_edge).into_any_element(), "Upcoming", "legend-upcoming"))
		.into_any_element()
}

/// Viewport-space interactive GPUI nodes positioned from `draw.cam`, giving 1:1 hitboxes, crisp
/// text at every zoom level, and real accessible node labels.
fn node_overlay(draw: &NodeDraw<'_>, cx: &App) -> AnyElement {
	let nodes = draw.layout.boxes.iter().enumerate().filter_map(|(at, maybe_box)| {
		let b = maybe_box.as_ref()?;
		Some(plan_node(at, b, draw, cx))
	});
	div().id(reg("pan:plan-popup-nodes")).absolute().inset_0().overflow_hidden().children(nodes).test_support().into_any_element()
}

/// One positioned step card inside the viewport overlay.
fn plan_node(at: usize, b: &StepBox, draw: &NodeDraw<'_>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let here = draw.status.get(at).copied().unwrap_or(Status::Upcoming);
	let title = draw.titles.get(at).cloned().unwrap_or_default();
	let jump = draw.jumps.get(at).cloned().flatten().filter(|_| here == Status::Visited);
	let z = draw.cam.zoom;
	let x = draw.cam.x + (b.x - draw.layout.origin.0 + GRAPH_PAD) * z;
	let y = draw.cam.y + (b.y - draw.layout.origin.1 + GRAPH_PAD) * z;
	let w = (b.w * z).max(24.);
	let h = (b.h * z).max(20.);
	let pad_x = (draw.metrics.pad_x * z).max(3.);
	let pad_y = (draw.metrics.pad_y * z).max(2.);
	let title_px = (f32::from(tokens.type_.ui.size) * z).clamp(6., 28.);
	let line_px = (draw.metrics.line_h * z).clamp(8., 38.);
	let count_px = (f32::from(tokens.type_.count.size) * z).clamp(6., 24.);
	let head_h = (draw.metrics.head_h * z).max(10.);
	let (bg, bar_strip, num_ink, title_ink, weight) = match here {
		Status::Current => (gpui_kit::transparent_black(), Some(draw.accent), tokens.text.one, tokens.text.one, FontWeight::MEDIUM),
		Status::Visited => (tokens.bar.hover, Some(tokens.bar.ink), tokens.bar.ink, tokens.bar.ink, FontWeight::NORMAL),
		Status::Upcoming => (tokens.bar.fill, Some(tokens.bar.edge), tokens.bar.muted, tokens.bar.muted, FontWeight::NORMAL),
	};
	let check = (here == Status::Visited).then(|| PixelIcon::new(PixelGlyph::Check).size(px((10. * z).clamp(7., 16.))).color(num_ink));
	let num = div()
		.font_family(tokens.fonts.ui)
		.font_features(Role::Count.features())
		.text_size(px(count_px))
		.line_height(px(head_h))
		.text_color(num_ink)
		.child((at + 1).to_string());
	let head = h_flex().h(px(head_h)).items_center().gap(px((5. * z).max(3.))).children(check).child(num);
	let lines = b.lines.iter().map(|line| {
		div()
			.font_family(tokens.fonts.ui)
			.text_size(px(title_px))
			.line_height(px(line_px))
			.font_weight(weight)
			.text_color(title_ink)
			.whitespace_nowrap()
			.child(line.clone())
	});
	let body = v_flex()
		.size_full()
		.overflow_hidden()
		.px(px(pad_x))
		.py(px(pad_y))
		.gap(px((draw.metrics.head_gap * z).max(2.)))
		.rounded(tokens.radius.row)
		.when_some(bar_strip, |el, color| el.border_l_2().border_color(color))
		.child(head)
		.child(v_flex().w_full().min_w_0().children(lines));
	let holder = div().absolute().left(px(x)).top(px(y)).w(px(w)).h(px(h));
	let Some(jump) = jump else {
		// The current step is the lit one, in the lit glass; the others take the bar's tones.
		let lit = (here == Status::Current).then(|| glass::backdrop(Glass { radius: tokens.radius.row, ..tokens.glass.lit }));
		return holder.children(lit).child(body.bg(bg)).into_any_element();
	};
	let tip = match jump.right {
		Some((right, graded)) => format!("{title}, {right} of {graded} right"),
		None => title.to_string(),
	};
	let to = jump.to;
	let jump_cb = draw.on_jump.clone();
	let view = draw.view.clone();
	// A row and not a bar's key, which would keep the press from the view under it.
	let key = Key::new(ctl("plan-popup", &format!("step-{at}")), KeyKind::Row)
		.fill(bg)
		.corner(tokens.radius.row)
		.size_full()
		.items_start()
		.tip(tip)
		.child(body)
		.on_click(move |event, window, cx| {
			// The step moves along with a pan, so the pointer is still on it when the pan ends.
			let dragged = matches!(event, ClickEvent::Mouse(click) if (click.up.position - click.down.position).magnitude() >= f64::from(DRAG_THRESHOLD));
			if !(dragged && view.read(cx).pans()) {
				jump_cb(to.clone(), window, cx);
			}
		});
	holder.child(key).into_any_element()
}

/// Inputs for the compact inline plan map card shown below the right-column Plan card.
pub(crate) struct InlinePlanMap<'a> {
	pub(crate) layout: &'a Rc<PlanLayout>,
	pub(crate) fit: InlineMapFit,
	pub(crate) steps: &'a [RightPlanStep],
	pub(crate) accent: Hsla,
	pub(crate) hovered: &'a Entity<HoveredStep>,
	pub(crate) on_expand: Option<OnPress>,
	pub(crate) on_jump: Option<KeyCallback>,
	/// True while fading out so its Enlarge key uses an inert non-`ctl:` id and never collides
	/// with the live `Plan map` button that just appeared in the Plan header.
	pub(crate) leaving: bool,
}

/// Renders the inline right-column `Plan map` card: `Plan map` heading + `Enlarge` tile above a
/// hug-content inset well holding the scaled LR or auto-TB DAG, with bidirectional hover highlight
/// and click-to-jump on visited steps.
pub(crate) fn inline_plan_map_card(spec: InlinePlanMap<'_>, cx: &App) -> AnyElement {
	let (one, two, key_ink) = {
		let tokens = &cx.look().tokens;
		// Lift key text only on the lightest looks so Enlarge keeps 4.5 contrast over tile glass.
		let key_ink = tokens.panel_ink(tokens.text.one, tokens.glass.panel.fill, tokens.surface.hover);
		(tokens.text.one, tokens.text.two, key_ink)
	};
	let key_id = if spec.leaving { ElementId::Name("ow-right:plan-map-open-leaving".into()) } else { ctl("lesson", "plan-map-open") };
	let label_thing = if spec.leaving { "plan-map-label-leaving" } else { "plan-map-label" };
	let head_thing = if spec.leaving { "plan-map-head-leaving" } else { "plan-map-head" };

	let mut enlarge = Key::new(key_id, KeyKind::Tile)
		.snug()
		.px(px(10.))
		.gap(px(6.))
		.child(Icon::new(IconName::Maximize).size(px(13.)).text_color(two))
		.child(Words::new("Enlarge", Role::Key, key_ink).named("lesson", label_thing));
	if !spec.leaving
		&& let Some(on_expand) = spec.on_expand.clone()
	{
		enlarge = enlarge.on_click(move |_, window, cx| on_expand(window, cx));
	}

	let head = h_flex()
		.w_full()
		.items_center()
		.justify_between()
		.gap(px(8.))
		.child(div().flex_none().child(Words::new("Plan map", Role::Section, one).named("ow-right", head_thing)))
		.child(enlarge);

	let status: Vec<Status> = spec
		.steps
		.iter()
		.map(|step| {
			if step.current {
				Status::Current
			} else if step.done {
				Status::Visited
			} else {
				Status::Upcoming
			}
		})
		.collect();

	let fit = spec.fit;
	let links_layout = spec.layout.clone();
	let links_status = status.clone();
	let links_canvas = canvas(|_, _, _| (), move |bounds, (), window, cx| {
		paint_links_scaled(&links_layout, &links_status, bounds.origin + point(px(fit.offset_x), px(fit.offset_y)), fit.scale, window, cx);
	})
	.size_full();

	let hovered_step = spec.hovered.read(cx).map(|(idx, _)| idx);
	let nodes: Vec<AnyElement> = spec
		.layout
		.boxes
		.iter()
		.enumerate()
		.filter_map(|(at, maybe_box)| {
			let b = maybe_box.as_ref()?;
			let step = spec.steps.get(at)?;
			let here = status.get(at).copied().unwrap_or(Status::Upcoming);
			Some(inline_node(at, b, step, here, hovered_step == Some(at), &spec, cx))
		})
		.collect();

	let well = inset(cx)
		.id(reg("ow-right:plan-map-canvas"))
		.w_full()
		.h(px(fit.well_h))
		.relative()
		.overflow_hidden()
		.child(links_canvas)
		.child(div().absolute().inset_0().children(nodes))
		.test_support();

	sheet(cx)
		.id(reg("ow-right:plan-map"))
		.w_full()
		.p(px(16.))
		.gap(px(10.))
		.flex()
		.flex_col()
		.child(head)
		.child(well)
		.test_support()
		.into_any_element()
}

/// One compact node inside the inline plan map well: plain `div` (never `ctl:`), matching the Plan
/// card and modal status hierarchy, with tooltip, bidirectional hover highlight, and click-to-jump
/// on visited steps.
fn inline_node(
	at: usize,
	b: &StepBox,
	step: &RightPlanStep,
	here: Status,
	is_hovered: bool,
	spec: &InlinePlanMap<'_>,
	cx: &App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let fit = spec.fit;
	let x = fit.offset_x + (b.x - spec.layout.origin.0) * fit.scale;
	let y = fit.offset_y + (b.y - spec.layout.origin.1) * fit.scale;
	let w = b.w * fit.scale;
	let h = b.h * fit.scale;
	let radius = px((6. * fit.scale).clamp(4., 8.));
	let ui_scale = (f32::from(tokens.type_.ui.size) / 15.).clamp(0.85, 1.35);
	let base_num = (f32::from(tokens.type_.count.size) * 0.86).clamp(10.5, 22.);
	let num_px = (base_num * fit.scale).clamp(10.5, base_num);

	let (base_bg, bar_color, text_ink, weight) = match here {
		Status::Current => (mix(tokens.surface.selected, spec.accent, 0.36), spec.accent, tokens.text.one, FontWeight::MEDIUM),
		Status::Visited => (tokens.surface.selected, tokens.text.two, tokens.text.one, FontWeight::NORMAL),
		Status::Upcoming => (tokens.surface.placeholder, tokens.bar.edge, tokens.text.two, FontWeight::NORMAL),
	};
	let bg = if is_hovered { over(tokens.surface.hover, base_bg) } else { base_bg };
	let show_check = here == Status::Visited && w >= 34. * ui_scale;
	let check = show_check.then(|| PixelIcon::new(PixelGlyph::Check).size(px((10. * fit.scale).clamp(8., 11.))).color(text_ink));
	// Inset rounded status pill so GPUI's box-clip never leaks square corners on compact nodes.
	let left_bar = div().absolute().left(px(1.5)).top(px(3.)).bottom(px(3.)).w(px(2.)).rounded_full().bg(bar_color);

	let num = div()
		.font_family(tokens.fonts.ui)
		.font_features(Role::Count.features())
		.text_size(px(num_px))
		.line_height(px(num_px * 1.15))
		.font_weight(weight)
		.text_color(text_ink)
		.child((at + 1).to_string());

	let tip_text: SharedString = match step.graded_right {
		Some((right, graded)) => format!("{}, {right} of {graded} right", step.title).into(),
		None => step.title.clone(),
	};
	let hovered = spec.hovered.clone();
	let jump = (here == Status::Visited && !spec.leaving)
		.then(|| step.jump_to.clone().zip(spec.on_jump.clone()))
		.flatten();

	let mut node = h_flex()
		.id(ElementId::Name(format!("ow-right-map-node-{at}").into()))
		.absolute()
		.left(px(x))
		.top(px(y))
		.w(px(w))
		.h(px(h))
		.pl(px(4.))
		.items_center()
		.justify_center()
		.gap(px(2.))
		.rounded(radius)
		.bg(bg)
		.overflow_hidden()
		.child(left_bar)
		.children(check)
		.child(num)
		.tooltip(move |window, cx| tip(tip_text.clone(), window, cx))
		.on_hover(move |over, _, cx| {
			let next = if *over {
				Some((at, true))
			} else if *hovered.read(cx) == Some((at, true)) {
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

	if let Some((target, on_jump)) = jump {
		node = node.cursor_pointer().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).on_click(move |_, window, cx| {
			on_jump(target.clone(), window, cx);
		});
	}

	node.test_support().into_any_element()
}

/// Paints connecting links and arrowheads at `origin` scaled by `scale` (shared by modal and inline map).
fn paint_links_scaled(layout: &PlanLayout, status: &[Status], origin: Point<Pixels>, scale: f32, window: &mut Window, cx: &mut App) {
	let (traversed, upcoming_ink) = {
		let bar = &cx.look().tokens.bar;
		(bar.muted, bar.edge)
	};
	let to = |p: P| origin + point(px((p.0 - layout.origin.0) * scale), px((p.1 - layout.origin.1) * scale));
	let upcoming = |at: usize| status.get(at) == Some(&Status::Upcoming);
	let stroke_w = px((2.0 * scale).clamp(1.25, 2.0));
	let head_scale = layout.head_scale;
	for link in &layout.links {
		let color = if upcoming(link.from) || upcoming(link.to) { upcoming_ink } else { traversed };
		let mut line = PathBuilder::stroke(stroke_w);
		trace(&mut line, link.path.iter().copied(), to);
		if let Ok(line) = line.build() {
			window.paint_path(line, color);
		}
		let (ux, uy) = link.toward;
		let head = |p: P| {
			let (x, y) = ((p.0 - HEAD_MOUTH.0) * head_scale, (p.1 - HEAD_MOUTH.1) * head_scale);
			(link.end.0 + x * ux - y * uy, link.end.1 + x * uy + y * ux)
		};
		let mut shape = PathBuilder::fill();
		trace(&mut shape, ARROW_HEAD.iter().map(|seg| match *seg {
			Seg::Move(p) => Seg::Move(head(p)),
			Seg::Line(p) => Seg::Line(head(p)),
			Seg::Cubic(a, b, c) => Seg::Cubic(head(a), head(b), head(c)),
		}), to);
		shape.close();
		if let Ok(shape) = shape.build() {
			window.paint_path(shape, color);
		}
	}
}

/// Adds `segs`, each point placed by `to`, to `path`.
fn trace(path: &mut PathBuilder, segs: impl Iterator<Item = Seg>, to: impl Fn(P) -> Point<Pixels>) {
	for seg in segs {
		match seg {
			Seg::Move(p) => path.move_to(to(p)),
			Seg::Line(p) => path.line_to(to(p)),
			Seg::Cubic(a, b, c) => path.cubic_bezier_to(to(c), to(a), to(b)),
		}
	}
}
