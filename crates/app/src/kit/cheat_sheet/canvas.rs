//! Native PDF canvas for Cheat Sheet Studio: version switcher pills (newest first), crisp
//! `RenderImage` PDF pages rendered via `gs_services`, click/drag region pointing with live
//! highlight overlay, zoom toolbar (`−`, `100%`, `+`, `Fit`, `Point at the sheet`, paper size),
//! and the empty-sheet / `OlderSheet` studio canvas.

use gpui_kit::assets::IconName;
use gpui_kit::base::{ElementExt as _, Selectable as _};
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
	AnyElement, App, ImageSource, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, SharedString, TestSupportExt as _, div, img, px, relative, rgb,
};

use super::PAGE;
use crate::derive::cheat_sheet::{SheetPageSize, empty_chat_line, page_caption, paper_label, version_label};
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::lesson::figure::inked_image;
use crate::kit::scroll_edges::with_edge_fades;
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::magnifier::zoom_label;
use crate::pages::cheat_sheet::{ActiveDrag, CheatSheetModel, CheatSheetPage};
use crate::records::cheat_sheet::{SheetStudioView, SheetVersionRecord};

/// Maximum single-page base width at 100% zoom before the zoom factor scales it.
const BASE_PAGE_W: f32 = 540.0;

/// Draws the populated PDF canvas (version switcher, pointing banner, scrollable PDF pages, toolbar).
pub(crate) fn sheet_canvas(model: &CheatSheetModel, view: &SheetStudioView, canvas_w: f32, cx: &mut App) -> AnyElement {
	let Some(active) = model.shown_version.and_then(|n| view.version(n)).or_else(|| view.current()) else {
		return div().into_any_element();
	};
	let newest_n = view.current().map(|v| v.n);
	let versions_bar = version_switcher(model, view, active.n, newest_n, cx);
	let point_bar = model.pointing.then(|| pointing_banner(model, cx));
	let pages = page_artboards(model, active, canvas_w, cx);
	let toolbar = canvas_toolbar(model, active, cx);
	let tokens = &cx.look().tokens;
	v_flex()
		.id(reg_fills("cheat-sheet:canvas", "pdf canvas fills its studio column"))
		.flex_1()
		.h_full()
		.min_w_0()
		.min_h_0()
		.rounded(tokens.radius.raised)
		.bg(tokens.surface.page)
		.border_1()
		.border_color(tokens.surface.border)
		.overflow_hidden()
		.child(versions_bar)
		.children(point_bar)
		.child(pages)
		.child(toolbar)
		.test_support()
		.into_any_element()
}

fn version_switcher(model: &CheatSheetModel, view: &SheetStudioView, active_n: usize, newest_n: Option<usize>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let newest = view.current();
	let active = view.version(active_n).or(newest);
	let caption = active.map(|v| version_label(&v.prompt, &v.at, v.from_folder, Some(v.n) == newest_n)).unwrap_or_default();

	if view.versions.len() <= 1 {
		return h_flex()
			.id(reg("cheat-sheet:versions"))
			.w_full()
			.flex_none()
			.px(px(16.))
			.pt(px(12.))
			.pb(px(8.))
			.child(Words::new(caption, Role::Ui, tokens.text.two).named(PAGE, "version-label").cut())
			.test_support()
			.into_any_element();
	}

	let pills = view.versions.iter().rev().map(|ver| {
		let picked = ver.n == active_n;
		let is_newest = Some(ver.n) == newest_n;
		let label = if is_newest { format!("v{} · Current", ver.n) } else { format!("v{}", ver.n) };
		let page = model.page.clone();
		let n = ver.n;
		Key::new(ctl(PAGE, &format!("version-{n}")), KeyKind::Flat)
			.h(tokens.size.bar_key)
			.px(px(10.))
			.selected(picked)
			.child(Words::new(label, Role::Ui, if picked { tokens.text.one } else { tokens.text.two }).named(PAGE, &format!("version-{n}")))
			.on_click(move |_, _, cx| page.update(cx, |p, cx| p.show_version(n, cx)))
	});

	v_flex()
		.id(reg("cheat-sheet:versions"))
		.w_full()
		.flex_none()
		.px(px(16.))
		.pt(px(12.))
		.pb(px(8.))
		.gap(px(6.))
		.child(h_flex().w_full().flex_wrap().items_center().gap(px(4.)).children(pills))
		.child(Words::new(caption, Role::Ui, tokens.text.two).named(PAGE, "version-label").cut())
		.test_support()
		.into_any_element()
}

