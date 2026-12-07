//! Inline file viewer inside Space's middle sheet:
//! - Header row: serif filename left; PDF `< N of M >` stepper (when multi-page PDF),
//!   `Show in <Finder>` plate, and `×` close plate right.
//! - Scrollable body reusing `FilesPage`'s preview loader and PDF page cache (PDF, Markdown,
//!   plain text/code, images, audio/binary, loading, error).
//! - Pinned foot composer (`"A question about this file"`, `Ideas`, model picker, `Ask`, Pick A `Study`).

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, ImageSource, ScrollHandle, SharedString, TestSupportExt as _, Window, div, img, px};

use super::middle_sheet::one_window_composer;
use crate::frame::Frame;
use crate::kit::choice::{ChoiceOption, segmented};
use crate::kit::files_tab::model::file_browser_name;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::lesson::figure_image::inked_image;
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::pages::ask::AskModel;
use crate::pages::files::FilesPage;
use crate::pages::files_state::copy_with_notice;
use crate::reading::TeacherText;
use crate::records::Read;
use crate::records::files::FilePreviewData;

pub(crate) const PAGE: &str = "ow-file";

/// Inputs for rendering a Space file inline inside the elevated middle sheet.
pub(crate) struct InlineFileSpec<'a> {
	pub(crate) file_id: &'a SharedString,
	pub(crate) name: &'a SharedString,
	pub(crate) files_page: &'a Entity<FilesPage>,
	pub(crate) ask_model: &'a AskModel,
	pub(crate) frame: &'a Entity<Frame>,
	pub(crate) scroll: &'a ScrollHandle,
	pub(crate) fill_height: bool,
	pub(crate) inner_w: f32,
}

/// Snapshot of `FilesPage` preview fields passed into `preview_body`.
struct PreviewView<'a> {
	preview: Option<Read<FilePreviewData>>,
	md_raw: bool,
	md_view: Option<Entity<TeacherText>>,
	pdf_page: usize,
	pdf_bytes: Option<&'a Arc<[u8]>>,
	pdf_error: Option<&'a str>,
	inner_w: f32,
}

/// Renders the inline file view's interior (header, scrollable preview body, pinned foot composer).
pub(crate) fn inline_file_contents(spec: InlineFileSpec<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	let (preview, md_raw, md_view, pdf_page, pdf_bytes, pdf_error, action_error) = {
		let state = spec.files_page.read(cx);
		let bytes = state
			.preview_target
			.as_ref()
			.and_then(|t| state.preview_pdf_pages.get(&(t.clone(), state.preview_pdf_page)).cloned());
		(
			state.preview.clone(),
			state.preview_md_raw,
			state.preview_md_view.clone(),
			state.preview_pdf_page,
			bytes,
			state.preview_pdf_error.clone(),
			state.error.clone(),
		)
	};

	let pdf_pages = match &preview {
		Some(Read::Ready(FilePreviewData::Pdf { page_count, .. })) if *page_count > 1 => Some((pdf_page.clamp(1, *page_count), *page_count)),
		_ => None,
	};

	let header = file_header(spec.name, spec.file_id, pdf_pages, spec.files_page, spec.frame, cx);
	let body_content = preview_body(
		spec.files_page,
		PreviewView {
			preview,
			md_raw,
			md_view,
			pdf_page,
			pdf_bytes: pdf_bytes.as_ref(),
			pdf_error: pdf_error.as_deref(),
			inner_w: spec.inner_w,
		},
		window,
		cx,
	);
	let action_err_el = action_error.map(|msg| {
		div()
			.w_full()
			.px(px(28.))
			.pb(px(4.))
			.child(Words::new(msg, Role::Ui, cx.look().tokens.status.wrong).named(PAGE, "action-error").wraps())
	});
	let composer = one_window_composer(PAGE, spec.ask_model, false, true, window, cx);

	let scroll_body: AnyElement = if spec.fill_height {
		div()
			.id(reg("scroll:ow-file-body"))
			.flex_1()
			.min_h_0()
			.w_full()
			.overflow_y_scroll()
			.track_scroll(spec.scroll)
			.px(px(28.))
			.py(px(12.))
			.child(body_content)
			.test_support()
			.into_any_element()
	} else {
		div().w_full().px(px(28.)).py(px(12.)).child(body_content).into_any_element()
	};

	let foot = div()
		.id(reg("ow-file:foot"))
		.w_full()
		.flex_none()
		.px(px(24.))
		.pt(px(10.))
		.pb(px(18.))
		.child(composer)
		.test_support();

	let col = v_flex()
		.id(reg("ow-file:view"))
		.w_full()
		.min_w_0()
		.child(header)
		.children(action_err_el)
		.child(scroll_body)
		.child(foot)
		.test_support();

	if spec.fill_height {
		col.size_full().min_h_0().into_any_element()
	} else {
		col.into_any_element()
	}
}

