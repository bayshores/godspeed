//! Cheat Sheet Studio's canvas: every kept version's pages as
//! artboards on a dotted plane, newest on the left, each version labeled and each page captioned.
//! A drag pans, a scroll pans, a pinch or Ctrl or ⌘ and a scroll zooms toward the pointer, and the
//! toolbar holds −, the percent (back to 100%), +, Fit, Point at the sheet and the paper. Pointing,
//! a drag on a page draws the box whose part goes with the next message. Also the empty-sheet
//! studio canvas.

use gpui_kit::base::Selectable as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Bounds, Entity, Hsla, ImageSource, MouseButton, SharedString, TestSupportExt as _, canvas, div, fill, img, point, px, relative, rgb, size};

use super::PAGE;
use crate::derive::cheat_sheet::{empty_chat_line, page_caption, paper_label, version_label};
use crate::derive::sheet_canvas::{Artboard, Rect, bounds, dot_step, on_screen};
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::lesson::figure_image::inked_image;
use crate::kit::pan_zoom::{Through, ThroughEvents};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::magnifier::{Camera, zoom_label};
use crate::pages::cheat_sheet::{CheatSheetModel, CheatSheetPage};
use crate::pages::cheat_sheet_canvas::CanvasPlace;
use crate::records::cheat_sheet::{SheetStudioView, SheetVersionRecord};

/// Draws the populated canvas with its toolbar, over it on a wide canvas and under it where pages
/// stack.
pub(crate) fn sheet_canvas(model: &CheatSheetModel, view: &SheetStudioView, cx: &mut App) -> AnyElement {
	let place = model.page.update(cx, |page, _| page.place_canvas());
	let (drawn, bounds_cell) = {
		let page = model.page.read(cx);
		(page.canvas.drawn, page.canvas.bounds.clone())
	};
	let shown = place.is_some();
	let place = place.unwrap_or(CanvasPlace { cam: Camera { x: 0., y: 0., zoom: 1. }, stacked: false, groups: Vec::new(), panning: false });
	let cam = place.cam;
	// The pages are pictures, so they are placed at their size on screen rather than drawn through
	// the camera: their bounds stay true for hit tests and the layout checks.
	let boards: Vec<AnyElement> = place.groups.iter().flat_map(|g| g.pages.iter()).map(|board| page_board(model, view, *board, on_screen(cam, board.at), cx)).collect();
	let picture = div().absolute().top_0().left_0().size_full().children(boards);
	let through = Through::picture(picture, Camera { x: 0., y: 0., zoom: 1. }, shown, bounds_cell, events(&model.page));

	let labels = if shown { labels(view, &place, cx) } else { Vec::new() };
	let tokens = &cx.look().tokens;
	let drawn_box = drawn.and_then(|d| bounds([Rect { x: d.a.0, y: d.a.1, w: 0., h: 0. }, Rect { x: d.b.0, y: d.b.1, w: 0., h: 0. }])).map(|r| {
		let r = on_screen(cam, r);
		div().id(reg("cheat-sheet:pointing-box")).absolute().left(px(r.x)).top(px(r.y)).w(px(r.w)).h(px(r.h)).bg(tokens.surface.highlight.opacity(0.55)).border_2().border_color(tokens.text.one).test_support()
	});
	let banner = model.pointing.then(|| pointing_banner(model, cx));
	let dots = dots(cam, cx.look().tokens.text.one.opacity(0.1));
	let area = div().id(reg("pan:cheat-sheet:plane")).relative().flex_1().min_h_0().w_full().overflow_hidden();
	let area = if model.pointing {
		area.cursor_crosshair()
	} else if place.panning {
		area.cursor_grabbing()
	} else {
		area.cursor_grab()
	};
	let toolbar = canvas_toolbar(model, view, cx);
	let (floating, below) = if place.stacked { (None, Some(toolbar)) } else { (Some(toolbar), None) };
	let tokens = &cx.look().tokens;
	let floating = floating.map(|bar| {
		div().absolute().bottom(px(24.)).left(px(24.)).max_w(relative(1.)).pr(px(48.)).child(
			h_flex()
				.id(reg("cheat-sheet:tools-float"))
				.occlude()
				.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
				.p(px(6.))
				.rounded(tokens.radius.row)
				.bg(tokens.surface.sheet)
				.border_1()
				.border_color(tokens.surface.border)
				.child(bar)
				.test_support(),
		)
	});
	let below = below.map(|bar| div().w_full().flex_none().px(px(16.)).pt(px(10.)).pb(px(16.)).bg(tokens.surface.page).child(bar));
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
		.child(area.child(dots).child(through).children(labels).children(drawn_box).children(banner).children(floating).test_support())
		.children(below)
		.test_support()
		.into_any_element()
}

