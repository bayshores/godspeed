//! Warm-paper Document Preview Sheet inside the right column `File` tab (`368 px` wide at the usual text size):
//! truncated filename + `28x28` close key, `< cur / total >` pager + `Enlarge` + `Print` (a PDF) +
//! `Show in Finder`,
//! multi-page warm-paper PDF cards with `110 ms` citation hover-tether header illumination, plus
//! Markdown, text/code, image, and binary fallbacks.

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, Entity, ImageSource, KeyDownEvent, ScrollHandle, SharedString, Subscription, TestSupportExt as _, Window, div, img, px};

use super::right_file_pdf::pdf_pages_stack;
use crate::kit::choice::{ChoiceOption, segmented};
use crate::kit::field;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::lesson::figure_image::inked_image;
use crate::kit::menu::{self, MenuEnd, MenuItem};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::popup;
use crate::kit::scroll_edges::{SCROLL_GUTTER, SCROLL_TRACK, under_panel_fades};
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, TipPlace, Words};
use crate::kit::writing_row::OnPress;
use crate::kit::{ctl, reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::os::open::file_browser_name;
use crate::pages::files::FilesPage;
use crate::pages::space_files::copy_with_notice;
use crate::reading::TeacherText;
use crate::records::Read;
use crate::records::files::FilePreviewData;
use crate::view_state::PdfViewMode;

pub(crate) const PAGE: &str = "ow-file";
const PDF_VIEW_MODE_POPUP: &str = "ow-file-view-mode";

/// Callback invoked when the learner picks a 1-based PDF page in the right `File` viewer.
pub(crate) type OnPageChange = Rc<dyn Fn(usize, &mut Window, &mut App)>;
/// Callback invoked when the learner switches between Single page and Continuous PDF modes.
pub(crate) type OnViewModeChange = Rc<dyn Fn(PdfViewMode, &mut Window, &mut App)>;
/// Callback invoked when the learner enlarges the open file (or a specific 1-based PDF page).
pub(crate) type OnEnlarge = Rc<dyn Fn(Option<usize>, &mut Window, &mut App)>;

/// Inputs for rendering the warm-paper right-column `File` viewer.
pub(crate) struct RightFileData<'a> {
	pub(crate) file_id: SharedString,
	pub(crate) name: SharedString,
	pub(crate) page: usize,
	pub(crate) view_mode: PdfViewMode,
	pub(crate) files_page: &'a Entity<FilesPage>,
	/// Cited page currently hovered in the chat stream (`110 ms` header bar tether illumination).
	pub(crate) hovered_citation_page: Option<usize>,
	pub(crate) body_scroll: &'a ScrollHandle,
	pub(crate) on_close: OnPress,
	pub(crate) on_page: OnPageChange,
	pub(crate) on_view_mode: OnViewModeChange,
	pub(crate) on_enlarge: Option<OnEnlarge>,
	pub(crate) on_print: OnPress,
	pub(crate) on_reveal: OnPress,
}

pub(super) struct FileSnapshot {
	preview: Option<Read<FilePreviewData>>,
	md_raw: bool,
	md_view: Option<Entity<TeacherText>>,
	pub(super) pdf_pages: Vec<(usize, Arc<[u8]>)>,
	pub(super) pdf_error: Option<SharedString>,
	pub(super) pdf_loading: bool,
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
	let snap = read_snapshot(file.files_page, &file.file_id, file.page.max(1), cx);
	let pdf_info = match &snap.preview {
		Some(Read::Ready(FilePreviewData::Pdf { page_count, .. })) => {
			let total = (*page_count).max(1);
			Some((file.page.clamp(1, total), total))
		}
		_ => None,
	};
	let can_enlarge = matches!(
		snap.preview,
		Some(Read::Ready(FilePreviewData::Pdf { .. } | FilePreviewData::Image { .. }))
	);

	let header = document_head(file, pdf_info, (can_enlarge, snap.printing), window, cx);
	let err_banner = snap.action_error.clone().map(|msg| {
		div()
			.w_full()
			.px(px(14.))
			.pb(px(6.))
			.child(Words::new(msg, Role::Ui, cx.look().tokens.error_ink()).named(PAGE, "action-error").wraps())
	});

