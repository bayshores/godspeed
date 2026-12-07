//! Inline Cheat Sheet view inside Space's middle sheet:
//! - Header row: serif title left; `< Version N of M >` stepper, `Print` plate,
//!   `Show in <Finder>` plate, and `×` close plate right.
//! - Scrollable body reusing `CheatSheetPage`: rendered page image(s) with `Front` / `Back`
//!   captions, zoom bar (`- 46% + Fit`) + mono format line in spot ink, latest agent reply in
//!   serif (`TeacherText`), working/approvals/error states, and collapsible `> This sheet's rules N`.
//! - Pinned foot composer: `"A question or a change"`, `+` attach, `Point at the sheet` plate left,
//!   model picker plate + Pick A `Ask <teacher>` right.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::base::ElementExt as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Bounds, Entity, ImageSource, MouseButton, MouseDownEvent, Pixels, ScrollHandle, SharedString, TestSupportExt as _, Window, div, img, px, relative, rgb};

use super::inline_sheet_foot::{empty_sheet_prompt, latest_agent_reply, live_status_blocks, pinned_composer, pointing_banner, rules_disclosure};
use crate::derive::cheat_sheet::{SheetRegion, page_caption, paper_label};
use crate::derive::sheet_canvas::PX_PER_PT;
use crate::frame::Frame;
use crate::kit::files_tab::model::file_browser_name;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::lesson::figure_image::inked_image;
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::magnifier::zoom_label;
use crate::pages::ask::AskModel;
use crate::pages::cheat_sheet::{CheatSheetModel, CheatSheetPage};
use crate::records::Read;
use crate::records::cheat_sheet::{SheetStudioView, SheetVersionRecord};

pub(crate) const PAGE: &str = "ow-sheet";
const PAGE_GAP: f32 = 16.;

/// Inputs for rendering a cheat sheet inline inside Space's middle sheet.
pub(crate) struct InlineSheetSpec<'a> {
	pub(crate) title: &'a SharedString,
	pub(crate) space_color: usize,
	pub(crate) model: &'a CheatSheetModel,
	pub(crate) ask_model: &'a AskModel,
	pub(crate) frame: &'a Entity<Frame>,
	pub(crate) scroll: &'a ScrollHandle,
	pub(crate) fill_height: bool,
	pub(crate) inner_w: f32,
}

/// Renders the inline cheat sheet view's interior (header, scrollable body, pinned foot composer).
pub(crate) fn inline_sheet_contents(spec: InlineSheetSpec<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	let ready = spec.model.view.ready();
	let active_ver = ready.and_then(|v| spec.model.viewing_version.and_then(|n| v.version(n)).or_else(|| v.current()));
	let version_info = ready.and_then(|v| {
		let cur = active_ver?;
		let pos = v.versions.iter().position(|x| x.n == cur.n).map(|i| i + 1).unwrap_or(v.versions.len());
		Some((pos, v.versions.len()))
	});
	let can_export = active_ver.is_some();
	let printing = spec.model.page.read(cx).printing;

	let header = sheet_header(spec.title, version_info, can_export, printing, &spec.model.page, spec.frame, cx);
	let body_el = match &spec.model.view {
		Read::Waiting { .. } => {
			let tokens = &cx.look().tokens;
			div()
				.w_full()
				.py(px(48.))
				.flex()
				.justify_center()
				.child(Words::new("Loading cheat sheet...", Role::Ui, tokens.text.two).named(PAGE, "loading"))
				.into_any_element()
		}
		Read::Failed(why) => {
			let retry_page = spec.model.page.clone();
			let tokens = &cx.look().tokens;
			let retry = Key::new(ctl(PAGE, "load-retry"), KeyKind::OnRaised)
				.h(tokens.size.bar_key)
				.px(px(12.))
				.child(Words::new("Try again", Role::Key, tokens.text.one).named(PAGE, "load-retry"))
				.on_click(move |_, _, cx| retry_page.update(cx, |p, cx| p.reload(cx)));
			v_flex()
				.w_full()
				.p(px(20.))
				.gap(px(10.))
				.rounded(tokens.radius.raised)
				.bg(tokens.surface.page)
				.child(Words::new("Couldn't load this cheat sheet.", Role::Body, tokens.status.wrong).named(PAGE, "load-failed").wraps())
				.child(Words::new(why.clone(), Role::Ui, tokens.text.two).named(PAGE, "load-failed-detail").wraps())
				.child(h_flex().child(retry))
				.into_any_element()
		}
		Read::Ready(view) => ready_body(&spec, view, active_ver, window, cx),
	};

	let foot = ready.map(|view| pinned_composer(&spec, view, active_ver.is_some(), window, cx));

	let scroll_body: AnyElement = if spec.fill_height {
		div()
			.id(reg("scroll:ow-sheet-body"))
			.flex_1()
			.min_h_0()
			.w_full()
			.overflow_y_scroll()
			.track_scroll(spec.scroll)
			.px(px(28.))
			.py(px(12.))
			.child(body_el)
			.test_support()
			.into_any_element()
	} else {
		div().w_full().px(px(28.)).py(px(12.)).child(body_el).into_any_element()
	};

	let col = v_flex()
		.id(reg("ow-sheet:view"))
		.w_full()
		.min_w_0()
		.child(header)
		.child(scroll_body)
		.children(foot)
		.test_support();

	if spec.fill_height {
		col.size_full().min_h_0().into_any_element()
	} else {
		col.into_any_element()
	}
}

