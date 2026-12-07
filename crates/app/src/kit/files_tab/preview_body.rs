//! Inline file preview bodies for the Space Files tab inspector:
//! - Rendered Markdown (via `TeacherText` with KaTeX math) and Raw source toggle + Copy text.
//! - Plain text / code view with monospace font and Copy text.
//! - PDF page viewer via `figure_image::inked_image` with Previous / Next page controls.
//! - Binary / unsupported fallback note.

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, ImageSource, TestSupportExt as _, Window, div, img, px};

use super::rows::PAGE;
use crate::kit::choice::{ChoiceOption, segmented};
use crate::kit::keys;
use crate::kit::lesson::figure_image::inked_image;
use crate::kit::reg;
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::pages::files::FilesPage;
use crate::pages::files_state::copy_with_notice;
use crate::reading::TeacherText;
use crate::records::Read;
use crate::records::files::FilePreviewData;

/// Draws the active inline file preview (Markdown, plain text, PDF page, or binary notice).
pub(super) fn inline_preview(page: &Entity<FilesPage>, window: &mut Window, cx: &mut App) -> AnyElement {
	let (preview, md_raw, md_view, pdf_page, pdf_bytes, pdf_error) = {
		let state = page.read(cx);
		let bytes = state.preview_target.as_ref().and_then(|t| state.preview_pdf_pages.get(&(t.clone(), state.preview_pdf_page)).cloned());
		(state.preview.clone(), state.preview_md_raw, state.preview_md_view.clone(), state.preview_pdf_page, bytes, state.preview_pdf_error.clone())
	};
	match preview {
		None => div().into_any_element(),
		Some(Read::Waiting { .. }) => Words::new("Loading preview...", Role::Ui, cx.look().tokens.text.two).named(PAGE, "prev-loading").into_any_element(),
		Some(Read::Failed(why)) => Words::new(why, Role::Ui, cx.look().tokens.status.wrong).named(PAGE, "prev-error").wraps().into_any_element(),
		Some(Read::Ready(FilePreviewData::Binary { reason, .. })) => {
			let tokens = &cx.look().tokens;
			div().w_full().p(px(14.)).rounded(tokens.radius.row).bg(tokens.surface.page).child(Words::new(reason, Role::Ui, tokens.text.two).named(PAGE, "prev-binary").wraps()).into_any_element()
		}
		Some(Read::Ready(FilePreviewData::Pdf { name, page_count, aspect })) => {
			pdf_preview_block(page, &PdfPreviewMeta { name: &name, page_count, aspect, pdf_page, pdf_bytes: pdf_bytes.as_ref(), pdf_error: pdf_error.as_deref() }, cx)
		}
		Some(Read::Ready(FilePreviewData::Image { bytes, .. })) => image_preview_block(&bytes, cx),
		Some(Read::Ready(FilePreviewData::Markdown { text, .. })) => markdown_preview_block(page, text, md_raw, md_view, window, cx),
		Some(Read::Ready(FilePreviewData::Text { text, .. })) => text_preview_block(page, text, cx),
	}
}

fn image_preview_block(bytes: &Arc<[u8]>, cx: &mut App) -> AnyElement {
	let picture = inked_image(bytes, true, cx);
	let tokens = &cx.look().tokens;
	let body: AnyElement = match picture {
		Some(picture) => img(ImageSource::Render(picture)).max_w(px(560.)).max_h(px(460.)).rounded(tokens.radius.row).into_any_element(),
		None => Words::new("Couldn't decode this image.", Role::Ui, tokens.text.two).named(PAGE, "prev-img-err").into_any_element(),
	};
	div()
		.id(reg("files:preview-image"))
		.w_full()
		.flex()
		.justify_center()
		.p(px(14.))
		.rounded(tokens.radius.row)
		.bg(tokens.surface.page)
		.child(body)
		.test_support()
		.into_any_element()
}

struct PdfPreviewMeta<'a> {
	name: &'a str,
	page_count: usize,
	aspect: f32,
	pdf_page: usize,
	pdf_bytes: Option<&'a Arc<[u8]>>,
	pdf_error: Option<&'a str>,
}