fn file_header(
	name: &SharedString,
	file_id: &SharedString,
	pdf_pages: Option<(usize, usize)>,
	files_page: &Entity<FilesPage>,
	frame: &Entity<Frame>,
	cx: &App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let key_h = tokens.size.bar_key;

	let stepper = pdf_pages.map(|(cur, total)| {
		let p_prev = files_page.clone();
		let p_next = files_page.clone();
		let prev = Key::new(ctl(PAGE, "pdf-prev"), KeyKind::OnRaised)
			.size(key_h)
			.justify_center()
			.disabled(cur <= 1)
			.tip("Previous page")
			.child(PixelIcon::new(PixelGlyph::Chevron).rotate(180).size(px(12.)).color(tokens.text.one))
			.on_click(move |_, _, cx| p_prev.update(cx, |p, cx| p.set_preview_pdf_page(cur.saturating_sub(1), cx)));
		let next = Key::new(ctl(PAGE, "pdf-next"), KeyKind::OnRaised)
			.size(key_h)
			.justify_center()
			.disabled(cur >= total)
			.tip("Next page")
			.child(PixelIcon::new(PixelGlyph::Chevron).size(px(12.)).color(tokens.text.one))
			.on_click(move |_, _, cx| p_next.update(cx, |p, cx| p.set_preview_pdf_page(cur + 1, cx)));
		h_flex()
			.flex_none()
			.items_center()
			.gap(px(8.))
			.child(prev)
			.child(Words::new(format!("{cur} of {total}"), Role::Count, tokens.text.three).named(PAGE, "pdf-count"))
			.child(next)
	});

	let show_files = files_page.clone();
	let reveal_id = file_id.clone();
	let show_btn = Key::new(ctl(PAGE, "show-in-finder"), KeyKind::OnRaised)
		.h(key_h)
		.px(px(12.))
		.child(Words::new(format!("Show in {}", file_browser_name()), Role::Key, tokens.text.one).named(PAGE, "show-in-finder"))
		.on_click(move |_, _, cx| show_files.update(cx, |p, cx| p.reveal_space_file(&reveal_id, cx)));

	let close_frame = frame.clone();
	let close_btn = Key::new(ctl(PAGE, "close"), KeyKind::OnRaised)
		.size(key_h)
		.justify_center()
		.tip("Close")
		.child(PixelIcon::new(PixelGlyph::Close).size(px(12.)).color(tokens.text.one))
		.on_click(move |_, _, cx| close_frame.update(cx, Frame::close_space_inline));

	h_flex()
		.id(reg("ow-file:header"))
		.w_full()
		.flex_none()
		.flex_wrap()
		.items_center()
		.justify_between()
		.gap(px(12.))
		.px(px(28.))
		.pt(px(22.))
		.pb(px(10.))
		.child(div().flex_1().min_w(px(160.)).child(Words::new(name.clone(), Role::Title, tokens.text.one).named(PAGE, "title").wraps()))
		.child(h_flex().flex_none().flex_wrap().items_center().gap(px(8.)).children(stepper).child(show_btn).child(close_btn))
		.test_support()
		.into_any_element()
}

