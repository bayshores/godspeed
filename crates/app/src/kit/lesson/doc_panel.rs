//! Docked Document panel beside a lesson: PDF picker (`kit::choice::select`) when multiple PDFs
//! exist, page counter (`Page X of Y`), rendered PDF page stack with open-problem highlight boxes,
//! hosted in `kit::pane::resizable_pane` and persisted under `view_state["lesson-dock"]`.

use std::rc::Rc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Hsla, ImageSource, ScrollEvent, ScrollHandle, TestSupportExt as _, Window, div, img, px, relative};

use crate::derive::lesson_dock::{DOCK_MIN_W, DOCK_WIDTH_KEY, LessonDocument, PageBox, ProblemPlace, dock_first_width, dock_max_width, dock_width, document_choices, page_aspects, page_at};
use crate::frame::Frame;
use crate::kit::choice::{ChoiceOption, SelectSpec, select_on_page};
use crate::kit::glass;
use crate::kit::keys;
use crate::kit::lesson::figure_image::inked_image;
use crate::kit::pane::{PaneBounds, PaneEdge, PaneSpec, resizable_pane};
use crate::kit::scroll_edges::{EndRoom, with_edge_fades_past};
use crate::kit::words::{Role, Words};
use crate::kit::{reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::pages::lesson::LessonPage;

/// The pages' room at their left and the gap between pages, which the page count also reads.
const PAGES_LEFT: f32 = 12.;
const PAGES_GAP: f32 = 12.;

/// Inputs needed to render the docked Document panel.
pub(crate) struct DocPanelView<'a> {
	pub(crate) frame: &'a Entity<Frame>,
	pub(crate) page: &'a Entity<LessonPage>,
	pub(crate) accent: Hsla,
	pub(crate) saved_width: Option<f32>,
	pub(crate) window_w: f32,
}

/// Renders the docked Document panel inside `kit::pane::resizable_pane`.
pub(crate) fn doc_panel(view: DocPanelView<'_>, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let (docs, shown, doc_page, printed, (scroll, glide), place, (cached_pages, failed_pages)) = {
		let state = view.page.read(cx);
		let shown = state.panels.shown_doc()?.clone();
		(
			state.panels.documents.clone(),
			shown,
			state.panels.doc_page,
			state.printed,
			(state.panels.doc_scroll.clone(), state.panels.doc_glide.clone()),
			state.open_problem_place(),
			(state.panels.doc_pages.clone(), state.panels.failed_doc_pages.clone()),
		)
	};
	glide.drive(&scroll, window, cx);
	let pdfs: Vec<LessonDocument> = document_choices(&docs).into_iter().cloned().collect();
	let max_w = dock_max_width(view.window_w);
	let initial = dock_first_width(view.window_w);
	let width = dock_width(view.saved_width.unwrap_or(initial), view.window_w);
	let bounds = PaneBounds { initial, min: DOCK_MIN_W, max: max_w };

	let header = doc_header(view.page, &pdfs, &shown, doc_page, window, cx);
	let body = doc_body(DocBody { page: view.page, shown: &shown, printed, scroll: &scroll, place: place.as_ref(), cached: &cached_pages, failed: &failed_pages, accent: view.accent }, cx);
	let tokens = &cx.look().tokens;
	let inner = v_flex()
		.id(reg_fills("lesson:doc-panel", "docked document panel fills the lesson height"))
		.size_full()
		.min_h_0()
		.relative()
		.rounded(tokens.radius.raised)
		.overflow_hidden()
		.child(glass::backdrop(tokens.glass.panel))
		.child(header)
		.child(body)
		.test_support();
	Some(resizable_pane(PaneSpec { page: "doc-panel", thing: "resize".into(), width, bounds }, inner, dock_edge(view.frame, view.page, width), window, cx))
}

