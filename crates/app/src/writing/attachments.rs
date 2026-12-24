//! Draft file attachments for the lesson writing box: validates files with `gs_core`'s
//! `attachment_refusal` and 5-file cap, base64-encodes bytes into `ChatAttachment`, builds image
//! thumbnails, and draws Quiet preview chips with Remove controls and inline refusal lines.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Image, ImageFormat, ImageSource, ObjectFit, SharedString, TestSupportExt as _, div, img, px};
use gs_base::base64;
use gs_core::messages::attachments::{ChatAttachment, MAX_ATTACHMENTS, TOO_MANY_REFUSAL, attachment_refusal, is_pdf_type};
use gs_services::turns::attachments::square_picture;

use crate::kit::keys;
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::reg;
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;

/// The side of a picture's chip, in points.
const THUMB: f32 = 36.;
/// The side of the small copy a chip draws, in pixels: sharp on a screen of 3 pixels to a point.
/// What is drawn stays decoded in memory, where a whole phone photo takes 50 MB.
const THUMB_PIXELS: u32 = 108;

/// One file read and base64-encoded off the UI thread, ready to land in `AttachmentTray`.
pub(crate) struct LoadedAttachment {
	pub(crate) attachment: ChatAttachment,
	pub(crate) preview: Option<Arc<Image>>,
}

/// Reads, validates, and base64-encodes `paths` up to `MAX_ATTACHMENTS` (intended to run on a
/// background thread so large PDFs/images never block the GPUI UI thread).
pub(crate) fn read_attachment_paths(paths: &[std::path::PathBuf], existing_count: usize) -> (Vec<LoadedAttachment>, Option<SharedString>) {
	let mut loaded = Vec::new();
	let mut refusal: Option<String> = None;
	for path in paths {
		let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file").to_owned();
		if existing_count + loaded.len() >= MAX_ATTACHMENTS {
			refusal = Some(TOO_MANY_REFUSAL.to_owned());
			break;
		}
		let size = std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
		if let Some(why) = attachment_refusal(&name, "", size) {
			refusal = Some(why);
			continue;
		}
		let bytes = match std::fs::read(path) {
			Ok(bytes) => bytes,
			Err(err) => {
				eprintln!("[attachments] couldn't read {}: {err}", path.display());
				refusal = Some(format!("Can't read {name}."));
				continue;
			}
		};
		if let Some(why) = attachment_refusal(&name, "", bytes.len() as u64) {
			refusal = Some(why);
			continue;
		}
		let mime = mime_for_path(path);
		let preview = if is_pdf_type(&mime) { None } else { preview_image(&bytes) };
		let data = base64::encode(&bytes);
		loaded.push(LoadedAttachment { attachment: ChatAttachment { name, mime_type: mime, data }, preview });
	}
	(loaded, refusal.map(SharedString::from))
}

/// One waiting file in the writing box, ready to send as a `ChatAttachment`.
#[derive(Clone)]
pub(crate) struct DraftAttachment {
	pub(crate) id: u64,
	pub(crate) attachment: ChatAttachment,
	pub(crate) preview: Option<Arc<Image>>,
}

/// The pictures and PDFs taken out of a box the learner left, which wait until they are back.
#[derive(Default)]
pub(crate) struct WaitingFiles {
	pub(crate) ready: Vec<DraftAttachment>,
	/// Those still being read as the learner left, or picked since, which are read on the way back.
	pub(crate) unread: Vec<PathBuf>,
}

impl WaitingFiles {
	pub(crate) fn is_empty(&self) -> bool {
		self.ready.is_empty() && self.unread.is_empty()
	}
}

/// Waiting attachments and the latest refusal line for one writing box.
#[derive(Default)]
pub(crate) struct AttachmentTray {
	files: Vec<DraftAttachment>,
	error: Option<SharedString>,
	next_id: u64,
}

impl AttachmentTray {
	pub(crate) fn is_empty(&self) -> bool {
		self.files.is_empty()
	}

	pub(crate) fn files(&self) -> &[DraftAttachment] {
		&self.files
	}

	pub(crate) fn error(&self) -> Option<&SharedString> {
		self.error.as_ref()
	}

	/// Reads and validates local file `paths`, adding accepted ones up to `MAX_ATTACHMENTS`.
	/// Returns the latest refusal message when any file was rejected.
	#[cfg(test)]
	pub(crate) fn add_paths(&mut self, paths: &[std::path::PathBuf]) -> Option<SharedString> {
		let (loaded, refusal) = read_attachment_paths(paths, self.files.len());
		self.apply_loaded(loaded, refusal)
	}