fn preview_body(files_page: &Entity<FilesPage>, view: PreviewView<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	match view.preview {
		None | Some(Read::Waiting { .. }) => {
			let tokens = &cx.look().tokens;
			div()
				.w_full()
				.py(px(48.))
				.flex()
				.justify_center()
				.child(Words::new("Loading preview...", Role::Ui, tokens.text.two).named(PAGE, "loading"))
				.into_any_element()
		}
		Some(Read::Failed(why)) => {
			let retry_page = files_page.clone();
			let tokens = &cx.look().tokens;
			let retry = Key::new(ctl(PAGE, "retry"), KeyKind::OnRaised)
				.h(tokens.size.bar_key)
				.px(px(12.))
				.child(Words::new("Try again", Role::Key, tokens.text.one).named(PAGE, "retry"))
				.on_click(move |_, _, cx| retry_page.update(cx, FilesPage::retry_preview));
			v_flex()
				.w_full()
				.p(px(20.))
				.gap(px(12.))
				.rounded(tokens.radius.raised)
				.bg(tokens.surface.page)
				.child(Words::new(why, Role::Ui, tokens.status.wrong).named(PAGE, "error").wraps())
				.child(h_flex().child(retry))
				.into_any_element()
		}
		Some(Read::Ready(FilePreviewData::Pdf { name, page_count, aspect })) => {
			pdf_card(&name, view.pdf_page.clamp(1, page_count.max(1)), aspect, view.inner_w, view.pdf_bytes, view.pdf_error, cx)
		}
		Some(Read::Ready(FilePreviewData::Markdown { text, .. })) => markdown_card(files_page, text, view.md_raw, view.md_view, window, cx),
		Some(Read::Ready(FilePreviewData::Text { text, .. })) => text_card(files_page, text, cx),
		Some(Read::Ready(FilePreviewData::Image { bytes, .. })) => image_card(&bytes, view.inner_w, cx),
		Some(Read::Ready(FilePreviewData::Binary { reason, .. })) => {
			let tokens = &cx.look().tokens;
			div()
				.id(reg("ow-file:binary"))
				.w_full()
				.p(px(22.))
				.rounded(tokens.radius.raised)
				.bg(tokens.surface.page)
				.child(Words::new(reason, Role::Body, tokens.text.two).named(PAGE, "binary").wraps())
				.test_support()
				.into_any_element()
		}
	}
}

fn pdf_card(name: &str, page_num: usize, aspect: f32, inner_w: f32, pdf_bytes: Option<&Arc<[u8]>>, pdf_error: Option<&str>, cx: &mut App) -> AnyElement {
	let picture = pdf_bytes.and_then(|bytes| inked_image(bytes, false, cx));
	let tokens = &cx.look().tokens;
	let inner: AnyElement = if let Some(picture) = picture {
		let w_px = (inner_w - 28.).clamp(220., 600.);
		let h_px = (w_px / aspect.clamp(0.4, 2.5)).clamp(200., 680.);
		div()
			.id(reg("ow-file:pdf-page"))
			.w(px(w_px))
			.h(px(h_px))
			.flex_none()
			.rounded(tokens.radius.row)
			.overflow_hidden()
			.bg(tokens.surface.page)
			.child(img(ImageSource::Render(picture)).size_full().rounded(tokens.radius.row))
			.test_support()
			.into_any_element()
	} else if let Some(err) = pdf_error {
		div()
			.w_full()
			.p(px(24.))
			.rounded(tokens.radius.raised)
			.bg(tokens.surface.page)
			.child(Words::new(err.to_owned(), Role::Ui, tokens.status.wrong).named(PAGE, "pdf-error").wraps())
			.into_any_element()
	} else {
		div()
			.w_full()
			.p(px(32.))
			.rounded(tokens.radius.raised)
			.bg(tokens.surface.page)
			.flex()
			.justify_center()
			.child(Words::new(format!("{name}, page {page_num}"), Role::Ui, tokens.text.three).named(PAGE, "pdf-wait"))
			.into_any_element()
	};

	v_flex()
		.id(reg("ow-file:pdf"))
		.w_full()
		.items_center()
		.gap(px(10.))
		.child(
			div()
				.w_full()
				.flex()
				.justify_center()
				.p(px(14.))
				.rounded(tokens.radius.raised)
				.bg(tokens.surface.page)
				.child(inner),
		)
		.test_support()
		.into_any_element()
}