/// What the dock's edge does: a width is saved as it is dragged or keyed to, a double-click saves
/// the first width at once and glides there from the `width` drawn, and a drag ends a glide where
/// it is drawn.
fn dock_edge(frame: &Entity<Frame>, page: &Entity<LessonPage>, width: f32) -> PaneEdge {
	let save = |frame: &Entity<Frame>, next: f32, cx: &mut App| frame.update(cx, |frame, cx| frame.set_pane_width(DOCK_WIDTH_KEY, next, cx));
	let (resize_frame, reset_frame, reset_page, grab_frame, grab_page) = (frame.clone(), frame.clone(), page.clone(), frame.clone(), page.clone());
	PaneEdge {
		resize: Rc::new(move |next, _, cx| save(&resize_frame, next, cx)),
		reset: Rc::new(move |next, _, cx| {
			if next != width {
				save(&reset_frame, next, cx);
				reset_page.update(cx, |page, cx| page.glide_dock(width, next, cx));
			}
		}),
		grab: Rc::new(move |cx| {
			if let Some(shown) = grab_page.update(cx, |page, _| page.stop_dock_glide()) {
				save(&grab_frame, shown, cx);
			}
		}),
	}
}

fn doc_header(page: &Entity<LessonPage>, pdfs: &[LessonDocument], shown: &LessonDocument, doc_page: usize, window: &mut Window, cx: &mut App) -> AnyElement {
	let count = shown.pages.map(|total| format!("Page {} of {total}", doc_page.clamp(1, total.max(1))));
	let left: AnyElement = if pdfs.len() > 1 {
		let picked = pdfs.iter().position(|d| d.id == shown.id);
		let ids: Vec<_> = pdfs.iter().map(|d| d.id.clone()).collect();
		let options: Vec<ChoiceOption> = pdfs.iter().map(|d| ChoiceOption { id: format!("doc-{}", d.id).into(), label: d.name.clone() }).collect();
		let pick_page = page.clone();
		let picker = select_on_page(
			SelectSpec { id: "lesson-doc-pick".into(), page: "doc-panel", thing: "pick".into(), placeholder: "Document".into(), options, picked },
			Rc::new(move |idx, _, cx| {
				if let Some(id) = ids.get(idx).cloned() {
					pick_page.update(cx, |p, cx| p.pick_document(id, cx));
				}
			}),
			window,
			cx,
		);
		let tokens = &cx.look().tokens;
		h_flex()
			.flex_1()
			.min_w_0()
			.gap(px(8.))
			.items_center()
			.child(div().flex_1().min_w_0().child(picker))
			.children(count.map(|text| Words::new(text, Role::Count, tokens.text.two).named("doc-panel", "page-count")))
			.into_any_element()
	} else {
		let tokens = &cx.look().tokens;
		h_flex()
			.flex_1()
			.min_w_0()
			.gap(px(8.))
			.items_center()
			.child(Words::new(shown.name.clone(), Role::Body, tokens.text.one).named("doc-panel", "name").medium().cut())
			.children(count.map(|text| Words::new(text, Role::Count, tokens.text.two).named("doc-panel", "page-count")))
			.into_any_element()
	};
	let close_page = page.clone();
	let close = keys::close("doc-panel", "close", cx).tip("Close document").aria_label("Close document").on_click(move |_, _, cx| close_page.update(cx, LessonPage::close_dock));
	h_flex().w_full().flex_none().items_center().gap(px(8.)).px(px(12.)).py(px(10.)).child(left).child(close).into_any_element()
}

struct DocBody<'a> {
	page: &'a Entity<LessonPage>,
	shown: &'a LessonDocument,
	printed: bool,
	scroll: &'a ScrollHandle,
	place: Option<&'a ProblemPlace>,
	cached: &'a std::collections::HashMap<(gpui_kit::SharedString, usize), std::sync::Arc<[u8]>>,
	/// The pages that could not be drawn.
	failed: &'a std::collections::HashSet<(gpui_kit::SharedString, usize)>,
	accent: Hsla,
}

/// How far down each page starts, in a column `width` wide.
fn page_tops(aspects: &[f32], width: f32) -> Vec<f32> {
	let mut next = 0.0;
	let mut tops = Vec::with_capacity(aspects.len());
	for aspect in aspects {
		tops.push(next);
		next += width / aspect.clamp(0.4, 2.5) + PAGES_GAP;
	}
	tops
}