	/// Applies attachments read off the UI thread, respecting `MAX_ATTACHMENTS` even if multiple
	/// async batches land out of order.
	pub(crate) fn apply_loaded(&mut self, loaded: Vec<LoadedAttachment>, mut refusal: Option<SharedString>) -> Option<SharedString> {
		for item in loaded {
			if self.files.len() >= MAX_ATTACHMENTS {
				refusal = Some(SharedString::from(TOO_MANY_REFUSAL));
				break;
			}
			let id = self.next_id;
			self.next_id += 1;
			self.files.push(DraftAttachment { id, attachment: item.attachment, preview: item.preview });
		}
		self.error = refusal;
		self.error.clone()
	}

	/// Adds an image pasted from the clipboard (`ClipboardEntry::Image`). Its preview follows
	/// through `set_preview`, since making it takes too long for the window's thread.
	pub(crate) fn add_clipboard_image(&mut self, image: &Image) -> Option<SharedString> {
		if self.files.len() >= MAX_ATTACHMENTS {
			let msg = SharedString::from(TOO_MANY_REFUSAL);
			self.error = Some(msg.clone());
			return Some(msg);
		}
		let (ext, mime) = match image.format() {
			ImageFormat::Png => ("png", "image/png"),
			ImageFormat::Jpeg => ("jpg", "image/jpeg"),
			ImageFormat::Gif => ("gif", "image/gif"),
			ImageFormat::Webp => ("webp", "image/webp"),
			_ => ("png", "image/png"),
		};
		let bytes = image.bytes();
		let name = format!("pasted-{}.{ext}", self.next_id + 1);
		// Windows hands a screenshot over uncompressed, 32 MB for a 4K screen. Sending it shrinks it.
		let uncompressed = matches!(image.format(), ImageFormat::Bmp | ImageFormat::Tiff);
		if !uncompressed && let Some(why) = attachment_refusal(&name, mime, bytes.len() as u64) {
			let msg = SharedString::from(why);
			self.error = Some(msg.clone());
			return Some(msg);
		}
		let id = self.next_id;
		self.next_id += 1;
		let data = base64::encode(bytes);
		self.files.push(DraftAttachment { id, attachment: ChatAttachment { name, mime_type: mime.to_owned(), data }, preview: None });
		self.error = None;
		None
	}

	/// Gives the file `id` its preview, if the file still waits.
	pub(crate) fn set_preview(&mut self, id: u64, preview: Option<Arc<Image>>) {
		if let Some(file) = self.files.iter_mut().find(|file| file.id == id) {
			file.preview = preview;
		}
	}

	pub(crate) fn remove(&mut self, id: u64) {
		self.files.retain(|item| item.id != id);
		self.error = None;
	}

	/// Removes and returns all waiting files for sending.
	pub(crate) fn take_drafts(&mut self) -> Vec<DraftAttachment> {
		self.error = None;
		std::mem::take(&mut self.files)
	}

	/// Puts back files taken out before, ahead of any added since. They may come from another box, so
	/// each gets an id of this one: Remove takes out every file with its id. None is left out, even
	/// past `MAX_ATTACHMENTS`: the learner added each one and would not see which is gone.
	pub(crate) fn restore_drafts(&mut self, mut restored: Vec<DraftAttachment>) {
		for file in &mut restored {
			file.id = self.next_id;
			self.next_id += 1;
		}
		restored.append(&mut self.files);
		self.files = restored;
	}

	pub(crate) fn clear(&mut self) {
		self.files.clear();
		self.error = None;
	}
}

fn mime_for_path(path: &Path) -> String {
	let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
	match ext.as_str() {
		"png" => "image/png",
		"jpg" | "jpeg" => "image/jpeg",
		"gif" => "image/gif",
		"webp" => "image/webp",
		"pdf" => "application/pdf",
		_ => "application/octet-stream",
	}
	.to_owned()
}

/// The small copy of a picture its chip draws, None when it cannot be read.
pub(crate) fn preview_image(bytes: &[u8]) -> Option<Arc<Image>> {
	square_picture(bytes, THUMB_PIXELS).map(|png| Arc::new(Image::from_bytes(ImageFormat::Png, png)))
}