fn image_card(bytes: &Arc<[u8]>, inner_w: f32, cx: &mut App) -> AnyElement {
	let picture = inked_image(bytes, true, cx);
	let tokens = &cx.look().tokens;
	let max_w = (inner_w - 32.).clamp(220., 620.);
	let content: AnyElement = match picture {
		Some(picture) => img(ImageSource::Render(picture)).max_w(px(max_w)).max_h(px(520.)).rounded(tokens.radius.row).into_any_element(),
		None => Words::new("Couldn't decode this image.", Role::Ui, tokens.text.two).named(PAGE, "img-err").into_any_element(),
	};
	div()
		.id(reg("ow-file:image"))
		.w_full()
		.flex()
		.justify_center()
		.p(px(16.))
		.rounded(tokens.radius.raised)
		.bg(tokens.surface.page)
		.child(content)
		.test_support()
		.into_any_element()
}

fn markdown_card(
	files_page: &Entity<FilesPage>,
	text: String,
	md_raw: bool,
	md_view: Option<Entity<TeacherText>>,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let p_mode = files_page.clone();
	let toggle = segmented(
		"ow-file-md-mode",
		PAGE,
		vec![ChoiceOption { id: "md-rendered".into(), label: "Preview".into() }, ChoiceOption { id: "md-raw".into(), label: "Raw".into() }],
		usize::from(md_raw),
		Rc::new(move |idx, _, cx| p_mode.update(cx, |p, cx| p.set_preview_md_raw(idx == 1, cx))),
		window,
		cx,
	);
	let tokens = &cx.look().tokens;
	let (p_copy, copy_src) = (files_page.clone(), text.clone());
	let copy_btn = Key::new(ctl(PAGE, "copy-text"), KeyKind::OnRaised)
		.h(tokens.size.bar_key)
		.px(px(12.))
		.child(Words::new("Copy text", Role::Key, tokens.text.one).named(PAGE, "copy-text"))
		.on_click(move |_, _, cx| {
			let frame = p_copy.read(cx).frame.clone();
			copy_with_notice(&frame, copy_src.clone(), "Copied text", cx);
		});
	let body: AnyElement = if !md_raw
		&& let Some(view) = md_view
	{
		div().w_full().p(px(18.)).rounded(tokens.radius.raised).bg(tokens.surface.page).child(view).into_any_element()
	} else {
		div()
			.w_full()
			.p(px(18.))
			.rounded(tokens.radius.raised)
			.bg(tokens.surface.page)
			.child(Words::new(text, Role::Code, tokens.text.one).named(PAGE, "raw-text").wraps())
			.into_any_element()
	};
	v_flex()
		.id(reg("ow-file:markdown"))
		.w_full()
		.gap(px(10.))
		.child(h_flex().w_full().items_center().justify_between().gap(px(8.)).child(toggle).child(copy_btn))
		.child(body)
		.test_support()
		.into_any_element()
}

fn text_card(files_page: &Entity<FilesPage>, text: String, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (p_copy, copy_src) = (files_page.clone(), text.clone());
	let copy_btn = Key::new(ctl(PAGE, "copy-text"), KeyKind::OnRaised)
		.h(tokens.size.bar_key)
		.px(px(12.))
		.child(Words::new("Copy text", Role::Key, tokens.text.one).named(PAGE, "copy-text"))
		.on_click(move |_, _, cx| {
			let frame = p_copy.read(cx).frame.clone();
			copy_with_notice(&frame, copy_src.clone(), "Copied text", cx);
		});
	v_flex()
		.id(reg("ow-file:text"))
		.w_full()
		.gap(px(10.))
		.child(h_flex().w_full().justify_end().child(copy_btn))
		.child(
			div()
				.w_full()
				.p(px(18.))
				.rounded(tokens.radius.raised)
				.bg(tokens.surface.page)
				.child(Words::new(text, Role::Code, tokens.text.one).named(PAGE, "text-body").wraps()),
		)
		.test_support()
		.into_any_element()
}
