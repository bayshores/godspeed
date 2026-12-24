//! A printed page figure shown in the reading column or beside a wait step, and the figures the
//! teacher draws. In the reading column a printed page is drawn in the look's ink, its dark marks
//! in the text tone on the sheet it lies on, with "As printed" above it, which shows it as printed,
//! white paper and all, and back. The wait shows it small beside the file's name while the teacher
//! reads it.

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Div, Entity, Hsla, ImageSource, Pixels, SharedString, TestSupportExt as _, Window, div, img, pattern_slash, px, relative};
use gs_core::session::figure::on_a_sheet;

use super::figure_image::{VisualState, cached_visual, figure_inks, inked_image, picture_on};
use crate::derive::lesson_dock::{PageBox, PageSpot};
use crate::derive::lesson_layout::figure_size;
use crate::kit::figure_sheet::{figure_key, figure_sheet};
use crate::kit::pan_zoom::{FitPicture, FitView, fit_view};
use crate::kit::pixel;
use crate::kit::reg;
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::look::moves::{Curve, Move};
use crate::look::tokens::hex;
use crate::magnifier::Room;
use crate::motion::Travel;
use crate::motion::moment::Moment;
use crate::pages::lesson::{Enlarged, LessonPage};
use crate::records::lesson_items::FigureData;
use crate::records::lesson_sheets::VisualFigure;

/// The piece's width over its height.
const SHAPE: f32 = 1200. / 640.;

/// The page piece in the reading column on its sheet, `printed` or in the look's ink, with "As
/// printed" above it and its caption below.
pub(crate) fn figure(page: &Entity<LessonPage>, data: &FigureData, printed: bool, cx: &mut App) -> AnyElement {
	let picture = picture_on(&data.bytes, printed, cx);
	let tokens = &cx.look().tokens;
	let page = page.clone();
	let key = figure_key("lesson", "as-printed", IconName::File, "As printed", tokens.text.two).on(printed).on_click(move |_, _, cx| page.update(cx, LessonPage::toggle_printed));
	let shown = div().id(reg("lesson:figure-image")).w_full().aspect_ratio(SHAPE).rounded(tokens.radius.row).overflow_hidden().children(picture.map(|picture| img(ImageSource::Render(picture)).size_full().rounded(tokens.radius.row))).test_support();
	let caption = Words::new(data.caption.clone(), Role::Body, tokens.text.two).named("lesson", "figure-caption").wraps();
	v_flex().w_full().gap(px(8.)).child(figure_sheet("lesson:figure", vec![key.into_any_element()], shown, cx)).child(caption).into_any_element()
}

/// The desk paper slip (`#e9e9e7` dimmed 0.82 on dark themes): inset striped top band,
/// `900ms` 6 px rounded margin highlighter bar drawing top-to-bottom, and the file page thumbnail.
pub(crate) fn reading_row(data: &FigureData, opened: Moment, window: &mut Window, cx: &mut App) -> AnyElement {
	let picture = inked_image(&data.bytes, true, cx);
	let tokens = &cx.look().tokens;
	// Paper slip palette (`#e9e9e7` / ink `#2b2b2b`), dimmed to 0.82 brightness over the fog.
	let (paper_bg, paper_ink, paper_muted) = (hex(0xbfbfbd), hex(0x232323), hex(0x4a4a47));
	let highlight = tokens.surface.highlight;
	let mark_share = opened.at(Move::ms(900, Curve::Bezier(0.2, 0., 0., 1.)), Duration::ZERO, Travel::Place, window, cx).clamp(0., 1.);
	let small = div().w(px(56.)).aspect_ratio(SHAPE).flex_none().rounded(tokens.radius.square).overflow_hidden().children(picture.map(|picture| img(ImageSource::Render(picture)).size_full().rounded(tokens.radius.square)));
	let words = v_flex()
		.flex_1()
		.min_w_0()
		.gap(px(2.))
		.child(Words::new(data.file.clone(), Role::Body, paper_ink).named("lesson", "reading-file").cut())
		.child(Words::new(data.page_label.clone(), Role::Ui, paper_muted).named("lesson", "reading-page"));
	let read_mark = div()
		.w(px(6.))
		.flex_none()
		.self_stretch()
		.relative()
		.child(div().absolute().top_0().left_0().w(px(6.)).h(relative(mark_share)).rounded(tokens.radius.square).bg(highlight));
	v_flex()
		.id(reg("lesson:desk-paper"))
		.relative()
		.w_full()
		.overflow_hidden()
		.child(pixel::sheet_backdrop(paper_bg))
		// Inset the top stripe band past the sheet's corners (`SHEET_STEP`) so square corners never poke out.
		.child(div().w_full().px(px(pixel::SHEET_STEP)).child(div().w_full().h(px(4.)).bg(tokens.surface.highlight).child(div().size_full().bg(pattern_slash(tokens.surface.border, 8., 8.)))))
		.child(h_flex().w_full().items_center().gap(px(12.)).px(px(12.)).py(px(10.)).child(read_mark).child(small).child(words))
		.test_support()
		.into_any_element()
}

/// The name a figure is saved under.
pub(crate) const FIGURE_FILE: &str = "figure.svg";

/// What stands in the place of a figure that could not be drawn: a quiet notice with the reason.
fn figure_notice(reason: SharedString, name: &str, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	v_flex()
		.id(reg(&format!("lesson:{name}-failed")))
		.w_full()
		.p(px(14.))
		.gap(px(4.))
		.rounded(tokens.radius.row)
		.bg(tokens.surface.raised)
		.child(Words::new("Figure could not be drawn", Role::Ui, tokens.error_ink()).named("lesson", &format!("{name}-failed-head")))
		.child(Words::new(reason, Role::Body, tokens.text.two).named("lesson", &format!("{name}-failed-body")).wraps())
		.test_support()
		.into_any_element()
}