fn pointing_banner(model: &CheatSheetModel, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let words = model.point_error.clone().unwrap_or_else(|| SharedString::from("Drag a box around the part you mean"));
	let page = model.page.clone();
	let cancel = keys::quiet(PAGE, "point-cancel", "Cancel", cx).on_click(move |_, _, cx| page.update(cx, |p, cx| p.cancel_pointing(cx)));
	h_flex()
		.id(reg("cheat-sheet:pointing"))
		.w_full()
		.flex_none()
		.items_center()
		.justify_between()
		.gap(px(10.))
		.px(px(16.))
		.py(px(8.))
		.bg(tokens.surface.selected)
		.child(div().flex_1().min_w_0().child(Words::new(words, Role::Ui, tokens.text.one).named(PAGE, "pointing-hint").wraps()))
		.child(cancel)
		.test_support()
		.into_any_element()
}

fn page_artboards(model: &CheatSheetModel, version: &SheetVersionRecord, canvas_w: f32, cx: &mut App) -> AnyElement {
	let count = version.pages.len();
	let avail = (canvas_w - 48.0).max(200.0);
	let side_by_side = count == 2 && avail >= 640.0 && model.zoom <= 1.05;
	let base_w = if side_by_side { ((avail - 20.0) / 2.0).min(BASE_PAGE_W) } else { avail.min(BASE_PAGE_W) };
	let draw_w = (base_w * model.zoom).clamp(180.0, avail.max(BASE_PAGE_W * 2.5));

	let page_cards: Vec<AnyElement> = version
		.pages
		.iter()
		.enumerate()
		.map(|(idx, size)| render_one_page(model, version.n, idx, count, *size, draw_w, cx))
		.collect();

	let content: AnyElement = if side_by_side {
		h_flex().w_full().items_start().justify_center().gap(px(20.)).children(page_cards).into_any_element()
	} else {
		v_flex().w_full().items_center().gap(px(20.)).children(page_cards).into_any_element()
	};

	let surface = cx.look().tokens.surface.page;
	let scroll_box = v_flex()
		.id(reg("scroll:cheat-sheet:canvas"))
		.w_full()
		.flex_1()
		.min_h_0()
		.px(px(20.))
		.py(px(16.))
		.overflow_scroll()
		.track_scroll(&model.canvas_scroll)
		.child(content)
		.test_support();
	with_edge_fades(scroll_box, &model.canvas_scroll, surface).flex_1().min_h_0().into_any_element()
}

fn render_one_page(model: &CheatSheetModel, version_n: usize, index: usize, total: usize, size: SheetPageSize, draw_w: f32, cx: &mut App) -> AnyElement {
	let page_num = index + 1;
	let aspect = size.aspect();
	let draw_h = (draw_w / aspect).max(120.0);
	let rendered = model.pages_png.get(&(version_n, page_num)).and_then(|bytes| inked_image(bytes, true, cx));
	let caption = page_caption(index, total);
	let overlay = highlight_overlay(model, version_n, page_num, cx);

	let tokens = &cx.look().tokens;
	let paper_fill = rgb(0xffffff);
	let placeholder_color = tokens.text.three;
	let wrong_color = tokens.status.wrong;
	let bounds_entity = model.page.clone();
	let down_entity = model.page.clone();
	let move_entity = model.page.clone();
	let up_entity = model.page.clone();
	let out_entity = model.page.clone();
	let pointing = model.pointing;

	let sheet_body: AnyElement = match rendered {
		Some(picture) => img(ImageSource::Render(picture)).size_full().into_any_element(),
		None => match model.page_errors.get(&(version_n, page_num)) {
			Some(err) => {
				let retry_page = model.page.clone();
				let retry_btn = keys::plain(PAGE, &format!("page-retry-{page_num}"), "Retry", cx)
					.on_click(move |_, _, cx| retry_page.update(cx, |p, cx| p.retry_page_render(version_n, page_num, cx)));
				v_flex()
					.size_full()
					.p(px(24.))
					.gap(px(10.))
					.items_center()
					.justify_center()
					.child(Words::new(format!("Couldn't render {caption}: {err}"), Role::Ui, wrong_color).named(PAGE, &format!("page-error-{page_num}")).wraps())
					.child(retry_btn)
					.into_any_element()
			}
			None => div()
				.size_full()
				.flex()
				.items_center()
				.justify_center()
				.child(Words::new(format!("Rendering {caption}…"), Role::Ui, placeholder_color).named(PAGE, &format!("page-loading-{page_num}")))
				.into_any_element(),
		},
	};

	let mut frame = div()
		.id(reg(&format!("cheat-sheet:page-{version_n}-{page_num}")))
		.relative()
		.w(px(draw_w))
		.h(px(draw_h))
		.flex_none()
		.rounded(tokens.radius.block)
		.bg(paper_fill)
		.border_1()
		.border_color(tokens.surface.border)
		.overflow_hidden()
		.on_prepaint(move |bounds, _, cx| {
			bounds_entity.update(cx, |p: &mut CheatSheetPage, _| p.record_page_bounds(version_n, page_num, bounds));
		})
		.child(sheet_body)
		.children(overlay)
		.test_support();

	if pointing {
		frame = frame
			.cursor_crosshair()
			.on_mouse_down(MouseButton::Left, move |event: &MouseDownEvent, _, cx| {
				down_entity.update(cx, |p, cx| p.start_point_drag(version_n, page_num, event.position, cx));
			})
			.on_mouse_move(move |event: &MouseMoveEvent, _, cx| {
				if event.pressed_button == Some(MouseButton::Left) {
					move_entity.update(cx, |p, cx| p.move_point_drag(event.position, cx));
				}
			})
			.on_mouse_up(MouseButton::Left, move |_: &MouseUpEvent, window, cx| {
				up_entity.update(cx, |p, cx| p.finish_point_drag(window, cx));
			})
			.on_mouse_up_out(MouseButton::Left, move |_: &MouseUpEvent, window, cx| {
				out_entity.update(cx, |p, cx| p.finish_point_drag(window, cx));
			});
	}

	let caption_color = cx.look().tokens.text.three;
	v_flex()
		.items_center()
		.gap(px(6.))
		.child(frame)
		.child(Words::new(caption, Role::Ui, caption_color).named(PAGE, &format!("page-caption-{page_num}")))
		.into_any_element()
}