/// The pointer's part, handed to the page in the canvas's own points.
fn events(page: &Entity<CheatSheetPage>) -> ThroughEvents {
	let (press, drag, release, wheel, pinch) = (page.clone(), page.clone(), page.clone(), page.clone(), page.clone());
	ThroughEvents {
		press: Box::new(move |at, _, cx| press.update(cx, |page, cx| page.canvas_press(at, cx))),
		drag: Box::new(move |at, held, window, cx| drag.update(cx, |page, cx| page.canvas_drag(at, held, window, cx))),
		release: Box::new(move |_, window, cx| {
			release.update(cx, |page, cx| {
				if page.canvas.drawn.is_some() || page.canvas_panning() {
					page.canvas_release(window, cx);
				}
			});
		}),
		wheel: Box::new(move |event, at, _, cx| wheel.update(cx, |page, cx| page.canvas_wheel(event, at, cx))),
		pinch: Box::new(move |by, at, _, cx| pinch.update(cx, |page, cx| page.canvas_pinch(by, at, cx))),
	}
}

/// The dotted plane, its dots moving and spacing with the camera.
fn dots(cam: Camera, ink: Hsla) -> AnyElement {
	canvas(
		|_, _, _| (),
		move |b: Bounds<gpui_kit::Pixels>, (), window, _| {
			let step = dot_step(cam.zoom);
			let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
			window.paint_layer(|window| {
				let mut y = cam.y.rem_euclid(step);
				while y < h {
					let mut x = cam.x.rem_euclid(step);
					while x < w {
						window.paint_quad(fill(Bounds::new(b.origin + point(px(x - 1.), px(y - 1.)), size(px(2.), px(2.))), ink).corner_radii(px(1.)));
						x += step;
					}
					y += step;
				}
			});
		},
	)
	.absolute()
	.size_full()
	.into_any_element()
}

/// Each version's label above its pages and each page's caption under it, in the view's points:
/// they keep their size as the plane zooms.
fn labels(view: &SheetStudioView, place: &CanvasPlace, cx: &App) -> Vec<AnyElement> {
	let tokens = &cx.look().tokens;
	let mut out = Vec::new();
	for (i, group) in place.groups.iter().enumerate() {
		let Some(version) = view.version(group.n) else { continue };
		let at = on_screen(place.cam, group.frame);
		// A label is as wide as its pages, and ends before the next version's.
		let room = place.groups.get(i + 1).map_or(f32::INFINITY, |next| on_screen(place.cam, next.frame).x - at.x - 16.);
		let newest = i == 0;
		let words = Words::new(version_label(&version.prompt, &version.at, version.from_folder, newest), Role::Ui, if newest { tokens.text.one } else { tokens.text.two }).named(PAGE, &format!("version-{}", group.n)).cut();
		let words = if newest { words.medium() } else { words };
		out.push(div().absolute().left(px(at.x)).top(px(at.y - 30.)).max_w(px(at.w.max(160.).min(room).max(0.))).child(words).into_any_element());
		for board in &group.pages {
			let p = on_screen(place.cam, board.at);
			let caption = Words::new(page_caption(board.page, group.pages.len()), Role::Ui, tokens.text.two).named(PAGE, &format!("page-caption-{}-{}", board.n, board.page + 1)).cut();
			out.push(div().absolute().left(px(p.x)).top(px(p.y + p.h + 6.)).w(px(p.w.max(40.))).child(caption).into_any_element());
		}
	}
	out
}