fn sheet_header(
	title: &SharedString,
	version_info: Option<(usize, usize)>,
	can_export: bool,
	printing: bool,
	page: &Entity<CheatSheetPage>,
	frame: &Entity<Frame>,
	cx: &App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let key_h = tokens.size.bar_key;

	let stepper = version_info.map(|(cur, total)| {
		let p_prev = page.clone();
		let p_next = page.clone();
		let prev = Key::new(ctl(PAGE, "ver-prev"), KeyKind::OnRaised)
			.size(key_h)
			.justify_center()
			.disabled(cur <= 1)
			.tip("Previous version")
			.child(PixelIcon::new(PixelGlyph::Chevron).rotate(180).size(px(12.)).color(tokens.text.one))
			.on_click(move |_, _, cx| p_prev.update(cx, |p, cx| p.step_version(-1, cx)));
		let next = Key::new(ctl(PAGE, "ver-next"), KeyKind::OnRaised)
			.size(key_h)
			.justify_center()
			.disabled(cur >= total)
			.tip("Next version")
			.child(PixelIcon::new(PixelGlyph::Chevron).size(px(12.)).color(tokens.text.one))
			.on_click(move |_, _, cx| p_next.update(cx, |p, cx| p.step_version(1, cx)));
		h_flex()
			.flex_none()
			.items_center()
			.gap(px(8.))
			.child(prev)
			.child(Words::new(format!("Version {cur} of {total}"), Role::Count, tokens.text.three).named(PAGE, "ver-count"))
			.child(next)
	});

	let p_print = page.clone();
	let print_btn = Key::new(ctl(PAGE, "print"), KeyKind::OnRaised)
		.h(key_h)
		.px(px(12.))
		.disabled(!can_export || printing)
		.child(Words::new(if printing { "Printing..." } else { "Print" }, Role::Key, tokens.text.one).named(PAGE, "print"))
		.on_click(move |_, window, cx| p_print.update(cx, |p, cx| p.print_current(window, cx)));

	let p_show = page.clone();
	let show_btn = Key::new(ctl(PAGE, "show-in-finder"), KeyKind::OnRaised)
		.h(key_h)
		.px(px(12.))
		.disabled(!can_export)
		.child(Words::new(format!("Show in {}", file_browser_name()), Role::Key, tokens.text.one).named(PAGE, "show-in-finder"))
		.on_click(move |_, _, cx| p_show.update(cx, |p, cx| p.reveal_current(cx)));

	let close_frame = frame.clone();
	let close_btn = Key::new(ctl(PAGE, "close"), KeyKind::OnRaised)
		.size(key_h)
		.justify_center()
		.tip("Close")
		.child(PixelIcon::new(PixelGlyph::Close).size(px(12.)).color(tokens.text.one))
		.on_click(move |_, _, cx| close_frame.update(cx, Frame::close_space_inline));

	h_flex()
		.id(reg("ow-sheet:header"))
		.w_full()
		.flex_none()
		.flex_wrap()
		.items_center()
		.justify_between()
		.gap(px(12.))
		.px(px(28.))
		.pt(px(22.))
		.pb(px(10.))
		.child(div().flex_1().min_w(px(160.)).child(Words::new(title.clone(), Role::Title, tokens.text.one).named(PAGE, "title").wraps()))
		.child(
			h_flex()
				.flex_none()
				.flex_wrap()
				.items_center()
				.gap(px(8.))
				.children(stepper)
				.child(print_btn)
				.child(show_btn)
				.child(close_btn),
		)
		.test_support()
		.into_any_element()
}

