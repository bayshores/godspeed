//! Warm-paper Document Preview Sheet inside the right column `File` tab (`368 px` wide at the usual text size):
//! truncated filename + `28x28` close key, `< cur / total >` pager + `Enlarge` + `Print` (a PDF) +
//! `Show in Finder`,
//! multi-page warm-paper PDF cards with `110 ms` citation hover-tether header illumination, plus
//! Markdown, text/code, image, and binary fallbacks.

use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, ImageSource, ScrollEvent, SharedString, TestSupportExt as _, Window, div, img, px};

use crate::derive::lesson_dock::{PageMarks, PageSpot};
use crate::kit::choice::{ChoiceOption, segmented};
use crate::os::open::file_browser_name;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::lesson::figure::quoted_mark;
use crate::kit::lesson::figure_image::{PictureState, inked_image, inked_image_state};
use crate::kit::one_window::file_place::FilePlace;
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::scroll_edges::with_edge_fades;
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, TipPlace, Words};
use crate::kit::writing_row::OnPress;
use crate::kit::{ctl, reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::look::tokens::hex;
use crate::motion::{self, Travel};
use crate::pages::files::FilesPage;
use crate::pages::space_files::copy_with_notice;
use crate::reading::TeacherText;
use crate::records::Read;
use crate::records::files::FilePreviewData;

pub(crate) const PAGE: &str = "ow-file";

/// Callback invoked when the learner picks a 1-based PDF page in the right `File` viewer.
pub(crate) type OnPageChange = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// Inputs for rendering the warm-paper right-column `File` viewer.
pub(crate) struct RightFileData<'a> {
	pub(crate) file_id: SharedString,
	pub(crate) name: SharedString,
	pub(crate) files_page: &'a Entity<FilesPage>,
	/// Cited page currently hovered in the chat stream (`110 ms` header bar tether illumination).
	pub(crate) hovered_citation_page: Option<usize>,
	/// The page the opened source mark cites, and where the words it quotes stand on it.
	pub(crate) quoted: Option<PageMarks>,
	pub(crate) place: &'a Rc<FilePlace>,
	pub(crate) on_close: OnPress,
	pub(crate) on_page: OnPageChange,
	pub(crate) on_enlarge: Option<OnPress>,
	pub(crate) on_print: OnPress,
	pub(crate) on_reveal: OnPress,
}

struct FileSnapshot {
	preview: Option<Read<FilePreviewData>>,
	md_raw: bool,
	md_view: Option<Entity<TeacherText>>,
	pdf_page: usize,
	pdf_pages: Vec<(usize, Arc<[u8]>)>,
	pdf_error: Option<SharedString>,
	action_error: Option<SharedString>,
	printing: bool,
}

