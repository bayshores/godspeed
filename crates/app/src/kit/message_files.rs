//! The learner's files under their message in a chat: pictures as thumbnails, a click showing one
//! full size over the window, and PDFs as chips, a click opening the file in the computer's PDF app.

use std::sync::Arc;

use gpui_kit::base::Dialog;
use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, MouseButton, ObjectFit, RenderImage, SharedString, TestSupportExt as _, Window, div, img, px};

use super::ctl;
use super::dialog::{self, Open};
use super::glass::scaled;
use super::keys::{Key, KeyKind};
use super::lesson::{figure_image, foot::PAGE};
use super::pixel;
use super::press::{self, Hold};
use super::title_strip;
use super::words::{Role, Words};
use crate::derive::learner_files::LearnerFile;
use crate::look::ActiveLook as _;
use crate::pages::lesson::LessonPage;

/// A thumbnail's tallest picture, inside its 4 px well.
const THUMB_H: f32 = 212.;
const CHIP_MAX_W: f32 = 256.;

#[derive(Clone)]
struct FullPicture {
	image: Arc<RenderImage>,
	open: Open,
}

/// The row of `files` under the message `at` of the chat `page`, or None without files.
pub(crate) fn message_files(page: &Entity<LessonPage>, at: usize, files: &[LearnerFile], window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	if files.is_empty() {
		return None;
	}
	let full = window.use_keyed_state(ElementId::Name(format!("{PAGE}:files-{at}:full").into()), cx, |_, _| None::<FullPicture>);
	let pictures = files.iter().filter(|file| matches!(file, LearnerFile::Picture(_))).count();
	let mut nth = 0;
	let items: Vec<AnyElement> = files
		.iter()
		.enumerate()
		.map(|(n, file)| match file {
			LearnerFile::Picture(bytes) => {
				nth += 1;
				let label = if pictures > 1 { format!("Open picture {nth}") } else { "Open the picture".to_owned() };
				thumbnail((at, n), label, bytes, &full, cx)
			}
			LearnerFile::Pdf { name, path } => pdf_chip(page, (at, n), name, path, cx),
		})
		.collect();
	let overlay = full_picture(&full, window, cx);
	Some(h_flex().w_full().flex_wrap().items_start().gap(px(8.)).children(items).children(overlay).into_any_element())
}

fn thumbnail((at, n): (usize, usize), label: String, bytes: &Arc<[u8]>, full: &Entity<Option<FullPicture>>, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (well, ink) = (tokens.surface.well, tokens.text.two);
	let image = match figure_image::inked_image_state(bytes, true, cx) {
		figure_image::PictureState::Ready(image) => image,
		figure_image::PictureState::Pending => {
			return div().relative().w(px(THUMB_H)).h(px(THUMB_H)).p(px(4.)).child(pixel::notched_backdrop(well, None)).into_any_element();
		}
		figure_image::PictureState::Failed => {
			return Words::new("This picture can't be shown.", Role::Small, ink).named(PAGE, &format!("msg-picture-{at}-{n}")).into_any_element();
		}
	};
	let natural = image.size(0);
	let (w, h) = (natural.width.0 as f32, natural.height.0 as f32);
	let scale = if h > THUMB_H { THUMB_H / h } else { 1. };
	let (full, shown) = (full.clone(), image.clone());
	Key::new(ctl(PAGE, &format!("msg-picture-{at}-{n}")), KeyKind::Row)
		.aria_label(label)
		.relative()
		.p(px(4.))
		.child(pixel::notched_backdrop(well, None))
		.child(img(image).w(px(w * scale)).h(px(h * scale)).max_w_full().object_fit(ObjectFit::Contain))
		.white_wash(|tone| pixel::notched_backdrop(tone, None))
		.on_click(move |_, window, cx| {
			let back_to = window.focused(cx).unwrap_or_else(|| cx.focus_handle());
			let open = Open::new(back_to, window, cx);
			full.update(cx, |full, cx| {
				*full = Some(FullPicture { image: shown.clone(), open });
				cx.notify();
			});
		})
		.into_any_element()
}

fn pdf_chip(page: &Entity<LessonPage>, (at, n): (usize, usize), name: &SharedString, path: &SharedString, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let thing = format!("msg-pdf-{at}-{n}");
	let (page, path) = (page.clone(), path.clone());
	Key::new(ctl(PAGE, &thing), KeyKind::Row)
		.relative()
		.min_h(cx.look().tokens.size.key)
		.max_w(px(CHIP_MAX_W))
		.px(px(12.))
		.py(px(4.))
		.items_center()
		.disabled(path.is_empty())
		.tip(name.clone())
		.child(pixel::notched_backdrop(tokens.surface.well, None))
		.child(Words::new(name.clone(), Role::Ui, tokens.text.one).named(PAGE, &thing).cut())
		.on_click(move |_, _, cx| page.update(cx, |page, cx| page.open_sent_pdf(&path, cx)))
		.into_any_element()
}

/// One picture full size over the whole window; a click or Esc closes it.
fn full_picture(full: &Entity<Option<FullPicture>>, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let shown = full.read(cx).clone()?;
	if shown.open.gone(window, cx) {
		full.update(cx, |full, _| *full = None);
		return None;
	}
	let fade = shown.open.shown(window, cx);
	let room = window.viewport_size();
	let close = {
		let full = full.clone();
		move |window: &mut Window, cx: &mut App| {
			full.update(cx, |full, cx| {
				if let Some(full) = full {
					full.open.close(window, cx);
				}
				cx.notify();
			});
		}
	};
	let on_backdrop = close.clone();
	let on_picture = close.clone();
	let strip_h = title_strip::covered_height(dialog::bar_height(cx), window);
	let backdrop = div()
		.size_full()
		.relative()
		.child(div().size_full().occlude().child(super::backdrop::veil(0.95 * fade)).on_mouse_down(MouseButton::Left, move |_, window, cx| {
			cx.stop_propagation();
			on_backdrop(window, cx);
		}))
		.when(strip_h > px(0.), |el| el.child(title_strip::strip(strip_h, true)));
	let picture_id = ElementId::Name("picture-overlay".into());
	let hold = Hold::new(&picture_id, window, cx);
	let held = hold.amount(window, cx);
	let veil = pixel::notched_backdrop(press::white(held, cx), None);
	let picture = div()
		.id(picture_id)
		.role(gpui_kit::Role::Button)
		.aria_label("Close the picture")
		.cursor_pointer()
		.opacity(fade)
		// A press that lands on the picture is not a press outside it; the release closes it, so the squeeze is seen.
		.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
		.on_click(move |_, window, cx| on_picture(window, cx))
		.child(scaled(div().relative().child(img(shown.image).max_w(room.width - px(64.)).max_h(room.height - px(64.)).object_fit(ObjectFit::Contain)).child(veil), press::scale(held, cx)))
		.test_support();
	let picture = hold.wire(picture);
	Some(dialog::host(
		Dialog::new(cx)
			.focus_handle(shown.open.keys())
			.accessibility_label("Picture")
			.close_on_escape(true)
			.dismiss_below_y(strip_h)
			.on_ok(|_, _, _| false)
			.backdrop(backdrop)
			.popup(picture)
			.on_open_change(move |opened, _, window, cx| {
				if !opened {
					close(window, cx);
				}
			}),
	))
}