fn highlight_overlay(model: &CheatSheetModel, version_n: usize, page_num: usize, cx: &App) -> Option<AnyElement> {
	let rect = active_drag_rect(model.drag, version_n, page_num).or_else(|| {
		let p = model.pointed.as_ref()?;
		(p.region.n == version_n && p.region.page == page_num).then_some((p.region.x, p.region.y, p.region.w, p.region.h))
	})?;
	let (x, y, w, h) = rect;
	let accent = cx.look().tokens.spaces[0].fill;
	Some(
		div()
			.id(reg("cheat-sheet:region-box"))
			.absolute()
			.left(relative(x))
			.top(relative(y))
			.w(relative(w))
			.h(relative(h))
			.bg(accent.opacity(0.24))
			.border_2()
			.border_color(accent)
			.rounded(px(2.))
			.test_support()
			.into_any_element(),
	)
}

fn active_drag_rect(drag: Option<ActiveDrag>, version_n: usize, page_num: usize) -> Option<(f32, f32, f32, f32)> {
	let d = drag?;
	if d.version != version_n || d.page != page_num || d.page_size.0 <= 1.0 || d.page_size.1 <= 1.0 {
		return None;
	}
	let left = d.start.0.min(d.end.0).clamp(0.0, d.page_size.0) / d.page_size.0;
	let top = d.start.1.min(d.end.1).clamp(0.0, d.page_size.1) / d.page_size.1;
	let right = d.start.0.max(d.end.0).clamp(0.0, d.page_size.0) / d.page_size.0;
	let bottom = d.start.1.max(d.end.1).clamp(0.0, d.page_size.1) / d.page_size.1;
	Some((left, top, (right - left).max(0.005), (bottom - top).max(0.005)))
}

