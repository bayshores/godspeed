//! Warm-paper PDF page rendering for the right-column `File` viewer: supports `SinglePage`
//! (active page only) and `Continuous` (all page slots culled to the viewport with deterministic
//! heights and lazy loading).

use std::sync::Arc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ImageSource, MouseButton, ScrollHandle, SharedString, TestSupportExt as _, Window, div, img, point, px};

use super::RIGHT_COL_W;
use super::right_file::{FileSnapshot, OnEnlarge, OnPageChange, PAGE, RightFileData};
use crate::kit::cull::{ViewportBand, ViewportSlot, plan_viewport};
use crate::kit::keys::{Key, KeyKind};
use crate::kit::lesson::figure_image::inked_image;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::look::tokens::hex;
use crate::motion::{self, Travel};
use crate::view_state::PdfViewMode;

const PAGE_HEAD_H: f32 = 28.;
const PAGE_GAP: f32 = 10.;
const BODY_PAD_X: f32 = 24.;
const CONTINUOUS_BORDER: f32 = 2.;

#[derive(Default)]
struct PdfNavState {
	file_id: Option<SharedString>,
	page: usize,
	mode: Option<PdfViewMode>,
}

fn page_content_width(body_scroll: &ScrollHandle) -> f32 {
	let measured = f32::from(body_scroll.bounds().size.width);
	let outer = if measured > BODY_PAD_X * 2. { measured } else { RIGHT_COL_W };
	(outer - BODY_PAD_X).max(160.)
}

fn sync_pdf_scroll(file: &RightFileData<'_>, cur: usize, card_h: f32, stride: f32, window: &mut Window, cx: &mut App) {
	let nav_state = window.use_keyed_state("ow-file:pdf-nav", cx, |_, _| PdfNavState::default());
	let (nav_changed, file_or_mode_changed) = {
		let prev = nav_state.read(cx);
		let fm = prev.file_id.as_ref() != Some(&file.file_id) || prev.mode != Some(file.view_mode);
		(fm || prev.page != cur, fm)
	};
	if !nav_changed {
		return;
	}
	nav_state.update(cx, |state, _| {
		state.file_id = Some(file.file_id.clone());
		state.page = cur;
		state.mode = Some(file.view_mode);
	});
	match file.view_mode {
		PdfViewMode::SinglePage => file.body_scroll.set_offset(point(px(0.), px(0.))),
		PdfViewMode::Continuous => {
			let target_y = ((cur - 1) as f32) * stride;
			let already_in_view = !file_or_mode_changed
				&& ViewportBand::from_scroll(file.body_scroll, 0.).is_some_and(|view| {
					let visible_top = target_y.max(view.top);
					let visible_bottom = (target_y + card_h).min(view.bottom);
					(visible_bottom - visible_top) >= card_h * 0.5
				});
			if !already_in_view {
				file.body_scroll.set_offset(point(px(0.), px(-target_y)));
			}
		}
	}
}