fn pdf_preview_block(page: &Entity<FilesPage>, meta: &PdfPreviewMeta<'_>, cx: &mut App) -> AnyElement {
	let PdfPreviewMeta { name, page_count, aspect, pdf_page, pdf_bytes, pdf_error } = *meta;
	let clamped = pdf_page.clamp(1, page_count.max(1));
	let (p_prev, p_next) = (page.clone(), page.clone());
	let nav = (page_count > 1).then(|| {
		let mut prev_btn = keys::plain(PAGE, "prev-pdf-prev", "Previous", cx).h(px(26.));
		if clamped > 1 {
			prev_btn = prev_btn.on_click(move |_, _, cx| p_prev.update(cx, |p, cx| p.set_preview_pdf_page(clamped - 1, cx)));
		} else {
			prev_btn = prev_btn.opacity(0.45);
		}
		let mut next_btn = keys::plain(PAGE, "prev-pdf-next", "Next", cx).h(px(26.));
		if clamped < page_count {
			next_btn = next_btn.on_click(move |_, _, cx| p_next.update(cx, |p, cx| p.set_preview_pdf_page(clamped + 1, cx)));
		} else {
			next_btn = next_btn.opacity(0.45);
		}
		h_flex().gap(px(6.)).child(prev_btn).child(next_btn)
	});
	let picture = pdf_bytes.and_then(|bytes| inked_image(bytes, false, cx));
	let tokens = &cx.look().tokens;
	let sheet: AnyElement = if let Some(picture) = picture {
		div()
			.w_full()
			.max_w(px(520.))
			.aspect_ratio(aspect.clamp(0.4, 2.5))
			.rounded(tokens.radius.row)
			.overflow_hidden()
			.bg(tokens.surface.page)
			.child(img(ImageSource::Render(picture)).size_full().rounded(tokens.radius.row))
			.into_any_element()
	} else if let Some(err) = pdf_error {
		div()
			.w_full()
			.p(px(20.))
			.rounded(tokens.radius.row)
			.bg(tokens.surface.page)
			.child(Words::new(err.to_owned(), Role::Ui, tokens.status.wrong).named(PAGE, "prev-pdf-error").wraps())
			.into_any_element()
	} else {
		div()
			.w_full()
			.p(px(20.))
			.rounded(tokens.radius.row)
			.bg(tokens.surface.page)
			.child(Words::new(format!("{name}, page {clamped}"), Role::Ui, tokens.text.three).named(PAGE, "prev-pdf-wait"))
			.into_any_element()
	};
	v_flex()
		.id(reg("files:preview-pdf"))
		.w_full()
		.gap(px(10.))
		.child(
			h_flex()
				.w_full()
				.items_center()
				.justify_between()
				.gap(px(8.))
				.child(Words::new(format!("Page {clamped} of {page_count}"), Role::Ui, tokens.text.two).named(PAGE, "prev-pdf-count"))
				.children(nav),
		)
		.child(div().w_full().flex().justify_center().p(px(10.)).rounded(tokens.radius.row).bg(tokens.surface.page).child(sheet))
		.test_support()
		.into_any_element()
}

fn markdown_preview_block(
	page: &Entity<FilesPage>,
	text: String,
	md_raw: bool,
	md_view: Option<Entity<TeacherText>>,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let p_mode = page.clone();
	let toggle = segmented(
		"files-md-mode",
		PAGE,
		vec![ChoiceOption { id: "md-rendered".into(), label: "Preview".into() }, ChoiceOption { id: "md-raw".into(), label: "Raw".into() }],
		usize::from(md_raw),
		Rc::new(move |idx, _, cx| p_mode.update(cx, |p, cx| p.set_preview_md_raw(idx == 1, cx))),
		window,
		cx,
	);
	let (p_copy, copy_src) = (page.clone(), text.clone());
	let copy_btn = keys::plain(PAGE, "prev-copy", "Copy text", cx).h(px(28.)).on_click(move |_, _, cx| {
		let frame = p_copy.read(cx).frame.clone();
		copy_with_notice(&frame, copy_src.clone(), "Copied text", cx);
	});
	let tokens = &cx.look().tokens;
	let body: AnyElement = if !md_raw
		&& let Some(view) = md_view
	{
		div().w_full().p(px(14.)).rounded(tokens.radius.row).bg(tokens.surface.page).child(view).into_any_element()
	} else {
		div()
			.w_full()
			.p(px(14.))
			.rounded(tokens.radius.row)
			.bg(tokens.surface.page)
			.child(Words::new(text, Role::Code, tokens.text.one).named(PAGE, "prev-raw").wraps())
			.into_any_element()
	};
	v_flex()
		.id(reg("files:preview-md"))
		.w_full()
		.gap(px(10.))
		.child(h_flex().w_full().items_center().justify_between().gap(px(8.)).child(toggle).child(copy_btn))
		.child(body)
		.test_support()
		.into_any_element()
}

fn text_preview_block(page: &Entity<FilesPage>, text: String, cx: &App) -> AnyElement {
	let (p_copy, copy_src) = (page.clone(), text.clone());
	let copy_btn = keys::plain(PAGE, "prev-copy", "Copy text", cx).h(px(28.)).on_click(move |_, _, cx| {
		let frame = p_copy.read(cx).frame.clone();
		copy_with_notice(&frame, copy_src.clone(), "Copied text", cx);
	});
	let tokens = &cx.look().tokens;
	v_flex()
		.id(reg("files:preview-text"))
		.w_full()
		.gap(px(10.))
		.child(h_flex().w_full().justify_end().child(copy_btn))
		.child(
			div()
				.w_full()
				.p(px(14.))
				.rounded(tokens.radius.row)
				.bg(tokens.surface.page)
				.child(Words::new(text, Role::Code, tokens.text.one).named(PAGE, "prev-text").wraps()),
		)
		.test_support()
		.into_any_element()
}