/// Renders the warm-paper right-column `File` sheet (`reg("ow-file:view")`).
pub(crate) fn right_file_view(
	file: &RightFileData<'_>,
	space_color: Option<usize>,
	scrollable: bool,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let snap = read_snapshot(file.files_page, &file.file_id, cx);
	let pdf_info = match &snap.preview {
		Some(Read::Ready(FilePreviewData::Pdf { page_count, .. })) => Some((snap.pdf_page, (*page_count).max(1))),
		_ => None,
	};
	let can_enlarge = matches!(
		snap.preview,
		Some(Read::Ready(FilePreviewData::Pdf { .. } | FilePreviewData::Image { .. }))
	);

	let header = document_head(file, pdf_info, (can_enlarge, snap.printing), cx);
	let err_banner = snap.action_error.clone().map(|msg| {
		div()
			.w_full()
			.px(px(14.))
			.pb(px(6.))
			.child(Words::new(msg, Role::Ui, cx.look().tokens.error_ink()).named(PAGE, "action-error").wraps())
	});

	// The parts are the view's own children, so it can go to one of them. Any other kind of file is
	// one part.
	let shown = pdf_info.map_or_else(|| vec![1], |(_, total)| shown_pages(&snap, file.hovered_citation_page, total));
	let parts = preview_body(file, &snap, &shown, space_color, window, cx).into_iter().map(|part| div().w_full().flex_none().child(part));
	let sheet_bg = cx.look().tokens.surface.sheet;
	let body: AnyElement = if scrollable {
		let ready = matches!(snap.preview, Some(Read::Ready(_)));
		if ready {
			let at = shown.iter().position(|page| *page == snap.pdf_page).unwrap_or(0);
			// A strip is no page yet: the view waits for the page itself before it measures.
			let full = |page: &usize| *page == snap.pdf_page || snap.pdf_pages.iter().any(|(drawn, _)| drawn == page);
			let pages = shown.iter().map(|page| Some(*page).filter(full)).collect();
			file.place.settle((&file.file_id, file.hovered_citation_page), (pages, at), window, cx);
		}
		let (laid, wheeled) = (file.place.clone(), file.place.clone());
		let scroller = div()
			.on_children_prepainted(move |_, _, _| laid.laid())
			.id(reg_fills("scroll:ow-file:body", "scrolls document pages to the foot"))
			.flex_1()
			.min_h_0()
			.w_full()
			.flex()
			.flex_col()
			.gap(px(10.))
			.overflow_y_scroll()
			.track_scroll(&file.place.scroll)
			// A file still loading has nothing to scroll, so a wheel then is no answer to its page.
			.when(ready, |scroller| scroller.on_scroll(move |_: &ScrollEvent, _, _| wheeled.wheeled()))
			// The scrollbar's gutter is the room on the right.
			.pl(px(12.))
			.pb(px(16.))
			.children(parts)
			.test_support();
		with_edge_fades(scroller, &file.place.scroll, sheet_bg).flex_1().min_h_0().into_any_element()
	} else {
		div()
			.id(reg_fills("ow-file:body", "scrolls document pages to the foot"))
			.w_full()
			.flex()
			.flex_col()
			.gap(px(10.))
			.px(px(12.))
			.pb(px(16.))
			.children(parts)
			.test_support()
			.into_any_element()
	};

	let view = sheet(cx)
		.id(reg("ow-file:view"))
		.w_full()
		.min_w_0()
		.flex()
		.flex_col()
		.overflow_hidden()
		.child(header)
		.children(err_banner)
		.child(body)
		.test_support();

	if scrollable {
		view.size_full().min_h_0().into_any_element()
	} else {
		view.into_any_element()
	}
}

fn read_snapshot(files_page: &Entity<FilesPage>, file_id: &SharedString, cx: &App) -> FileSnapshot {
	let state = files_page.read(cx);
	let matches_target = state.preview_target.as_ref() == Some(file_id);
	let mut pdf_pages: Vec<(usize, Arc<[u8]>)> = state
		.preview_pdf_pages
		.iter()
		.filter(|((id, _), _)| id == file_id)
		.map(|((_, p), bytes)| (*p, bytes.clone()))
		.collect();
	pdf_pages.sort_by_key(|(p, _)| *p);
	FileSnapshot {
		preview: if matches_target { state.preview.clone() } else { None },
		md_raw: state.preview_md_raw,
		md_view: if matches_target { state.preview_md_view.clone() } else { None },
		pdf_page: state.preview_pdf_page,
		pdf_pages,
		pdf_error: if matches_target { state.preview_pdf_error.clone() } else { None },
		action_error: state.error.clone(),
		printing: state.printing,
	}
}