pub(super) fn pdf_pages_stack(
	file: &RightFileData<'_>,
	snap: &FileSnapshot,
	(name, page_count, aspect): (&str, usize, f32),
	space_color: Option<usize>,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let total = page_count.max(1);
	let cur = file.page.clamp(1, total);
	let clamped_aspect = aspect.clamp(0.4, 2.5);
	let content_w = page_content_width(file.body_scroll);
	let page_body_h = (content_w / clamped_aspect).max(80.);
	let card_h = PAGE_HEAD_H + page_body_h + CONTINUOUS_BORDER * 2.;
	let stride = card_h + PAGE_GAP;
	let is_slides = aspect > 1.05;

	sync_pdf_scroll(file, cur, card_h, stride, window, cx);

	if file.view_mode == PdfViewMode::SinglePage {
		let bytes = snap.pdf_pages.iter().find(|(p, _)| *p == cur).map(|(_, b)| b);
		let err = snap.pdf_error.as_deref();
		let tethered = file.hovered_citation_page == Some(cur);
		let card = warm_paper_page_card(
			(name, cur, is_slides, clamped_aspect, None),
			(bytes, err, true, tethered),
			space_color,
			(&file.on_page, file.on_enlarge.as_ref()),
			window,
			cx,
		);
		return v_flex().id(reg("ow-file:pdf")).w_full().child(card).test_support().into_any_element();
	}

	let target_y = ((cur - 1) as f32) * stride;
	let band = ViewportBand::from_scroll(file.body_scroll, stride)
		.unwrap_or(ViewportBand { top: (target_y - stride).max(0.), bottom: target_y + stride * 2. });
	let slots = plan_viewport(total, 0., band, |idx| {
		let page_num = idx + 1;
		let h = if page_num < total { stride } else { card_h };
		let pinned = page_num == cur || file.hovered_citation_page == Some(page_num);
		(h, pinned)
	});

	let visible_pages: Vec<usize> = slots
		.iter()
		.filter_map(|slot| match *slot {
			ViewportSlot::Item(idx) => Some(idx + 1),
			ViewportSlot::Gap(_) => None,
		})
		.collect();
	if file.files_page.read(cx).needs_pdf_pages(&file.file_id, &visible_pages) {
		let files_page = file.files_page.clone();
		let file_id = file.file_id.clone();
		cx.defer(move |cx| {
			files_page.update(cx, |p, cx| p.ensure_pdf_pages(file_id, &visible_pages, cx));
		});
	}

	let children: Vec<AnyElement> = slots
		.into_iter()
		.map(|slot| match slot {
			ViewportSlot::Gap(h) => div().w_full().flex_none().h(px(h)).into_any_element(),
			ViewportSlot::Item(idx) => {
				let page_num = idx + 1;
				let bytes = snap.pdf_pages.iter().find(|(p, _)| *p == page_num).map(|(_, b)| b);
				let err = (page_num == cur).then_some(snap.pdf_error.as_deref()).flatten();
				let tethered = file.hovered_citation_page == Some(page_num);
				let card = warm_paper_page_card(
					(name, page_num, is_slides, clamped_aspect, Some(page_body_h)),
					(bytes, err, page_num == cur, tethered),
					space_color,
					(&file.on_page, file.on_enlarge.as_ref()),
					window,
					cx,
				);
				if page_num < total {
					div().w_full().flex_none().pb(px(PAGE_GAP)).child(card).into_any_element()
				} else {
					div().w_full().flex_none().child(card).into_any_element()
				}
			}
		})
		.collect();

	v_flex().id(reg("ow-file:pdf")).w_full().children(children).test_support().into_any_element()
}

fn warm_paper_page_card(
	(name, page_num, is_slides, aspect, fixed_body_h): (&str, usize, bool, f32, Option<f32>),
	(bytes, pdf_error, is_current, tethered): (Option<&Arc<[u8]>>, Option<&str>, bool, bool),
	space_color: Option<usize>,
	(on_page, on_enlarge): (&OnPageChange, Option<&OnEnlarge>),
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let hover_mv = cx.look().moves.hover.enter;
	let show_selected = fixed_body_h.is_some() && is_current;
	let (tether_t, selected_t) = window.with_element_namespace(format!("ow-file-tether:{page_num}"), |window| {
		(
			motion::to("tether", if tethered { 1. } else { 0. }, hover_mv, Travel::Tone, window, cx),
			motion::to("selected", if show_selected { 1. } else { 0. }, hover_mv, Travel::Tone, window, cx),
		)
	});
	let picture = bytes.and_then(|raw| inked_image(raw, true, cx));
	let tokens = &cx.look().tokens;
	let (paper_bg, strip_bg, paper_ink, paper_muted) = (hex(0xe8e4da), hex(0xdcd7cb), hex(0x1e1d1a), hex(0x4c4a43));
	let accent = space_color.map_or(tokens.surface.highlight, |i| tokens.spaces[i % tokens.spaces.len()].fill);
	let head_bg = strip_bg.blend(accent.opacity((0.32 * tether_t).max(0.18 * selected_t)));
	let label = if is_slides { format!("Slide {page_num}") } else { format!("Page {page_num}") };
	let radius = tokens.radius.row;

	let head_bar = h_flex()
		.id(reg(&format!("ow-file:page-head-{page_num}")))
		.w_full()
		.h(px(PAGE_HEAD_H))
		.px(px(10.))
		.rounded_t(radius)
		.bg(head_bg)
		.items_center()
		.justify_between()
		.child(Words::new(label, Role::Count, paper_ink).named(PAGE, &format!("page-label-{page_num}")))
		.test_support();

	let body = pdf_page_body((name, page_num, aspect, fixed_body_h), (picture, pdf_error, paper_muted), on_enlarge, cx);

	let card = v_flex()
		.w_full()
		.rounded(radius)
		.bg(paper_bg)
		.overflow_hidden()
		.when(fixed_body_h.is_some(), |el| el.border_2().border_color(accent.opacity(0.75 * selected_t)))
		.child(head_bar)
		.child(body);

	if !is_current {
		let pick = on_page.clone();
		Key::new(ctl(PAGE, &format!("jump-page-{page_num}")), KeyKind::Row)
			.w_full()
			.p(px(0.))
			.corner(radius)
			.aria_label(format!("Open page {page_num}"))
			.child(card)
			.on_click(move |_, window, cx| pick(page_num, window, cx))
			.into_any_element()
	} else {
		card.into_any_element()
	}
}