/// A teacher-drawn `visual` SVG figure on its sheet in Quiet's colors, with Download and Enlarge
/// above it, or a quiet notice if it failed. `name` keys its parts (`visual-3`, `problem-figure`).
pub(crate) fn visual_figure(page: &Entity<LessonPage>, fig: &VisualFigure, name: &str, accent: Hsla, cx: &mut App) -> AnyElement {
	if let Some(reason) = &fig.failed {
		return figure_notice(reason.clone(), name, cx);
	}
	let tokens = &cx.look().tokens;
	let (radius_row, tone) = (tokens.radius.row, tokens.text.two);
	let inks = figure_inks(accent);
	let (rendered, nat_w, nat_h) = match cached_visual(&fig.svg, inks, cx) {
		VisualState::Ready(image, w, h) => (image, w, h),
		VisualState::Pending => {
			let (disp_w, aspect) = match figure_size(&fig.svg) {
				Some((w, Some(h))) if h > 0.0 => (w.min(640.0), w / h),
				Some((w, None)) => (w.min(640.0), 16.0 / 9.0),
				_ => (480.0, 16.0 / 9.0),
			};
			let placeholder = div().w(px(disp_w)).max_w_full().aspect_ratio(aspect).rounded(radius_row).bg(cx.look().tokens.surface.well);
			return figure_sheet(&format!("lesson:{name}"), Vec::new(), placeholder, cx);
		}
		VisualState::Failed => return figure_notice("Ask the teacher to draw it again.".into(), name, cx),
	};
	let disp_w = figure_size(&fig.svg).map_or(nat_w, |(w, _)| w.max(nat_w)).min(640.0);
	let aspect = (nat_w / nat_h.max(1.0)).clamp(0.25, 8.0);
	let (save_page, open_page, svg, open_svg) = (page.clone(), page.clone(), fig.svg.clone(), fig.svg.clone());
	let download = figure_key("lesson", &format!("{name}-download"), IconName::Download, "Download", tone).on_click(move |_, _, cx| {
		let bytes = on_a_sheet(&svg).into_bytes();
		save_page.update(cx, |page, cx| page.save_file(FIGURE_FILE, bytes, cx));
	});
	let enlarge = figure_key("lesson", &format!("{name}-open"), IconName::Maximize, "Enlarge", tone).on_click(move |_, window, cx| {
		let svg = SharedString::from(open_svg.to_string());
		open_page.update(cx, |page, cx| page.enlarge(Enlarged::Figure(svg, accent), window, cx));
	});
	let picture = div().id(reg(&format!("lesson:{name}-image"))).w(px(disp_w)).max_w_full().aspect_ratio(aspect).rounded(radius_row).overflow_hidden().child(img(ImageSource::Render(rendered)).size_full().rounded(radius_row)).test_support();
	figure_sheet(&format!("lesson:{name}"), vec![download.into_any_element(), enlarge.into_any_element()], picture, cx)
}

/// A box over a page's picture at `at`, kept inside the picture.
fn over_page([x, y, w, h]: PageSpot) -> Div {
	let (x, y) = (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0));
	div().absolute().left(relative(x)).top(relative(y)).w(relative(w.clamp(0.0, 1.0 - x))).h(relative(h.clamp(0.0, 1.0 - y)))
}

/// The outline of the open problem on a printed page, at `at` of the picture it is laid over.
pub(super) fn problem_outline(at: &PageBox, accent: Hsla, cx: &App) -> Div {
	over_page([at.x, at.y, at.w, at.h]).border_2().border_color(accent).rounded(cx.look().tokens.radius.mark_key)
}

/// The highlighter over words a source mark quotes, at `at` of the page's picture.
pub(crate) fn quoted_mark(at: PageSpot, cx: &App) -> Div {
	over_page(at).bg(cx.look().tokens.surface.highlight)
}

/// What an enlarged page is drawn from: its picture, whether it shows as printed, the open problem's
/// place on it with the color of its outline, and the view it is fitted in.
type PageShown<'a> = (&'a Arc<[u8]>, bool, Option<&'a (PageBox, Hsla)>, &'a Entity<FitView>);

/// The printed page fitted in a pan and zoom view `height` tall, for the enlarged view over the
/// lesson.
pub(crate) fn enlarged_page((bytes, printed, mark, view): PageShown<'_>, height: Pixels, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let fill = cx.look().tokens.surface.well;
	picture_on(bytes, printed, cx).map(|image| {
		let natural = image.size(0);
		let size = Room { w: natural.width.0 as f32, h: natural.height.0 as f32 };
		let spec = FitPicture { name: "page-focus", size, fit_tip: "Fit page to view", height, fill, on_popup: false };
		let outline = mark.map(|(at, accent)| problem_outline(at, *accent, cx));
		let picture = div().relative().size_full().child(img(ImageSource::Render(image)).size_full()).children(outline);
		fit_view(spec, view, picture.into_any_element(), window, cx)
	})
}

/// The figure fitted in a pan and zoom view `height` tall, for the enlarged view over the lesson.
pub(crate) fn enlarged_figure((svg, accent, view): (&SharedString, Hsla, &Entity<FitView>), height: Pixels, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let inks = figure_inks(accent);
	let fill = cx.look().tokens.surface.well;
	match cached_visual(svg, inks, cx) {
		VisualState::Ready(image, w, h) => {
			let spec = FitPicture { name: "figure-focus", size: Room { w, h }, fit_tip: "Fit figure to view", height, fill, on_popup: false };
			Some(fit_view(spec, view, img(ImageSource::Render(image)).size_full().into_any_element(), window, cx))
		}
		VisualState::Pending | VisualState::Failed => None,
	}
}