fn document_head(file: &RightFileData<'_>, pdf_info: Option<(usize, usize)>, (can_enlarge, printing): (bool, bool), cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;

	let on_close = file.on_close.clone();
	let close_btn = keys::close("ow-right", "file-close", cx).tip("Close file").aria_label("Close file").on_click(move |_, window, cx| on_close(window, cx));

	let title_row = h_flex()
		.w_full()
		.items_center()
		.justify_between()
		.gap(px(8.))
		.child(
			div()
				.id(reg("ow-file:name"))
				.flex_1()
				.min_w_0()
				.flex()
				.child(Words::new(file.name.clone(), Role::Ui, tokens.text.one).medium().named(PAGE, "title").cut().tip_place(TipPlace::AboveWithin))
				.test_support(),
		)
		.child(close_btn);

	let pager = pdf_info.map(|(cur, total)| {
		let on_prev = file.on_page.clone();
		let on_next = file.on_page.clone();
		let prev = Key::new(ctl(PAGE, "prev-page"), KeyKind::Tile)
			.size(tokens.size.key)
			.justify_center()
			.disabled(cur <= 1)
			.tip("Previous page")
			.child(PixelIcon::new(PixelGlyph::Chevron).rotate(180).size(px(12.)).color(tokens.text.one))
			.on_click(move |_, window, cx| on_prev(cur.saturating_sub(1), window, cx));
		let next = Key::new(ctl(PAGE, "next-page"), KeyKind::Tile)
			.size(tokens.size.key)
			.justify_center()
			.disabled(cur >= total)
			.tip("Next page")
			.child(PixelIcon::new(PixelGlyph::Chevron).size(px(12.)).color(tokens.text.one))
			.on_click(move |_, window, cx| on_next(cur + 1, window, cx));
		h_flex()
			.flex_none()
			.items_center()
			.gap(px(4.))
			.child(prev)
			.child(Words::new(format!("{cur} / {total}"), Role::Count, tokens.text.two).named(PAGE, "page-count"))
			.child(next)
	});

	let enlarge_btn = file.on_enlarge.as_ref().filter(|_| can_enlarge).map(|cb| {
		let on_enlarge = cb.clone();
		Key::new(ctl(PAGE, "enlarge"), KeyKind::Tile)
			.aria_label("Enlarge")
			.h(tokens.size.key)
			.px(px(14.))
			.gap(px(8.))
			.child(Icon::new(IconName::Maximize).size(px(12.)).text_color(tokens.text.two))
			.child(Words::new("Enlarge", Role::Key, tokens.text.one).named(PAGE, "enlarge"))
			.on_click(move |_, window, cx| on_enlarge(window, cx))
	});

	// Shown for a PDF only.
	let print_btn = pdf_info.map(|_| {
		let on_print = file.on_print.clone();
		keys::plain(PAGE, "print", "Print", cx).disabled(printing).on_click(move |_, window, cx| on_print(window, cx))
	});

	let on_reveal = file.on_reveal.clone();
	let browser = file_browser_name();
	let reveal_btn = keys::plain(PAGE, "reveal", format!("Show in {browser}"), cx).on_click(move |_, window, cx| on_reveal(window, cx));

	let controls = h_flex()
		.w_full()
		.flex_wrap()
		.items_center()
		.justify_between()
		.gap(px(6.))
		.children(pager)
		.child(h_flex().flex_none().flex_wrap().items_center().gap(px(6.)).children(enlarge_btn).children(print_btn).child(reveal_btn));

	v_flex()
		.id(reg("ow-file:header"))
		.w_full()
		.flex_none()
		.px(px(12.))
		.pt(px(12.))
		.pb(px(10.))
		.gap(px(8.))
		.child(title_row)
		.child(controls)
		.test_support()
		.into_any_element()
}

/// What the pane shows of the file, top to bottom: a card for each of a PDF's `shown` pages, or one
/// part.
fn preview_body(
	file: &RightFileData<'_>,
	snap: &FileSnapshot,
	shown: &[usize],
	space_color: Option<usize>,
	window: &mut Window,
	cx: &mut App,
) -> Vec<AnyElement> {
	let part = match &snap.preview {
		None | Some(Read::Waiting { .. }) => loading_line(cx),
		Some(Read::Failed(why)) => {
			let retry_page = file.files_page.clone();
			let tokens = &cx.look().tokens;
			let retry = keys::plain(PAGE, "retry", "Try again", cx).on_click(move |_, _, cx| retry_page.update(cx, FilesPage::retry_preview));
			well_box(cx)
				.flex()
				.flex_col()
				.gap(px(10.))
				.child(Words::new(why.clone(), Role::Ui, tokens.error_ink()).named(PAGE, "error").wraps())
				.child(h_flex().child(retry))
				.into_any_element()
		}
		Some(Read::Ready(FilePreviewData::Pdf { name, aspect, .. })) => {
			return pdf_cards(file, snap, (name.as_ref(), *aspect), shown, space_color, window, cx);
		}
		Some(Read::Ready(FilePreviewData::Markdown { text, .. })) => {
			markdown_card(file.files_page, text.clone(), snap.md_raw, snap.md_view.clone(), window, cx)
		}
		Some(Read::Ready(FilePreviewData::Text { text, .. })) => text_card(file.files_page, text.clone(), cx),
		Some(Read::Ready(FilePreviewData::Image { bytes, .. })) => image_card(inked_image_state(bytes, true, cx), cx),
		Some(Read::Ready(FilePreviewData::Binary { reason, .. })) => well_box(cx)
			.id(reg("ow-file:binary"))
			.child(Words::new(reason.clone(), Role::Body, cx.look().tokens.text.two).named(PAGE, "binary").wraps())
			.test_support()
			.into_any_element(),
	};
	vec![part]
}

/// The pages of a PDF of `total` pages that have a card, in order: the current one, those already
/// drawn, and the one a pointed-at citation names.
fn shown_pages(snap: &FileSnapshot, hovered: Option<usize>, total: usize) -> Vec<usize> {
	let others = snap.pdf_pages.iter().map(|(page, _)| *page).chain(hovered).filter(|page| (1..=total).contains(page));
	std::iter::once(snap.pdf_page).chain(others).collect::<BTreeSet<_>>().into_iter().collect()
}