fn ready_body(
	spec: &InlineSheetSpec<'_>,
	view: &SheetStudioView,
	active_ver: Option<&SheetVersionRecord>,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let spot = tokens.spaces[spec.space_color % tokens.spaces.len()].spot;

	let mut sections: Vec<AnyElement> = Vec::new();

	if spec.model.pointing {
		sections.push(pointing_banner(spec.model, cx));
	}

	if let Some(version) = active_ver {
		let base_fit = fit_scale_for(version, spec.inner_w);
		let zoom = spec.model.inline_zoom.unwrap_or(base_fit);
		sections.push(pages_row(spec.model, view, version, (zoom, spec.inner_w), spec.space_color, cx));
		sections.push(zoom_and_format_bar(spec.model, version, zoom, base_fit, spot, cx));
	} else {
		sections.push(empty_sheet_prompt(spec.model, view, cx));
	}

	// Live working banner / approvals / failure card.
	sections.extend(live_status_blocks(spec.model, view, window, cx));

	// Latest agent reply in serif (plus prompt line if no replies yet).
	if let Some(reply) = latest_agent_reply(spec.model, view, cx) {
		sections.push(reply);
	}

	// Collapsible `> This sheet's rules N`.
	if !view.rules.is_empty() {
		sections.push(rules_disclosure(spec.model, &view.rules, window, cx));
	}

	v_flex().w_full().gap(px(16.)).children(sections).into_any_element()
}

/// Computes the fit zoom scale for a sheet version so 1 or 2 pages fit comfortably inside `inner_w`.
fn fit_scale_for(version: &SheetVersionRecord, inner_w: f32) -> f32 {
	let page_w_px = version.pages.first().map_or(612. * PX_PER_PT, |p| p.width_pt * PX_PER_PT);
	let cols = version.pages.len().clamp(1, 2) as f32;
	let gap = if cols > 1. { PAGE_GAP } else { 0. };
	let target_w = inner_w.clamp(280., 640.);
	((target_w - gap) / (cols * page_w_px)).clamp(0.25, 1.0)
}

fn pages_row(
	model: &CheatSheetModel,
	view: &SheetStudioView,
	version: &SheetVersionRecord,
	(zoom, inner_w): (f32, f32),
	space_color: usize,
	cx: &mut App,
) -> AnyElement {
	let mut total_w = 0.0_f32;
	let page_els: Vec<AnyElement> = version
		.pages
		.iter()
		.enumerate()
		.map(|(idx, sz)| {
			let page_num = idx + 1;
			let w_px = (sz.width_pt * PX_PER_PT * zoom).clamp(160., 760.);
			let h_px = (sz.height_pt * PX_PER_PT * zoom).clamp(200., 980.);
			if idx > 0 {
				total_w += PAGE_GAP;
			}
			total_w += w_px;
			let caption = page_caption(idx, version.pages.len());
			page_tile(model, view, version.n, page_num, (w_px, h_px), caption, space_color, cx)
		})
		.collect();

	let fits = total_w <= inner_w + 1.;
	let row = h_flex()
		.items_start()
		.gap(px(PAGE_GAP))
		.when(fits, |r| r.w_full().justify_center())
		.when(!fits, |r| r.justify_start())
		.children(page_els);

	div()
		.id(reg("ow-sheet:pages"))
		.w_full()
		.overflow_x_scroll()
		.child(row)
		.test_support()
		.into_any_element()
}

