//! The plan as a map. A branching plan's unfolded row carries it
//! drawn tiny, a box per step in its tone, and a click opens "The plan": every step boxed with its
//! title, the current one lit, the links that reach a step not asked about yet drawn light, in a
//! fitted view a drag pans and a wheel or pinch zooms.

use std::rc::Rc;

use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Bounds, Entity, Font, FontWeight, Global, Hsla, PathBuilder, Pixels, Point, SharedString, TextAlign, Window, canvas, fill, outline, point, px};

use super::plan::{PlanAt, step_tone};
use crate::derive::P;
use crate::derive::plan_map::{ARROW_HEAD, HEAD_MOUTH, HEAD_SCALE, LINE_H, NODE_H, NODE_W_MIN, PlanLayout, Seg, plan_branches, plan_layout};
use crate::kit::dialog::{self, Card, Open};
use crate::kit::keys::{Key, KeyKind};
use crate::kit::pan_zoom::{FitPicture, FitView, fit_view};
use crate::kit::words::{Role, Words, shape_single_line};
use crate::kit::ctl;
use crate::look::ActiveLook as _;
use crate::magnifier::Room;
use crate::pages::lesson::{Enlarged, LessonPage};

/// Room around the diagram, so the outermost boxes' borders are not cut.
const GRAPH_PAD: f32 = 8.;
/// The compact preview's largest size inside the Plan map button, a box's size on it, and its room.
const MAP_W: f32 = 40.;
const MAP_H: f32 = 18.;
const MAP_BOX_W: f32 = 12.;
const MAP_BOX_H: f32 = 4.;
const MAP_PAD: f32 = 2.;
/// The pop-up's view is this tall where the window has room.
const VIEW_H: f32 = 420.;

/// A plan's titles and links, and how dagre laid it out.
type Laid = (Vec<SharedString>, Vec<(usize, usize)>, Rc<PlanLayout>);

/// Laid out plans kept by their titles and links, so dagre runs once per plan and not each frame.
#[derive(Default)]
struct Layouts(Vec<Laid>);

impl Global for Layouts {}

fn layout_of(titles: &[SharedString], links: &[(usize, usize)], cx: &mut App) -> Rc<PlanLayout> {
	let kept = cx.default_global::<Layouts>();
	if let Some((_, _, layout)) = kept.0.iter().find(|(t, l, _)| t == titles && l == links) {
		return layout.clone();
	}
	let names: Vec<&str> = titles.iter().map(SharedString::as_ref).collect();
	let layout = Rc::new(plan_layout(&names, links));
	if kept.0.len() >= 4 {
		kept.0.remove(0);
	}
	kept.0.push((titles.to_vec(), links.to_vec(), layout.clone()));
	layout
}

/// Where a step stands for the pop-up.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Status {
	Visited,
	Current,
	Upcoming,
}

/// The small map that opens the plan, for a plan that branches, each step in its row's tone.
pub(crate) fn mini_map(page: &Entity<LessonPage>, at: PlanAt<'_>, color: Hsla, cx: &mut App) -> Option<AnyElement> {
	if !plan_branches(at.steps.len(), at.links) {
		return None;
	}
	// Blank titles: every box is the same size, so the map reads by its shape.
	let layout = layout_of(&vec![SharedString::default(); at.steps.len()], at.links, cx);
	let (view_w, view_h) = (layout.width + 2. * MAP_PAD, layout.height + 2. * MAP_PAD);
	// Each axis scales on its own, so a tall plan's boxes stretch into short bars like the row's.
	let (w, h) = (MAP_W.min(view_w * MAP_BOX_W / NODE_W_MIN), MAP_H.min(view_h * MAP_BOX_H / NODE_H));
	let (scale, origin) = ((w / view_w, h / view_h), (layout.origin.0 - MAP_PAD, layout.origin.1 - MAP_PAD));
	let tokens = &cx.look().tokens;
	let fills: Vec<Hsla> = (0..at.steps.len()).map(|step| step_tone(at, step, color, tokens)).collect();
	let link_color = tokens.text.two;
	let label_color = tokens.text.one;
	let drawing = canvas(
		|_, _, _| (),
		move |bounds, (), window, _| {
			let to = |p: P| bounds.origin + point(px((p.0 - origin.0) * scale.0), px((p.1 - origin.1) * scale.1));
			for link in &layout.links {
				let mut path = PathBuilder::stroke(px(1.));
				for (i, &p) in link.route.iter().enumerate() {
					if i == 0 { path.move_to(to(p)) } else { path.line_to(to(p)) }
				}
				if let Ok(path) = path.build() {
					window.paint_path(path, link_color);
				}
			}
			for (b, color) in layout.boxes.iter().zip(&fills) {
				let Some(b) = b else { continue };
				window.paint_quad(fill(Bounds::from_corners(to((b.x, b.y)), to((b.x + b.w, b.y + b.h))), *color));
			}
		},
	)
	.flex_none()
	.w(px(w))
	.h(px(h));
	let page = page.clone();
	let key = Key::new(ctl("lesson", "plan-map-open"), KeyKind::Plain)
		.small()
		.gap(px(8.))
		.tip("Open the plan map")
		.child(drawing)
		.child(Words::new("Plan map", Role::Key, label_color).named("lesson", "plan-map-label"))
		.on_click(move |_, window, cx| {
			page.update(cx, |page, cx| page.enlarge(Enlarged::Plan, window, cx));
		});
	Some(key.into_any_element())
}