fn pdf_cards(
	file: &RightFileData<'_>,
	snap: &FileSnapshot,
	(name, aspect): (&str, f32),
	shown: &[usize],
	space_color: Option<usize>,
	window: &mut Window,
	cx: &mut App,
) -> Vec<AnyElement> {
	let cur = snap.pdf_page;
	let is_slides = aspect > 1.05;
	shown
		.iter()
		.map(|&page_num| {
			let bytes = snap.pdf_pages.iter().find(|(p, _)| *p == page_num).map(|(_, b)| b);
			let err = (page_num == cur).then_some(snap.pdf_error.as_deref()).flatten();
			let tethered = file.hovered_citation_page == Some(page_num);
			let quoted = file.quoted.as_ref().filter(|(page, _)| *page == page_num).map(|(_, boxes)| boxes.as_slice()).unwrap_or_default();
			warm_paper_page_card(
				(name, page_num, is_slides, aspect, quoted),
				(bytes, err, page_num == cur, tethered),
				space_color,
				&file.on_page,
				window,
				cx,
			)
		})
		.collect()
}

fn warm_paper_page_card(
	(name, page_num, is_slides, aspect, quoted): (&str, usize, bool, f32, &[PageSpot]),
	(bytes, pdf_error, is_current, tethered): (Option<&Arc<[u8]>>, Option<&str>, bool, bool),
	space_color: Option<usize>,
	on_page: &OnPageChange,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let hover_mv = cx.look().moves.hover.enter;
	let tether_t = window.with_element_namespace(format!("ow-file-tether:{page_num}"), |window| {
		motion::to("tether", if tethered { 1. } else { 0. }, hover_mv, Travel::Tone, window, cx)
	});
	let picture = bytes.and_then(|raw| inked_image(raw, true, cx));
	let tokens = &cx.look().tokens;
	let (paper_bg, strip_bg, paper_ink, paper_muted) = (hex(0xe8e4da), hex(0xdcd7cb), hex(0x1e1d1a), hex(0x4c4a43));
	let accent = space_color.map_or(tokens.surface.highlight, |i| tokens.spaces[i % tokens.spaces.len()].fill);
	let head_bg = strip_bg.blend(accent.opacity(0.32 * tether_t));
	let label = if is_slides { format!("Slide {page_num}") } else { format!("Page {page_num}") };
	let radius = tokens.radius.row;

	let head_bar = h_flex()
		.id(reg(&format!("ow-file:page-head-{page_num}")))
		.w_full()
		.min_h(px(28.))
		.px(px(10.))
		.rounded_t(radius)
		.bg(head_bg)
		.items_center()
		.justify_between()
		.child(Words::new(label, Role::Count, paper_ink).named(PAGE, &format!("page-label-{page_num}")))
		.test_support();

	let body: AnyElement = if let Some(picture) = picture {
		let natural = picture.size(0);
		let page_aspect = if natural.width.0 > 0 && natural.height.0 > 0 {
			(natural.width.0 as f32 / natural.height.0 as f32).clamp(0.4, 2.5)
		} else {
			aspect.clamp(0.4, 2.5)
		};
		div()
			.id(reg(&format!("ow-file:pdf-page-{page_num}")))
			.relative()
			.w_full()
			.aspect_ratio(page_aspect)
			.overflow_hidden()
			.rounded_b(radius)
			.child(img(ImageSource::Render(picture)).size_full())
			.children(quoted.iter().map(|at| quoted_mark(*at, cx)))
			.test_support()
			.into_any_element()
	} else if let Some(err) = pdf_error {
		div()
			.w_full()
			.p(px(14.))
			.child(Words::new(err.to_owned(), Role::Ui, tokens.error_ink()).named(PAGE, "pdf-error").wraps())
			.into_any_element()
	} else {
		// As tall as the page will be, so the pages under it do not move as it lands. A page only
		// pointed at is a strip, which does not push the page being read away.
		div()
			.w_full()
			.when(is_current, |wait| wait.aspect_ratio(aspect.clamp(0.4, 2.5)))
			.px(px(14.))
			.py(px(20.))
			.flex()
			.justify_center()
			.child(Words::new(format!("{name}, page {page_num}"), Role::Ui, paper_muted).named(PAGE, &format!("pdf-wait-{page_num}")).wraps())
			.into_any_element()
	};

	let card = v_flex()
		.w_full()
		.rounded(radius)
		.bg(paper_bg)
		.overflow_hidden()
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

/// The line that stands for a file still on its way.
fn loading_line(cx: &App) -> AnyElement {
	div()
		.w_full()
		.py(px(36.))
		.flex()
		.justify_center()
		.child(Words::new("Loading preview…", Role::Ui, cx.look().tokens.text.two).named(PAGE, "loading"))
		.into_any_element()
}

/// The picture file's card. Its decode is part of the same wait as the file's read, so the loading
/// line stays until the picture is there.
fn image_card(picture: PictureState, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let content: AnyElement = match picture {
		PictureState::Pending => return loading_line(cx),
		PictureState::Ready(picture) => img(ImageSource::Render(picture)).max_w(px(320.)).max_h(px(440.)).rounded(tokens.radius.row).into_any_element(),
		PictureState::Failed => Words::new("Couldn't decode this image.", Role::Ui, tokens.text.two).named(PAGE, "img-err").into_any_element(),
	};
	div()
		.id(reg("ow-file:image"))
		.w_full()
		.flex()
		.justify_center()
		.p(px(12.))
		.rounded(tokens.radius.raised)
		.bg(tokens.surface.well)
		.child(content)
		.test_support()
		.into_any_element()
}

fn well_box(cx: &App) -> gpui_kit::Div {
	let tokens = &cx.look().tokens;
	div().w_full().p(px(14.)).rounded(tokens.radius.raised).bg(tokens.surface.well)
}

fn copy_text_button(files_page: &Entity<FilesPage>, copy_src: SharedString, cx: &App) -> Key {
	let p_copy = files_page.clone();
	keys::plain(PAGE, "copy-text", "Copy text", cx).on_click(move |_, _, cx| {
		let frame = p_copy.read(cx).frame.clone();
		copy_with_notice(&frame, copy_src.to_string(), "Copied text".into(), cx);
	})
}

fn markdown_card(
	files_page: &Entity<FilesPage>,
	text: SharedString,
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
	let copy_btn = copy_text_button(files_page, text.clone(), cx);
	let body: AnyElement = if !md_raw
		&& let Some(view) = md_view
	{
		well_box(cx).child(view).into_any_element()
	} else {
		well_box(cx)
			.child(Words::new(text, Role::Code, cx.look().tokens.text.one).named(PAGE, "raw-text").wraps())
			.into_any_element()
	};
	v_flex()
		.id(reg("ow-file:markdown"))
		.w_full()
		.gap(px(10.))
		.child(h_flex().w_full().flex_wrap().items_center().justify_between().gap(px(8.)).child(toggle).child(copy_btn))
		.child(body)
		.test_support()
		.into_any_element()
}

fn text_card(files_page: &Entity<FilesPage>, text: SharedString, cx: &App) -> AnyElement {
	let copy_btn = copy_text_button(files_page, text.clone(), cx);
	v_flex()
		.id(reg("ow-file:text"))
		.w_full()
		.gap(px(10.))
		.child(h_flex().w_full().justify_end().child(copy_btn))
		.child(well_box(cx).child(Words::new(text, Role::Code, cx.look().tokens.text.one).named(PAGE, "text-body").wraps()))
		.test_support()
		.into_any_element()
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
	use gpui_kit::test::TestWindowExt as _;
	use gpui_kit::{Context, ElementId, Render, size};

	use super::*;
	use crate::headless;

	struct Card(PictureState);

	impl Render for Card {
		fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
			div().size_full().child(image_card(self.0.clone(), cx))
		}
	}

	#[test]
	fn a_picture_file_still_decoding_shows_the_loading_line_and_only_a_broken_one_the_error() {
		for (picture, shown, other) in [(PictureState::Pending, "loading", "img-err"), (PictureState::Failed, "img-err", "loading")] {
			let mut cx = headless::context();
			let (window, _) = headless::open(&mut cx, size(px(400.), px(300.)), |_, cx| cx.new(|_| Card(picture)));
			let mut shows = |thing: &str| {
				cx.update_window(window, |_, window, cx| {
					window.render_frame(cx);
					window.try_find(ElementId::Name(format!("txt:{PAGE}:{thing}").into())).is_some()
				})
				.unwrap()
			};
			assert!(shows(shown), "{shown} is not shown");
			assert!(!shows(other), "{other} shows too");
		}
	}
}