/// Renders the attachment preview chips and any refusal line above the writing box.
pub(crate) fn draw_tray(tray: &AttachmentTray, on_remove: impl Fn(u64, &mut App) + Clone + 'static, cx: &App) -> Option<AnyElement> {
	if tray.is_empty() && tray.error().is_none() {
		return None;
	}
	let tokens = &cx.look().tokens;
	let chips: Vec<AnyElement> = tray
		.files()
		.iter()
		.enumerate()
		.map(|(at, item)| {
			let pdf = is_pdf_type(&item.attachment.mime_type);
			let thumb: AnyElement = match (&item.preview, pdf) {
				(Some(image), false) => img(ImageSource::Image(image.clone()))
					.size(px(THUMB))
					.flex_none()
					.rounded(px(4.))
					.object_fit(ObjectFit::Cover)
					.into_any_element(),
				_ => div()
					.size(px(if pdf { 28. } else { THUMB }))
					.flex_none()
					.flex()
					.items_center()
					.justify_center()
					.rounded(px(4.))
					.bg(tokens.surface.track)
					.child(PixelIcon::new(PixelGlyph::File).size(px(12.)).color(tokens.text.two))
					.into_any_element(),
			};
			let remove = {
				let on_remove = on_remove.clone();
				let id = item.id;
				keys::quiet("lesson", &format!("remove-file-{at}"), "Remove", cx)
					.aria_label(format!("Remove, {}", item.attachment.name))
					.on_click(move |_, _, cx| on_remove(id, cx))
			};
			h_flex()
				.id(reg(&format!("lesson:draft-file-{at}")))
				.max_w(px(260.))
				.min_h(px(44.))
				.pl(if pdf { px(8.) } else { px(4.) })
				.pr(px(6.))
				.gap(px(8.))
				.items_center()
				.rounded(tokens.radius.row)
				.bg(tokens.surface.raised)
				.child(thumb)
				.child(div().flex_1().min_w_0().child(Words::new(item.attachment.name.clone(), Role::Ui, tokens.text.one).named("lesson", &format!("draft-name-{at}")).cut()))
				.child(remove)
				.test_support()
				.into_any_element()
		})
		.collect();

	let chip_row = (!chips.is_empty()).then(|| h_flex().w_full().flex_wrap().gap(px(8.)).children(chips));
	let err_line = tray.error().map(|err| Words::new(err.clone(), Role::Ui, tokens.error_ink()).named("lesson", "attachment-error").wraps());

	Some(
		v_flex()
			.id(reg("lesson:attachment-tray"))
			.w_full()
			.gap(px(6.))
			.children(chip_row)
			.children(err_line)
			.test_support()
			.into_any_element(),
	)
}

#[cfg(test)]
mod tests {
	use gs_base::ids;

	use super::*;

	fn write_temp(name: &str, bytes: &[u8]) -> std::path::PathBuf {
		let dir = std::env::temp_dir().join(format!("gs-attach-{}", ids::uuid()));
		std::fs::create_dir_all(&dir).unwrap();
		let path = dir.join(name);
		gs_base::fsx::write_atomic(&path, bytes, None).unwrap();
		path
	}

	#[test]
	fn a_file_too_big_is_refused_by_its_size_on_disk() {
		let pdf = write_temp("huge.pdf", b"%PDF-1.4\n");
		// Sparse: 40 MB on paper, no disk used.
		std::fs::File::options().write(true).open(&pdf).unwrap().set_len(40 * 1024 * 1024).unwrap();
		let mut tray = AttachmentTray::default();
		assert_eq!(tray.add_paths(std::slice::from_ref(&pdf)).as_deref(), Some("huge.pdf is too big. PDFs can be up to 30 MB."));
		assert!(tray.is_empty());
	}

	#[test]
	fn a_pasted_screenshot_is_refused_by_its_size_only_when_it_is_already_compressed() {
		// Four bytes a pixel, as Windows hands over the picture of a 4K screen.
		let screen = vec![0; 3840 * 2160 * 4 + 54];
		for (format, taken) in [(ImageFormat::Bmp, true), (ImageFormat::Tiff, true), (ImageFormat::Png, false)] {
			let mut tray = AttachmentTray::default();
			let refusal = tray.add_clipboard_image(&Image::from_bytes(format, screen.clone()));
			assert_eq!((refusal.is_none(), tray.files().len()), (taken, usize::from(taken)), "{format:?}: {refusal:?}");
		}
	}