	let content = preview_body(file, &snap, space_color, window, cx);
	let body: AnyElement = if scrollable {
		let scroller = div()
			.id(reg_fills("scroll:ow-file:body", "scrolls document pages to the foot"))
			.flex_1()
			.min_w_0()
			.min_h_0()
			.overflow_y_scroll()
			.track_scroll(file.body_scroll)
			.pl(px(12.))
			.pt(px(12.))
			.pb(px(16.))
			.child(content)
			.test_support();
		let gutter = div()
			.id(reg(SCROLL_TRACK))
			.relative()
			.flex_none()
			.w(px(SCROLL_GUTTER))
			.vertical_scrollbar(file.body_scroll)
			.test_support();
		let row = div().flex().flex_row().flex_1().min_h_0().child(scroller).child(gutter);
		under_panel_fades(row, file.body_scroll).flex_1().min_h_0().mb(px(12.)).into_any_element()
	} else {
		div()
			.id(reg_fills("ow-file:body", "scrolls document pages to the foot"))
			.w_full()
			.px(px(12.))
			.pb(px(16.))
			.child(content)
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

fn read_snapshot(files_page: &Entity<FilesPage>, file_id: &SharedString, page: usize, cx: &App) -> FileSnapshot {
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
		pdf_pages,
		pdf_error: if matches_target { state.preview_pdf_error.clone() } else { None },
		pdf_loading: matches_target && state.is_pdf_page_loading(file_id, page),
		action_error: state.error.clone(),
		printing: state.printing,
	}
}

fn document_head(
	file: &RightFileData<'_>,
	pdf_info: Option<(usize, usize)>,
	(can_enlarge, printing): (bool, bool),
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	// Shown for a PDF only.
	let pager = pdf_info.map(|(cur, total)| pdf_pager(cur, total, &file.on_page, window, cx));
	let view_mode_btn = pdf_info.map(|_| pdf_view_mode_menu(file, window, cx));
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

	let enlarge_btn = file.on_enlarge.as_ref().filter(|_| can_enlarge).map(|cb| {
		let on_enlarge = cb.clone();
		Key::new(ctl(PAGE, "enlarge"), KeyKind::Tile)
			.size(tokens.size.key)
			.justify_center()
			.tip("Enlarge")
			.aria_label("Enlarge")
			.child(Icon::new(IconName::Maximize).size(px(14.)).text_color(tokens.text.one))
			.on_click(move |_, window, cx| on_enlarge(None, window, cx))
	});

	// Shown for a PDF only.
	let print_btn = pdf_info.map(|_| {
		let on_print = file.on_print.clone();
		Key::new(ctl(PAGE, "print"), KeyKind::Tile)
			.snug()
			.px(px(8.))
			.disabled(printing)
			.child(Words::new("Print", Role::Key, tokens.text.one).named(PAGE, "print"))
			.on_click(move |_, window, cx| on_print(window, cx))
	});

	let on_reveal = file.on_reveal.clone();
	let browser = file_browser_name();
	let reveal_btn = keys::plain(PAGE, "reveal", format!("Show in {browser}"), cx).on_click(move |_, window, cx| on_reveal(window, cx));

	let nav_row = pager.map(|pager| {
		h_flex()
			.w_full()
			.items_center()
			.justify_between()
			.gap(px(6.))
			.child(pager)
			.children(view_mode_btn)
	});
	let action_row = h_flex()
		.w_full()
		.flex_wrap()
		.items_center()
		.justify_between()
		.gap(px(6.))
		.child(
			h_flex()
				.min_w_0()
				.max_w_full()
				.flex_wrap()
				.items_center()
				.gap(px(6.))
				.children(enlarge_btn)
				.child(reveal_btn),
		)
		.children(print_btn);

	v_flex()
		.id(reg("ow-file:header"))
		.w_full()
		.flex_none()
		.px(px(12.))
		.pt(px(12.))
		.pb(px(10.))
		.gap(px(8.))
		.child(title_row)
		.children(nav_row)
		.child(action_row)
		.test_support()
		.into_any_element()
}

struct PageJumpState {
	editing: bool,
	input: Entity<InputState>,
	total: usize,
	on_page: Option<OnPageChange>,
	_sub: Subscription,
}

fn pdf_pager(cur: usize, total: usize, on_page: &OnPageChange, window: &mut Window, cx: &mut App) -> AnyElement {
	let parent = window.current_view();
	let jump = window.use_keyed_state("ow-file:page-jump", cx, |window, cx| {
		let input = cx.new(|cx| InputState::new(window, cx));
		let sub = cx.subscribe_in(&input, window, move |state: &mut PageJumpState, input, event: &InputEvent, window, cx| match event {
			InputEvent::PressEnter { .. } if state.editing => {
				state.editing = false;
				if let Ok(parsed) = input.read(cx).value().trim().parse::<usize>()
					&& parsed >= 1
					&& let Some(cb) = state.on_page.clone()
				{
					cb(parsed.clamp(1, state.total.max(1)), window, cx);
				}
				cx.notify();
				App::notify(cx, parent);
			}
			InputEvent::Blur if state.editing => {
				state.editing = false;
				cx.notify();
				App::notify(cx, parent);
			}
			_ => {}
		});
		PageJumpState { editing: false, input, total, on_page: None, _sub: sub }
	});
	jump.update(cx, |state, _| {
		state.total = total;
		state.on_page = Some(on_page.clone());
	});
	let (editing, input) = {
		let st = jump.read(cx);
		(st.editing, st.input.clone())
	};

	let center: AnyElement = if editing {
		let esc_jump = jump.clone();
		let field_box = div()
			.w(px(54.))
			.on_key_down(move |event: &KeyDownEvent, window, cx| {
				if event.keystroke.key == "escape" {
					cx.stop_propagation();
					window.prevent_default();
					esc_jump.update(cx, |st, cx| {
						st.editing = false;
						cx.notify();
					});
					window.blur(cx);
					cx.notify(parent);
				}
			})
			.child(field::field(PAGE, "page-jump-input", &input, None, window, cx));
		h_flex()
			.items_center()
			.gap(px(4.))
			.child(field_box)
			.child(Words::new(format!("/ {total}"), Role::Count, cx.look().tokens.text.two).named(PAGE, "page-total"))
			.into_any_element()
	} else {
		let edit_jump = jump.clone();
		let edit_input = input.clone();
		Key::new(ctl(PAGE, "page-jump"), KeyKind::Row)
			.h(cx.look().tokens.size.key)
			.px(px(6.))
			.tip("Jump to page")
			.aria_label("Jump to page")
			.child(Words::new(format!("{cur} / {total}"), Role::Count, cx.look().tokens.text.two).named(PAGE, "page-count"))
			.on_click(move |_, window, cx| {
				edit_jump.update(cx, |st, cx| {
					st.editing = true;
					cx.notify();
				});
				edit_input.update(cx, |inp, cx| {
					inp.set_value(cur.to_string(), window, cx);
					inp.focus(window, cx);
					inp.select_all(window, cx);
				});
				cx.notify(parent);
			})
			.into_any_element()
	};

	let tokens = &cx.look().tokens;
	let (on_prev, on_next) = (on_page.clone(), on_page.clone());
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
	h_flex().flex_none().items_center().gap(px(4.)).child(prev).child(center).child(next).into_any_element()
}

fn pdf_view_mode_menu(file: &RightFileData<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	let (ink, muted) = {
		let tokens = &cx.look().tokens;
		(tokens.text.one, tokens.text.two)
	};
	let open = popup::is_shown(PDF_VIEW_MODE_POPUP, cx);
	let trigger = Key::new(ctl(PAGE, "view-mode"), KeyKind::Tile)
		.h(cx.look().tokens.size.key)
		.px(px(12.))
		.gap(px(6.))
		.aria_expanded(open)
		.tip("PDF view mode")
		.child(Words::new("View", Role::Key, ink).named(PAGE, "view-mode"))
		.child(PixelIcon::new(PixelGlyph::Chevron).rotate(90).size(px(10.)).color(muted));
	let mode = file.view_mode;
	let on_mode = file.on_view_mode.clone();
	menu::menu_lazy(
		PDF_VIEW_MODE_POPUP,
		trigger,
		Anchor::TopRight,
		move |_| {
			let on_single = on_mode.clone();
			let on_cont = on_mode.clone();
			vec![
				MenuItem {
					id: "ow-file-view-single".into(),
					square: None,
					label: "Single page".into(),
					end: (mode == PdfViewMode::SinglePage).then_some(MenuEnd::Picked),
					danger: false,
					on_pick: Rc::new(move |window, cx| on_single(PdfViewMode::SinglePage, window, cx)),
				},
				MenuItem {
					id: "ow-file-view-continuous".into(),
					square: None,
					label: "Continuous".into(),
					end: (mode == PdfViewMode::Continuous).then_some(MenuEnd::Picked),
					danger: false,
					on_pick: Rc::new(move |window, cx| on_cont(PdfViewMode::Continuous, window, cx)),
				},
			]
		},
		window,
		cx,
	)
}

fn preview_body(
	file: &RightFileData<'_>,
	snap: &FileSnapshot,
	space_color: Option<usize>,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	match &snap.preview {
		None | Some(Read::Waiting { .. }) => div()
			.w_full()
			.py(px(36.))
			.flex()
			.justify_center()
			.child(Words::new("Loading preview...", Role::Ui, cx.look().tokens.text.two).named(PAGE, "loading"))
			.into_any_element(),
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
		Some(Read::Ready(FilePreviewData::Pdf { name, page_count, aspect })) => {
			pdf_pages_stack(file, snap, (name.as_ref(), *page_count, *aspect), space_color, window, cx)
		}
		Some(Read::Ready(FilePreviewData::Markdown { text, .. })) => {
			markdown_card(file.files_page, text.clone(), snap.md_raw, snap.md_view.clone(), window, cx)
		}
		Some(Read::Ready(FilePreviewData::Text { text, .. })) => text_card(file.files_page, text.clone(), cx),
		Some(Read::Ready(FilePreviewData::Image { bytes, .. })) => image_card(bytes, cx),
		Some(Read::Ready(FilePreviewData::Binary { reason, .. })) => well_box(cx)
			.id(reg("ow-file:binary"))
			.child(Words::new(reason.clone(), Role::Body, cx.look().tokens.text.two).named(PAGE, "binary").wraps())
			.test_support()
			.into_any_element(),
	}
}

fn image_card(bytes: &Arc<[u8]>, cx: &mut App) -> AnyElement {
	let picture = inked_image(bytes, true, cx);
	let tokens = &cx.look().tokens;
	let content: AnyElement = match picture {
		Some(picture) => img(ImageSource::Render(picture)).max_w(px(320.)).max_h(px(440.)).rounded(tokens.radius.row).into_any_element(),
		None => Words::new("Couldn't decode this image.", Role::Ui, tokens.text.two).named(PAGE, "img-err").into_any_element(),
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