/// The plan's steps as the pop-up shows them.
pub(crate) struct PlanSteps<'a> {
	pub(crate) titles: &'a [SharedString],
	pub(crate) links: &'a [(usize, usize)],
	pub(crate) visited: &'a [bool],
	pub(crate) current: Option<usize>,
}

/// "The plan" over the lesson.
pub(crate) fn plan_dialog(steps: PlanSteps<'_>, open: &Open, view: &Entity<FitView>, on_close: impl Fn(&mut Window, &mut App) + 'static, window: &mut Window, cx: &mut App) -> AnyElement {
	let card_w = dialog::width(px(1080.), window, cx);
	let muted = cx.look().tokens.bar.muted;
	let shown: AnyElement = if steps.titles.is_empty() {
		Words::new("No plan in this lesson yet.", Role::Ui, muted).named("plan-popup", "empty").into_any_element()
	} else {
		let layout = layout_of(steps.titles, steps.links, cx);
		let status: Vec<Status> = (0..steps.titles.len())
			.map(|at| match (Some(at) == steps.current, steps.visited.get(at).copied().unwrap_or(false)) {
				(true, _) => Status::Current,
				(false, true) => Status::Visited,
				(false, false) => Status::Upcoming,
			})
			.collect();
		let size = Room { w: layout.width + 2. * GRAPH_PAD, h: layout.height + 2. * GRAPH_PAD };
		let height = px(VIEW_H.min(f32::from(window.viewport_size().height) - 260.).max(200.));
		let spec = FitPicture { name: "plan-popup", size, fit_tip: "Fit plan to screen", height, fill: cx.look().tokens.surface.well };
		let drawing = canvas(|_, _, _| (), move |bounds, (), window, cx| paint_plan(&layout, &status, bounds.origin, window, cx)).size_full();
		fit_view(spec, view, drawing.into_any_element(), window, cx)
	};
	let body = v_flex().w_full().gap(px(12.)).child(Words::new("Updates as you answer", Role::Ui, muted).named("plan-popup", "live")).child(shown).into_any_element();
	let card = Card { name: "plan-popup", title: SharedString::from("The plan"), width: card_w, body };
	dialog::draw(open, card, on_close, window, cx)
}

/// Paints the plan with its padded corner at `corner`: the links, then the boxes and their titles.
fn paint_plan(layout: &PlanLayout, status: &[Status], corner: Point<Pixels>, window: &mut Window, cx: &mut App) {
	let (one, two, light, lit, sheet) = {
		let tokens = &cx.look().tokens;
		(tokens.text.one, tokens.text.two, tokens.surface.border, tokens.surface.highlight, tokens.surface.sheet)
	};
	let (reading, small) = (cx.look().tokens.fonts.reading.clone(), cx.look().tokens.type_.small.size);
	let to = |p: P| corner + point(px(p.0 - layout.origin.0 + GRAPH_PAD), px(p.1 - layout.origin.1 + GRAPH_PAD));
	let upcoming = |at: usize| status.get(at) == Some(&Status::Upcoming);
	for link in &layout.links {
		// A link is dark only when both its ends are.
		let color = if upcoming(link.from) || upcoming(link.to) { light } else { two };
		let mut line = PathBuilder::stroke(px(1.));
		trace(&mut line, link.path.iter().copied(), to);
		if let Ok(line) = line.build() {
			window.paint_path(line, color);
		}
		// The head turned along the line's last run, its notch's mouth on the line's end.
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
	for (at, b) in layout.boxes.iter().enumerate() {
		let Some(b) = b else { continue };
		let here = status.get(at).copied().unwrap_or(Status::Upcoming);
		// Half the panel, so a link passing behind a box shows dimmed through it.
		let face = if here == Status::Current { lit } else { sheet.opacity(0.5) };
		let bounds = Bounds::from_corners(to((b.x, b.y)), to((b.x + b.w, b.y + b.h)));
		window.paint_quad(outline(bounds, one, gpui_kit::BorderStyle::Solid).background(face));
		let ink = if here == Status::Upcoming { two } else { one };
		let weight = if here == Status::Current { FontWeight::MEDIUM } else { FontWeight::NORMAL };
		let font = Font { family: reading.clone(), weight, ..Font::default() };
		let top = (b.h - b.lines.len() as f32 * LINE_H) / 2.;
		for (i, words) in b.lines.iter().enumerate() {
			let line = shape_single_line(words, small, font.clone(), ink, window);
			let _ = line.paint(bounds.origin + point(px(0.), px(top + i as f32 * LINE_H)), px(LINE_H), TextAlign::Center, Some(bounds.size.width), window, cx);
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