fn pdf_page_body(
	(name, page_num, aspect, fixed_body_h): (&str, usize, f32, Option<f32>),
	(picture, pdf_error, paper_muted): (Option<Arc<gpui_kit::RenderImage>>, Option<&str>, gpui_kit::Hsla),
	on_enlarge: Option<&OnEnlarge>,
	cx: &App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let radius = tokens.radius.row;
	if let Some(picture) = picture {
		let natural = picture.size(0);
		let page_aspect = if natural.width.0 > 0 && natural.height.0 > 0 {
			(natural.width.0 as f32 / natural.height.0 as f32).clamp(0.4, 2.5)
		} else {
			aspect
		};
		let frame = div().id(reg(&format!("ow-file:pdf-page-{page_num}"))).w_full().overflow_hidden().rounded_b(radius);
		let sized = match fixed_body_h {
			Some(h) => frame.h(px(h)),
			None => frame.aspect_ratio(page_aspect),
		};
		let sized = match on_enlarge {
			Some(cb) => {
				let enlarge = cb.clone();
				sized.on_mouse_down(MouseButton::Left, move |event, window, cx| {
					if event.click_count == 2 {
						cx.stop_propagation();
						enlarge(Some(page_num), window, cx);
					}
				})
			}
			None => sized,
		};
		return sized.child(img(ImageSource::Render(picture)).size_full().rounded_b(radius)).test_support().into_any_element();
	}
	if let Some(err) = pdf_error {
		let box_el = div().w_full().p(px(14.)).child(Words::new(err.to_owned(), Role::Ui, tokens.error_ink()).named(PAGE, "pdf-error").wraps());
		return match fixed_body_h {
			Some(h) => box_el
				.id(reg_fills(&format!("ow-file:pdf-slot-{page_num}"), "holds the PDF page's height while it renders"))
				.h(px(h))
				.test_support()
				.into_any_element(),
			None => box_el.into_any_element(),
		};
	}
	let wait_words = Words::new(format!("{name}, page {page_num}"), Role::Ui, paper_muted)
		.named(PAGE, &format!("pdf-wait-{page_num}"))
		.wraps();
	match fixed_body_h {
		Some(h) => div()
			.id(reg_fills(&format!("ow-file:pdf-slot-{page_num}"), "holds the PDF page's height while it renders"))
			.w_full()
			.h(px(h))
			.px(px(14.))
			.flex()
			.items_center()
			.justify_center()
			.child(wait_words)
			.test_support()
			.into_any_element(),
		None => div().w_full().px(px(14.)).py(px(20.)).flex().justify_center().child(wait_words).into_any_element(),
	}
}