#[expect(clippy::too_many_arguments, reason = "renders one cheat sheet page image with caption and optional pointing highlight")]
fn page_tile(
	model: &CheatSheetModel,
	_view: &SheetStudioView,
	n: usize,
	page_num: usize,
	(w_px, h_px): (f32, f32),
	caption: SharedString,
	space_color: usize,
	cx: &mut App,
) -> AnyElement {
	let rendered = model.pages_png.get(&(n, page_num)).and_then(|bytes| inked_image(bytes, true, cx));
	let tokens = &cx.look().tokens;
	let accent = tokens.spaces[space_color % tokens.spaces.len()].fill;
	let body: AnyElement = match rendered {
		Some(picture) => img(ImageSource::Render(picture)).size_full().into_any_element(),
		None => match model.page_errors.get(&(n, page_num)) {
			Some(err) => {
				let retry_page = model.page.clone();
				let retry = Key::new(ctl(PAGE, &format!("page-retry-{n}-{page_num}")), KeyKind::Plain)
					.h(tokens.size.bar_key)
					.px(px(10.))
					.child(Words::new("Retry", Role::Key, tokens.text.one).named(PAGE, &format!("page-retry-{n}-{page_num}")))
					.on_click(move |_, _, cx| retry_page.update(cx, |p, cx| p.retry_page_render(n, page_num, cx)));
				v_flex()
					.size_full()
					.p(px(16.))
					.gap(px(8.))
					.items_center()
					.justify_center()
					.child(Words::new(format!("Couldn't render {caption}: {err}"), Role::Ui, tokens.status.wrong).named(PAGE, &format!("page-err-{n}-{page_num}")).wraps())
					.child(retry)
					.into_any_element()
			}
			None => div()
				.size_full()
				.flex()
				.items_center()
				.justify_center()
				.child(Words::new(format!("Rendering {caption}..."), Role::Ui, tokens.text.three).named(PAGE, &format!("page-wait-{n}-{page_num}")))
				.into_any_element(),
		},
	};

	let pointed = model.pointed.as_ref().filter(|p| p.region.n == n && p.region.page == page_num).map(|p| {
		div()
			.id(reg("ow-sheet:region-box"))
			.absolute()
			.left(relative(p.region.x))
			.top(relative(p.region.y))
			.w(relative(p.region.w))
			.h(relative(p.region.h))
			.bg(accent.opacity(0.24))
			.border_2()
			.border_color(accent)
			.test_support()
	});

	let bounds_cell = Rc::new(Cell::new(Bounds::<Pixels>::default()));
	let bounds_read = bounds_cell.clone();
	let point_page = model.page.clone();
	let pointing = model.pointing;

	let mut paper = div()
		.id(reg(&format!("ow-sheet:page-{n}-{page_num}")))
		.relative()
		.flex_none()
		.w(px(w_px))
		.h(px(h_px))
		.rounded(px(4.))
		.bg(rgb(0xffffff))
		.overflow_hidden()
		.on_prepaint(move |b, _, _| bounds_cell.set(b))
		.child(body)
		.children(pointed)
		.test_support();

	if pointing {
		paper = paper.cursor_crosshair().on_mouse_down(MouseButton::Left, move |event: &MouseDownEvent, window, cx| {
			let b = bounds_read.get();
			let bw = f32::from(b.size.width).max(1.);
			let bh = f32::from(b.size.height).max(1.);
			let rel_x = ((f32::from(event.position.x - b.origin.x)) / bw).clamp(0., 1.);
			let rel_y = ((f32::from(event.position.y - b.origin.y)) / bh).clamp(0., 1.);
			let box_w = 0.44_f32;
			let box_h = 0.22_f32;
			let x = (rel_x - box_w * 0.5).clamp(0., 1. - box_w);
			let y = (rel_y - box_h * 0.5).clamp(0., 1. - box_h);
			let region = SheetRegion { n, page: page_num, x, y, w: box_w, h: box_h };
			point_page.update(cx, |p, cx| p.point_normalized_region(region, window, cx));
		});
	}

	v_flex()
		.flex_none()
		.items_start()
		.gap(px(6.))
		.child(paper)
		.child(Words::new(caption, Role::Count, tokens.text.three).named(PAGE, &format!("cap-{n}-{page_num}")))
		.into_any_element()
}

fn zoom_and_format_bar(
	model: &CheatSheetModel,
	version: &SheetVersionRecord,
	zoom: f32,
	base_fit: f32,
	spot: gpui_kit::Hsla,
	cx: &App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let key_h = tokens.size.bar_key;
	let (p_out, p_in, p_fit) = (model.page.clone(), model.page.clone(), model.page.clone());

	let out_btn = Key::new(ctl(PAGE, "zoom-out"), KeyKind::OnRaised)
		.size(key_h)
		.justify_center()
		.tip("Zoom out")
		.child(PixelIcon::new(PixelGlyph::Minus).color(tokens.text.one))
		.on_click(move |_, _, cx| p_out.update(cx, |p, cx| p.step_inline_zoom(-1, base_fit, cx)));

	let in_btn = Key::new(ctl(PAGE, "zoom-in"), KeyKind::OnRaised)
		.size(key_h)
		.justify_center()
		.tip("Zoom in")
		.child(PixelIcon::new(PixelGlyph::Plus).color(tokens.text.one))
		.on_click(move |_, _, cx| p_in.update(cx, |p, cx| p.step_inline_zoom(1, base_fit, cx)));

	let fit_btn = Key::new(ctl(PAGE, "zoom-fit"), KeyKind::OnRaised)
		.h(key_h)
		.px(px(12.))
		.child(Words::new("Fit", Role::Key, tokens.text.one).named(PAGE, "zoom-fit"))
		.on_click(move |_, _, cx| p_fit.update(cx, |p, cx| p.fit_inline_zoom(cx)));

	let pct = Words::new(zoom_label(zoom), Role::Count, tokens.text.two).named(PAGE, "zoom-pct");
	let paper = paper_label(&version.pages);
	let paper_el = (!paper.is_empty()).then(|| Words::new(paper, Role::Count, spot).named(PAGE, "paper"));

	h_flex()
		.id(reg("ow-sheet:controls"))
		.w_full()
		.flex_wrap()
		.items_center()
		.justify_between()
		.gap(px(12.))
		.child(h_flex().items_center().gap(px(8.)).child(out_btn).child(pct).child(in_btn).child(fit_btn))
		.children(paper_el)
		.test_support()
		.into_any_element()
}
