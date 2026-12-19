//! The plan as a map. A branching plan offers a compact Plan map control in both its folded bar
//! and its unfolded header; clicking opens "The plan": every step numbered and laid out by dagre
//! with clickable visited nodes that jump straight to their first answer, 2 px connectors, and
//! drag/wheel/pinch/keyboard pan and zoom.

use std::rc::Rc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, FontWeight, Global, Hsla, PathBuilder, Pixels, Point, SharedString, TestSupportExt as _, Window, canvas, div, point, px};

use super::plan::PlanAt;
use crate::derive::P;
use crate::derive::plan_map::{ARROW_HEAD, HEAD_MOUTH, HEAD_SCALE, NodeMetrics, PlanLayout, Seg, StepBox, plan_branches, plan_layout};
use crate::kit::dialog::{self, Card, Open};
use crate::kit::glass;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::pan_zoom::{FitPicture, FitView, fit_view_with_overlay};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::words::{Role, Words, medium_width_of};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::glass::Glass;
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
	let tokens = &cx.look().tokens;
	let page = page.clone();
	let key = Key::new(ctl("lesson", "plan-map-open"), KeyKind::Tile)
		.h(tokens.size.key)
		.px(px(12.))
		.gap(px(6.))
		.child(PixelIcon::new(PixelGlyph::Branch).color(tokens.text.two))
		.child(Words::new("Plan map", Role::Key, tokens.text.one).named("lesson", "plan-map-label"))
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
				let drawing = canvas(|_, _, _| (), move |bounds, (), window, cx| paint_links(&links_layout, &links_status, bounds.origin, window, cx)).size_full();
				let node_titles: Vec<SharedString> = steps.titles.to_vec();
				let node_jumps: Vec<Option<StepJump>> = steps.jumps.to_vec();
				let accent = steps.color;
				fit_view_with_overlay(
					spec,
					view,
					drawing.into_any_element(),
					move |cam, cx| {
						let draw = NodeDraw { layout: &layout, titles: &node_titles, status: &status, jumps: &node_jumps, accent, metrics, cam, on_jump: &on_jump };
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
	let key = Key::new(ctl("plan-popup", &format!("step-{at}")), KeyKind::Bar)
		.fill(bg)
		.corner(tokens.radius.row)
		.size_full()
		.items_start()
		.tip(tip)
		.child(body)
		.on_click(move |_, window, cx| jump_cb(to.clone(), window, cx));
	holder.child(key).into_any_element()
}

/// Paints only the connecting links and arrowheads (2 px strokes, bar-dark edge contrast).
fn paint_links(layout: &PlanLayout, status: &[Status], corner: Point<Pixels>, window: &mut Window, cx: &mut App) {
	let (traversed, upcoming_ink) = {
		let bar = &cx.look().tokens.bar;
		(bar.muted, bar.edge)
	};
	let to = |p: P| corner + point(px(p.0 - layout.origin.0 + GRAPH_PAD), px(p.1 - layout.origin.1 + GRAPH_PAD));
	let upcoming = |at: usize| status.get(at) == Some(&Status::Upcoming);
	for link in &layout.links {
		let color = if upcoming(link.from) || upcoming(link.to) { upcoming_ink } else { traversed };
		let mut line = PathBuilder::stroke(px(2.));
		trace(&mut line, link.path.iter().copied(), to);
		if let Ok(line) = line.build() {
			window.paint_path(line, color);
		}
		let (ux, uy) = link.toward;
		let head = |p: P| {
			let (x, y) = ((p.0 - HEAD_MOUTH.0) * HEAD_SCALE, (p.1 - HEAD_MOUTH.1) * HEAD_SCALE);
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