fn doc_body(body: DocBody<'_>, cx: &mut App) -> AnyElement {
	let DocBody { page, shown, printed, scroll, place, cached, failed, accent } = body;
	let Some(total) = shown.pages.filter(|&n| n > 0) else {
		let tokens = &cx.look().tokens;
		return div()
			.flex_1()
			.p(px(16.))
			.child(Words::new("Couldn't open this document.", Role::Body, tokens.text.two).named("doc-panel", "empty").wraps())
			.into_any_element();
	};
	let aspect_default = shown.aspect.unwrap_or(0.77).clamp(0.4, 2.5);
	let aspects = page_aspects(total, aspect_default, place, &shown.id);
	let watch_aspects = aspects.clone();
	let active_boxes: Vec<PageBox> = place.filter(|p| p.file_id == shown.id).map(|p| p.boxes.clone()).unwrap_or_default();
	let mut items = Vec::with_capacity(total);
	for (idx, aspect) in aspects.into_iter().enumerate() {
		let page_num = idx + 1;
		let key = (shown.id.clone(), page_num);
		let picture = cached.get(&key).and_then(|bytes| inked_image(bytes, printed, cx));
		let boxes: Vec<&PageBox> = active_boxes.iter().filter(|b| b.page == page_num).collect();
		let tokens = &cx.look().tokens;
		let overlays = boxes.into_iter().map(|b| {
			let x = b.x.clamp(0.0, 1.0);
			let y = b.y.clamp(0.0, 1.0);
			let w = b.w.clamp(0.0, 1.0 - x);
			let h = b.h.clamp(0.0, 1.0 - y);
			div()
				.absolute()
				.left(relative(x))
				.top(relative(y))
				.w(relative(w))
				.h(relative(h))
				.border_2()
				.border_color(accent)
				.rounded(tokens.radius.mark_key)
		});
		let page_el = if let Some(picture) = picture {
			let natural = picture.size(0);
			let page_aspect = if natural.width.0 > 0 && natural.height.0 > 0 {
				(natural.width.0 as f32 / natural.height.0 as f32).clamp(0.4, 2.5)
			} else {
				aspect.clamp(0.4, 2.5)
			};
			div()
				.id(reg(&format!("doc-panel:page-{page_num}")))
				.relative()
				.w_full()
				.flex_none()
				.aspect_ratio(page_aspect)
				.rounded(tokens.radius.row)
				.overflow_hidden()
				.child(img(ImageSource::Render(picture)).size_full())
				.children(overlays)
				.test_support()
				.into_any_element()
		} else {
			let words = if failed.contains(&key) {
				Words::new("Couldn't open this page.", Role::Body, tokens.text.two).named("doc-panel", &format!("page-failed-{page_num}")).wraps()
			} else {
				Words::new(format!("Page {page_num}"), Role::Ui, tokens.text.three).named("doc-panel", &format!("page-label-{page_num}"))
			};
			div()
				.id(reg(&format!("doc-panel:page-{page_num}")))
				.w_full()
				.flex_none()
				// A page still loading keeps its whole room, so the pages below stay where the view was sent.
				.aspect_ratio(aspect.clamp(0.4, 2.5))
				.p(px(16.))
				.relative()
				.child(glass::backdrop(tokens.glass.card))
				.child(words)
				.test_support()
				.into_any_element()
		};
		items.push(page_el);
	}
	let watch_scroll = scroll.clone();
	let watch_page = page.clone();
	let room = EndRoom { top: px(0.), bottom: px(16.) };
	let region = v_flex()
		.id(reg_fills("scroll:doc-panel:pages", "a page still loading keeps its whole room"))
		.w_full()
		.flex_1()
		.min_h_0()
		.gap(px(PAGES_GAP))
		.pl(px(PAGES_LEFT))
		.pb(room.bottom)
		.overflow_y_scroll()
		.track_scroll(scroll)
		.on_scroll(move |_: &ScrollEvent, _, cx| {
			let bounds = watch_scroll.bounds();
			let tops = page_tops(&watch_aspects, (f32::from(bounds.size.width) - PAGES_LEFT).max(120.0));
			let current = page_at(&tops, (-f32::from(watch_scroll.offset().y)).max(0.0), f32::from(bounds.size.height));
			watch_page.update(cx, |p, cx| p.set_doc_page(current, cx));
		})
		.children(items)
		.test_support();
	with_edge_fades_past(region, scroll, cx.look().tokens.surface.raised, room).flex_1().into_any_element()
}