	#[test]
	fn a_chip_keeps_a_small_copy_of_its_picture_and_not_the_whole_of_it() {
		let mut photo = Vec::new();
		image::DynamicImage::new_rgb8(1200, 800).write_to(&mut std::io::Cursor::new(&mut photo), image::ImageFormat::Jpeg).unwrap();
		let path = write_temp("photo.jpg", &photo);
		let mut tray = AttachmentTray::default();
		assert_eq!(tray.add_paths(std::slice::from_ref(&path)), None);
		let kept = tray.files()[0].preview.as_ref().expect("a picture has a preview");
		assert_eq!(image::load_from_memory(kept.bytes()).unwrap().width(), THUMB_PIXELS);
		assert_eq!(base64::decode(&tray.files()[0].attachment.data), photo, "what is sent is the whole photo");
		let _ = std::fs::remove_dir_all(path.parent().unwrap());
	}

	/// The box of a window opened again gets its files from the closed window's box.
	#[test]
	fn files_from_another_box_are_removed_one_at_a_time() {
		let png = write_temp("sketch.png", b"\x89PNG\r\n\x1a\n");
		let mut closed = AttachmentTray::default();
		assert_eq!(closed.add_paths(std::slice::from_ref(&png)), None);
		let mut tray = AttachmentTray::default();
		tray.restore_drafts(closed.take_drafts());
		assert_eq!(tray.add_paths(std::slice::from_ref(&png)), None);
		tray.remove(tray.files()[1].id);
		assert_eq!(tray.files().len(), 1, "Remove on the new file took the old one too");
		if let Some(parent) = png.parent() {
			let _ = std::fs::remove_dir_all(parent);
		}
	}

	/// A box filled again while its send was under way holds every file once that send is refused.
	#[test]
	fn files_put_back_beside_newer_ones_are_all_kept() {
		let png = write_temp("sketch.png", b"\x89PNG\r\n\x1a\n");
		let full = vec![png.clone(); MAX_ATTACHMENTS];
		let mut tray = AttachmentTray::default();
		assert_eq!(tray.add_paths(&full), None);
		let sent = tray.take_drafts();
		assert_eq!(tray.add_paths(&full), None);
		tray.restore_drafts(sent);
		assert_eq!(tray.files().len(), 2 * MAX_ATTACHMENTS, "a file was dropped without a word");
		assert_eq!(tray.add_paths(std::slice::from_ref(&png)).as_deref(), Some(TOO_MANY_REFUSAL));
		if let Some(parent) = png.parent() {
			let _ = std::fs::remove_dir_all(parent);
		}
	}

	#[test]
	fn tray_accepts_images_and_pdfs_and_enforces_five_file_cap_and_refusals() {
		let png = write_temp("sketch.png", b"\x89PNG\r\n\x1a\n");
		let pdf = write_temp("notes.pdf", b"%PDF-1.4\n");
		let heic = write_temp("photo.heic", b"heic");
		let txt = write_temp("plain.txt", b"hello");

		let mut tray = AttachmentTray::default();
		assert_eq!(tray.add_paths(std::slice::from_ref(&heic)).as_deref(), Some("Can't use HEIC photos yet. Export as JPG."));
		assert!(tray.is_empty());
		assert_eq!(tray.add_paths(std::slice::from_ref(&txt)).as_deref(), Some("Can't add plain.txt. Use a PNG, JPG, GIF, WebP or PDF."));
		assert_eq!(tray.add_paths(&[png.clone(), pdf.clone()]), None);
		assert_eq!(tray.files().len(), 2);
		assert_eq!(tray.files()[0].attachment.mime_type, "image/png");
		assert_eq!(tray.files()[1].attachment.mime_type, "application/pdf");

		let extra = vec![png.clone(), png.clone(), png.clone(), pdf.clone()];
		assert_eq!(tray.add_paths(&extra).as_deref(), Some(TOO_MANY_REFUSAL));
		assert_eq!(tray.files().len(), MAX_ATTACHMENTS);

		let first_id = tray.files()[0].id;
		tray.remove(first_id);
		assert_eq!(tray.files().len(), MAX_ATTACHMENTS - 1);
		assert_eq!(tray.error(), None);

		let taken = tray.take_drafts();
		assert_eq!(taken.len(), MAX_ATTACHMENTS - 1);
		assert!(tray.is_empty());
		tray.restore_drafts(taken);
		assert_eq!(tray.files().len(), MAX_ATTACHMENTS - 1);

		for path in [png, pdf, heic, txt] {
			if let Some(parent) = path.parent() {
				let _ = std::fs::remove_dir_all(parent);
			}
		}
	}
}