/// One page, white at its real size: its drawing, or a line while it is drawn or why it failed,
/// and the part last pointed at.
fn page_board(model: &CheatSheetModel, view: &SheetStudioView, board: Artboard, at: Rect, cx: &mut App) -> AnyElement {
	let (n, page_num) = (board.n, board.page + 1);
	let caption = page_caption(board.page, view.pages_of(n));
	let rendered = model.pages_png.get(&(n, page_num)).and_then(|bytes| inked_image(bytes, true, cx));
	let tokens = &cx.look().tokens;
	let body: AnyElement = match rendered {
		Some(picture) => img(ImageSource::Render(picture)).size_full().into_any_element(),
		None => match model.page_errors.get(&(n, page_num)) {
			Some(err) => {
				let retry_page = model.page.clone();
				let retry = keys::plain(PAGE, &format!("page-retry-{n}-{page_num}"), "Retry", cx).on_click(move |_, _, cx| retry_page.update(cx, |p, cx| p.retry_page_render(n, page_num, cx)));
				v_flex()
					.size_full()
					.p(px(24.))
					.gap(px(10.))
					.items_center()
					.justify_center()
					.child(Words::new(format!("Couldn't render {caption}: {err}"), Role::Ui, tokens.status.wrong).named(PAGE, &format!("page-error-{n}-{page_num}")).wraps())
					.child(retry)
					.into_any_element()
			}
			None => div()
				.size_full()
				.flex()
				.items_center()
				.justify_center()
				.child(Words::new(format!("Rendering {caption}…"), Role::Ui, tokens.text.three).named(PAGE, &format!("page-loading-{n}-{page_num}")))
				.into_any_element(),
		},
	};
	let pointed = model.pointed.as_ref().filter(|p| p.region.n == n && p.region.page == page_num).map(|p| {
		let accent = tokens.spaces[0].fill;
		div()
			.id(reg("cheat-sheet:region-box"))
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
	div()
		.id(reg(&format!("cheat-sheet:page-{n}-{page_num}")))
		.absolute()
		.left(px(at.x))
		.top(px(at.y))
		.w(px(at.w))
		.h(px(at.h))
		.bg(rgb(0xffffff))
		.overflow_hidden()
		.child(body)
		.children(pointed)
		.test_support()
		.into_any_element()
}

/// The line over the canvas while pointing: what to do, or why the last try failed, and Cancel.
fn pointing_banner(model: &CheatSheetModel, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let words = model.point_error.clone().unwrap_or_else(|| SharedString::from("Drag a box around the part you mean"));
	let page = model.page.clone();
	let cancel = keys::quiet(PAGE, "point-cancel", "Cancel", cx).on_click(move |_, _, cx| page.update(cx, |p, cx| p.cancel_pointing(cx)));
	div().absolute().top(px(14.)).left_0().right_0().flex().justify_center().px(px(12.)).child(
		h_flex()
			.id(reg("cheat-sheet:pointing"))
			.occlude()
			.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
			.min_w_0()
			.items_center()
			.gap(px(16.))
			.pl(px(18.))
			.pr(px(10.))
			.py(px(8.))
			.rounded(tokens.radius.row)
			.bg(tokens.surface.selected)
			.border_1()
			.border_color(tokens.surface.border)
			.child(div().min_w_0().child(Words::new(words, Role::Ui, tokens.text.one).named(PAGE, "pointing-hint").cut()))
			.child(cancel)
			.test_support(),
	)
	.into_any_element()
}

/// −, the percent back to 100%, +, Fit, Point at the sheet, and the current sheet's paper.
fn canvas_toolbar(model: &CheatSheetModel, view: &SheetStudioView, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let zoom = model.page.read(cx).canvas_zoom();
	let key = |thing: &str, tip: &'static str| Key::new(ctl(PAGE, thing), KeyKind::Flat).h(tokens.size.bar_key).px(px(8.)).tip(tip);
	let (out_page, reset_page, in_page, fit_page, point_page) = (model.page.clone(), model.page.clone(), model.page.clone(), model.page.clone(), model.page.clone());
	let zoom_out = key("zoom-out", "Zoom out").child(PixelIcon::new(PixelGlyph::Minus).color(tokens.text.two)).on_click(move |_, _, cx| out_page.update(cx, |p, cx| p.zoom_by(-1, cx)));
	let zoom_pct = key("zoom-reset", "Zoom to 100%")
		.min_w(px(66.))
		.justify_center()
		.child(Words::new(zoom_label(zoom), Role::Count, tokens.text.one).named(PAGE, "zoom-label"))
		.on_click(move |_, _, cx| reset_page.update(cx, |p, cx| p.zoom_reset(cx)));
	let zoom_in = key("zoom-in", "Zoom in").child(PixelIcon::new(PixelGlyph::Plus).color(tokens.text.two)).on_click(move |_, _, cx| in_page.update(cx, |p, cx| p.zoom_by(1, cx)));
	let fit = keys::quiet(PAGE, "zoom-fit", "Fit", cx).h(tokens.size.bar_key).tip("Zoom to fit").on_click(move |_, _, cx| fit_page.update(cx, |p, cx| p.fit_canvas(cx)));
	let point_kind = if model.pointing { KeyKind::OnRaised } else { KeyKind::Plain };
	let point_btn = Key::new(ctl(PAGE, "point"), point_kind)
		.h(tokens.size.bar_key)
		.px(px(10.))
		.selected(model.pointing)
		.child(Words::new("Point at the sheet", Role::Key, tokens.text.one).named(PAGE, "point"))
		.on_click(move |_, _, cx| point_page.update(cx, |p, cx| p.toggle_pointing(cx)));
	let paper = view.current().map(|v: &SheetVersionRecord| paper_label(&v.pages)).unwrap_or_default();
	let paper_el = (!paper.is_empty()).then(|| Words::new(paper, Role::Ui, tokens.text.two).named(PAGE, "paper"));
	h_flex()
		.id(reg("cheat-sheet:toolbar"))
		.flex_wrap()
		.items_center()
		.gap(px(6.))
		.child(h_flex().items_center().gap(px(2.)).child(zoom_out).child(zoom_pct).child(zoom_in).child(fit))
		.child(point_btn)
		.children(paper_el)
		.test_support()
		.into_any_element()
}

/// Empty studio canvas before any PDF version exists (blank paper preview on wide rooms, prompt
/// heading, optional bare writing box, and a remake card for an older format).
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