fn canvas_toolbar(model: &CheatSheetModel, version: &SheetVersionRecord, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let out_page = model.page.clone();
	let zoom_out = Key::new(ctl(PAGE, "zoom-out"), KeyKind::Flat)
		.h(tokens.size.bar_key)
		.px(px(8.))
		.tip("Zoom out")
		.child(Icon::new(IconName::Minus).size(px(14.)).text_color(tokens.text.two))
		.on_click(move |_, _, cx| out_page.update(cx, |p, cx| p.zoom_by(-1, cx)));

	let reset_page = model.page.clone();
	let zoom_pct = Key::new(ctl(PAGE, "zoom-reset"), KeyKind::Flat)
		.h(tokens.size.bar_key)
		.px(px(8.))
		.tip("Zoom to 100%")
		.child(Words::new(zoom_label(model.zoom), Role::Count, tokens.text.one).named(PAGE, "zoom-label"))
		.on_click(move |_, _, cx| reset_page.update(cx, |p, cx| p.zoom_reset(cx)));

	let in_page = model.page.clone();
	let zoom_in = Key::new(ctl(PAGE, "zoom-in"), KeyKind::Flat)
		.h(tokens.size.bar_key)
		.px(px(8.))
		.tip("Zoom in")
		.child(Icon::new(IconName::Plus).size(px(14.)).text_color(tokens.text.two))
		.on_click(move |_, _, cx| in_page.update(cx, |p, cx| p.zoom_by(1, cx)));

	let fit_page = model.page.clone();
	let fit = keys::quiet(PAGE, "zoom-fit", "Fit", cx).h(tokens.size.bar_key).on_click(move |_, _, cx| fit_page.update(cx, |p, cx| p.zoom_reset(cx)));

	let point_page = model.page.clone();
	let point_kind = if model.pointing { KeyKind::OnRaised } else { KeyKind::Plain };
	let point_btn = Key::new(ctl(PAGE, "point"), point_kind)
		.h(tokens.size.bar_key)
		.px(px(10.))
		.selected(model.pointing)
		.child(Words::new("Point at the sheet", Role::Key, tokens.text.one).named(PAGE, "point"))
		.on_click(move |_, _, cx| point_page.update(cx, |p, cx| p.toggle_pointing(cx)));

	let paper = paper_label(&version.pages);
	let paper_el = (!paper.is_empty()).then(|| Words::new(paper, Role::Ui, tokens.text.three).named(PAGE, "paper"));

	h_flex()
		.id(reg("cheat-sheet:toolbar"))
		.w_full()
		.flex_none()
		.flex_wrap()
		.items_center()
		.gap(px(6.))
		.px(px(16.))
		.py(px(10.))
		.bg(tokens.surface.sheet)
		.border_t_1()
		.border_color(tokens.surface.border)
		.child(zoom_out)
		.child(zoom_pct)
		.child(zoom_in)
		.child(fit)
		.child(point_btn)
		.children(paper_el)
		.test_support()
		.into_any_element()
}

/// Empty studio canvas before any PDF version exists (blank paper preview on wide rooms, prompt
/// heading, optional bare writing box, and `OlderSheet` card when upgrading an older format).
pub(crate) fn empty_canvas(model: &CheatSheetModel, view: &SheetStudioView, wide_preview: bool, bare_box: Option<AnyElement>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let paper_preview = wide_preview.then(|| {
		div()
			.id(reg("cheat-sheet:blank-paper"))
			.w(px(220.))
			.h(px(285.))
			.flex_none()
			.rounded(tokens.radius.block)
			.bg(rgb(0xfaf8f5))
			.border_1()
			.border_color(tokens.surface.border)
			.test_support()
	});

	let older = (view.older_format && view.running.is_none()).then(|| {
		let remake_page = model.page.clone();
		let remake = keys::plain(PAGE, "remake", "Make it again", cx).on_click(move |_, _, cx| remake_page.update(cx, |p, cx| p.remake_older(cx)));
		h_flex()
			.id(reg("cheat-sheet:older"))
			.w_full()
			.flex_wrap()
			.items_center()
			.justify_between()
			.gap(px(10.))
			.p(px(14.))
			.rounded(tokens.radius.block)
			.bg(tokens.surface.page)
			.child(
				div()
					.flex_1()
					.min_w(px(180.))
					.child(Words::new("Your sheet was made by an older godspeed and can't be shown anymore.", Role::Ui, tokens.text.one).named(PAGE, "older-copy").wraps()),
			)
			.child(remake)
			.test_support()
	});

	let column = v_flex()
		.w_full()
		.max_w(px(520.))
		.gap(px(16.))
		.child(Words::new("What do you want on your cheat sheet?", Role::Display, tokens.text.one).named(PAGE, "empty-heading").wraps())
		.child(Words::new(empty_chat_line(false), Role::Body, tokens.text.two).named(PAGE, "empty-body").wraps())
		.children(bare_box)
		.children(older);

	let inner: AnyElement = if wide_preview {
		h_flex().w_full().items_center().justify_center().gap(px(40.)).children(paper_preview).child(column).into_any_element()
	} else {
		v_flex().w_full().items_center().justify_center().child(column).into_any_element()
	};

	sheet(None, cx)
		.id(reg_fills("cheat-sheet:empty", "empty studio centers its blank paper and prompt"))
		.flex()
		.flex_col()
		.flex_1()
		.min_w_0()
		.min_h_0()
		.items_center()
		.justify_center()
		.p(px(28.))
		.child(inner)
		.test_support()
		.into_any_element()
}
