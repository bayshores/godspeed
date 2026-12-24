//! The writing box of a chat and the Ask page. Files picked with the Attach button, dropped on the box, or pasted (files or images) land in
//! the attachment tray above the input. Enter tells the lesson to press its bright key, and Shift
//! and Enter makes a new line.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use gpui_kit::component::input::{Escape, IndentInline, InputEvent, Paste, TextareaState};
use gpui_kit::component::{Size, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, ClipboardEntry, Context, ElementId, Entity, EntityInputHandler as _, EventEmitter, SharedString, Subscription, Task, Window, div, px};
use gs_base::base64;
use gs_core::messages::attachments::is_pdf_type;

use super::attachments::{AttachmentTray, DraftAttachment, WaitingFiles, draw_tray, preview_image, read_attachment_paths};
use super::calc_engine::calculate_versioned;
use super::calc_parse::{answer_edit, find_calculation};
use super::row::{CalcPreview, draw_calc_preview, draw_input_row};
use crate::frame::kept_files::keep_picked;
use crate::kit::files_in::{DropSpec, PickOptions, drop_zone, pick_paths};
use crate::view_state::words_before;

/// How long typing must pause before working out an inline `=` calculation.
const CALC_AFTER: Duration = Duration::from_millis(120);

/// What the box tells the lesson.
pub(crate) enum BoxEvent {
	/// Its words or waiting attachments changed.
	Changed,
	/// Enter was pressed.
	Enter,
	/// Files were picked for `chat`, which the box no longer writes to.
	PickedFor { chat: SharedString, paths: Vec<PathBuf> },
	/// The system could not open the file picker, and the line that says so.
	PickerFailed(SharedString),
}

pub(crate) struct WritingBox {
	input: Entity<TextareaState>,
	/// Whether what this box sends accepts attached pictures or PDFs.
	attach_allowed: bool,
	/// The hint, and the box's name for VoiceOver.
	placeholder: SharedString,
	/// The start of the hint drawn while it types, over the field's own hint, which is then empty;
	/// the name stays the whole hint.
	typed: Option<SharedString>,
	/// Applied inside `Render::render`, where a `Window` is available.
	pending_text: Option<String>,
	placeholder_due: bool,
	tray: AttachmentTray,
	calc_preview: Option<CalcPreview>,
	calc_version: Arc<AtomicU64>,
	calc_task: Task<()>,
	/// The chat it writes to; none for a box that is no chat's.
	chat: Option<SharedString>,
	attach_seq: u64,
	/// The files still being read, in the order they came, each read with its paths.
	attach_tasks: BTreeMap<u64, (Vec<PathBuf>, Task<()>)>,
	loading: bool,
	_typing: Subscription,
	_input_obs: Subscription,
}

impl EventEmitter<BoxEvent> for WritingBox {}

/// Puts `words` in `input` with the caret after them, so typing goes on where they end. Setting a
/// value tells no one and leaves a box of many lines with the caret at its start.
pub(crate) fn put_words(input: &Entity<TextareaState>, words: String, window: &mut Window, cx: &mut App) {
	let end = words.len();
	input.update(cx, |input, cx| {
		input.set_value(words, window, cx);
		input.set_selected_range(end..end, cx);
	});
}

impl WritingBox {
	pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
		let input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 6).submit_on_enter(true));
		let _typing = cx.subscribe(&input, |this, _, event: &InputEvent, cx| match event {
			InputEvent::Change if !this.loading => {
				this.calculate_soon(cx);
				cx.emit(BoxEvent::Changed);
			}
			InputEvent::PressEnter { shift: false, .. } if !this.is_loading_files() => cx.emit(BoxEvent::Enter),
			InputEvent::Blur => {
				this.dismiss_calc(cx);
			}
			InputEvent::Change | InputEvent::PressEnter { .. } | InputEvent::Focus => {}
		});
		let _input_obs = cx.observe(&input, |this, input, cx| {
			if let Some(preview) = &this.calc_preview {
				let sel = input.read(cx).selected_range();
				if !sel.is_empty() || sel.end != preview.caret {
					this.clear_calc_state();
					cx.notify();
				}
			}
			// Letters still being composed (an input method, a dead key) send no change, so the
			// typing hint is taken off them here.
			if this.typed.is_some() && !input.read(cx).value().is_empty() {
				cx.notify();
			}
		});
		Self {
			input,
			attach_allowed: false,
			placeholder: SharedString::default(),
			typed: None,
			pending_text: None,
			placeholder_due: false,
			tray: AttachmentTray::default(),
			calc_preview: None,
			calc_version: Arc::new(AtomicU64::new(0)),
			calc_task: Task::ready(()),
			chat: None,
			attach_seq: 0,
			attach_tasks: BTreeMap::new(),
			loading: false,
			_typing,
			_input_obs,
		}
	}

	pub(crate) fn input(&self) -> &Entity<TextareaState> {
		&self.input
	}

	pub(crate) fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		self.input.update(cx, |input, cx| input.focus(window, cx));
	}

	pub(crate) fn text(&self, cx: &App) -> SharedString {
		match &self.pending_text {
			Some(pending) => SharedString::from(pending.clone()),
			None => self.input.read(cx).value(),
		}
	}

	/// Whether the box holds words; spaces alone are none.
	pub(crate) fn has_text(&self, cx: &App) -> bool {
		!self.text(cx).trim().is_empty()
	}

	pub(crate) fn has_files(&self) -> bool {
		!self.tray.is_empty()
	}

	/// True while one or more dropped/picked/pasted attachment files are still reading off-thread.
	pub(crate) fn is_loading_files(&self) -> bool {
		!self.attach_tasks.is_empty()
	}

	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn tray(&self) -> &AttachmentTray {
		&self.tray
	}

	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn has_calc_preview(&self) -> bool {
		self.calc_preview.is_some()
	}

	/// Restores saved composer text without firing a synthetic change event.
	pub(crate) fn set_text(&mut self, text: String, cx: &mut Context<Self>) {
		self.pending_text = Some(text);
		self.clear_calc_state();
		cx.notify();
	}

	/// Puts words that were sent and never reached a chat back, ahead of any typed since.
	pub(crate) fn put_words_back(&mut self, words: String, cx: &mut Context<Self>) {
		let words = words_before(words, &self.text(cx));
		self.set_text(words, cx);
	}

	/// Puts `start`, the start of a sentence for the learner to finish, before any words already in
	/// the box, and gives the box the keyboard with the caret at the end. The box is then as typing
	/// those words would leave it, so its page lights Send and keeps the draft.
	pub(crate) fn begin(&mut self, start: &str, window: &mut Window, cx: &mut Context<Self>) {
		let words = format!("{start}{}", self.text(cx));
		self.pending_text = None;
		self.clear_calc_state();
		put_words(&self.input, words, window, cx);
		self.focus(window, cx);
		cx.emit(BoxEvent::Changed);
		cx.notify();
	}

	/// Empties the box once its words are sent, and its attachments go with them.
	pub(crate) fn clear(&mut self, cx: &mut Context<Self>) {
		self.pending_text = Some(String::new());
		self.clear_calc_state();
		self.attach_tasks.clear();
		self.tray.clear();
		cx.notify();
	}

	/// Takes all waiting attachments to include in a send.
	pub(crate) fn take_drafts(&mut self, cx: &mut Context<Self>) -> Vec<DraftAttachment> {
		let taken = self.tray.take_drafts();
		if !taken.is_empty() {
			cx.notify();
		}
		taken
	}

	/// Says which chat the box writes to from now on.
	pub(crate) fn set_chat(&mut self, chat: SharedString) {
		self.chat = Some(chat);
	}

	/// Takes every file out of the box as the learner leaves it. The reads still running stop, and
	/// their files are read again when the learner comes back.
	pub(crate) fn take_files(&mut self, cx: &mut Context<Self>) -> WaitingFiles {
		let unread = std::mem::take(&mut self.attach_tasks).into_values().flat_map(|(paths, _)| paths).collect();
		WaitingFiles { ready: self.take_drafts(cx), unread }
	}

	/// Puts back the files `take_files` took.
	pub(crate) fn put_files_back(&mut self, files: WaitingFiles, cx: &mut Context<Self>) {
		self.restore_drafts(files.ready, cx);
		self.attach_paths(&files.unread, cx);
	}

	/// Restores waiting attachments if a send fails.
	pub(crate) fn restore_drafts(&mut self, prev: Vec<DraftAttachment>, cx: &mut Context<Self>) {
		if prev.is_empty() {
			return;
		}
		self.tray.restore_drafts(prev);
		self.make_previews(cx);
		cx.emit(BoxEvent::Changed);
		cx.notify();
	}

	/// Whether pictures and PDFs may be added to it, which its row's `+` key offers.
	pub(crate) fn attach_allowed(&self) -> bool {
		self.attach_allowed
	}

	/// Updates the box's placeholder and whether its row offers the `+` key.
	pub(crate) fn set_state(&mut self, placeholder: SharedString, attach_allowed: bool, cx: &mut Context<Self>) {
		if self.placeholder != placeholder || self.attach_allowed != attach_allowed {
			self.placeholder_due |= self.placeholder != placeholder;
			self.placeholder = placeholder;
			self.attach_allowed = attach_allowed;
			cx.notify();
		}
	}

	/// The typing hint to draw: only while the field is empty, letters being composed counted.
	pub(crate) fn typed_shown(&self, cx: &App) -> Option<SharedString> {
		self.typed.clone().filter(|_| self.input.read(cx).value().is_empty())
	}

	/// Shows `typed` in place of the hint while it types, or the whole hint again on `None`.
	pub(crate) fn set_typed(&mut self, typed: Option<SharedString>, cx: &mut Context<Self>) {
		if self.typed != typed {
			self.placeholder_due |= self.typed.is_some() != typed.is_some();
			self.typed = typed;
			cx.notify();
		}
	}

	fn clear_calc_state(&mut self) {
		self.calc_preview = None;
		self.calc_version.fetch_add(1, Ordering::AcqRel);
		self.calc_task = Task::ready(());
	}

	fn dismiss_calc(&mut self, cx: &mut Context<Self>) {
		let had = self.calc_preview.is_some();
		self.clear_calc_state();
		if had {
			cx.notify();
		}
	}

	fn calculate_soon(&mut self, cx: &mut Context<Self>) {
		let had = self.calc_preview.take().is_some();
		let version = self.calc_version.fetch_add(1, Ordering::AcqRel) + 1;
		let latest = Arc::clone(&self.calc_version);
		if had {
			cx.notify();
		}
		self.calc_task = cx.spawn(async move |this, cx| {
			cx.background_executor().timer(CALC_AFTER).await;
			let snapshot = this
				.update(cx, |this, cx| {
					if this.calc_version.load(Ordering::Acquire) != version {
						return None;
					}
					let input = this.input.read(cx);
					let sel = input.selected_range();
					if !sel.is_empty() {
						return None;
					}
					let text = input.value().to_string();
					let calc = find_calculation(&text, sel.end)?;
					Some((text, sel, calc))
				})
				.ok()
				.flatten();
			let Some((text, sel, calc)) = snapshot else { return };
			let answer = calculate_versioned(&calc, version, Arc::clone(&latest)).await;
			let Some(answer) = answer else { return };
			let _ = this.update(cx, |this, cx| {
				if this.calc_version.load(Ordering::Acquire) != version {
					return;
				}
				let input = this.input.read(cx);
				if input.value().as_ref() != text || input.selected_range() != sel {
					return;
				}
				this.calc_preview = Some(CalcPreview::new(calc, answer, sel.end));
				cx.notify();
			});
		});
	}

	fn keep_calc_answer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let sel = self.input.read(cx).selected_range();
		let Some(preview) = self.calc_preview.take() else { return };
		self.calc_version.fetch_add(1, Ordering::AcqRel);
		self.calc_task = Task::ready(());
		if !sel.is_empty() || sel.end != preview.caret {
			cx.notify();
			return;
		}
		let text = self.input.read(cx).value().to_string();
		if preview.calc.at > text.len() || !text.is_char_boundary(preview.calc.at) {
			cx.notify();
			return;
		}
		let edit = answer_edit(&text, &preview.calc, &preview.answer);
		if edit.from > text.len() || !text.is_char_boundary(edit.from) {
			cx.notify();
			return;
		}
		let replace_end = if preview.calc.in_piece && text.as_bytes().get(edit.from) == Some(&b'$') {
			edit.from + 1
		} else {
			edit.from
		};
		let replacement = if replace_end > edit.from {
			format!("{}$", edit.insert)
		} else {
			edit.insert
		};
		let utf16_from = text[..edit.from].encode_utf16().count();
		let utf16_to = text[..replace_end].encode_utf16().count();
		// The answer goes in at or before the caret, which then stands after the same words as before.
		let caret = sel.end + replacement.len() - (replace_end - edit.from);
		self.loading = true;
		self.input.update(cx, |input, cx| {
			// Setting the caret ends a run of typing, so that one undo takes back the answer alone.
			input.set_selected_range(sel, cx);
			input.replace_text_in_range(Some(utf16_from..utf16_to), &replacement, window, cx);
			input.set_selected_range(caret..caret, cx);
			input.focus(window, cx);
		});
		self.loading = false;
		cx.emit(BoxEvent::Changed);
		cx.notify();
	}

	pub(crate) fn attach_paths(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
		if paths.is_empty() {
			return;
		}
		self.attach_seq = self.attach_seq.wrapping_add(1);
		let id = self.attach_seq;
		let paths = paths.to_vec();
		let reading = paths.clone();
		let existing = self.tray.files().len();
		let task = cx.spawn(async move |this, cx| {
			let (loaded, refusal) = cx.background_executor().spawn(async move { read_attachment_paths(&reading, existing) }).await;
			let _ = this.update(cx, |box_, cx| {
				box_.attach_tasks.remove(&id);
				box_.tray.apply_loaded(loaded, refusal);
				cx.emit(BoxEvent::Changed);
				cx.notify();
			});
		});
		self.attach_tasks.insert(id, (paths, task));
		cx.emit(BoxEvent::Changed);
		cx.notify();
	}

	/// Opens the picker for pictures and PDFs to add. The Mac's leaves the window free, so what is
	/// picked is kept for the chat the picker was opened in, also when the window has closed.
	pub(crate) fn open_picker(&mut self, cx: &mut Context<Self>) {
		let (this, failed, asked_in) = (cx.weak_entity(), cx.weak_entity(), self.chat.clone());
		pick_paths(
			PickOptions { files: true, directories: false, multiple: true, prompt: Some(SharedString::from("Add pictures or PDFs")) },
			Rc::new(move |paths, cx| {
				let Some(this) = this.upgrade() else { return keep_picked(asked_in.clone(), paths, cx) };
				this.update(cx, |box_, cx| match &asked_in {
					Some(chat) if box_.chat.as_ref() != Some(chat) => cx.emit(BoxEvent::PickedFor { chat: chat.clone(), paths }),
					_ => box_.attach_paths(&paths, cx),
				});
			}),
			move |why, cx| {
				let _ = failed.update(cx, |_, cx| cx.emit(BoxEvent::PickerFailed(why)));
			},
			cx,
		)
		.detach();
	}

	fn remove_attachment(&mut self, id: u64, cx: &mut Context<Self>) {
		self.tray.remove(id);
		cx.emit(BoxEvent::Changed);
		cx.notify();
	}

	/// Tab keeps the shown calculator answer; when none is shown, Tab passes through to focus traversal.
	fn keep_on_tab(&mut self, _: &IndentInline, window: &mut Window, cx: &mut Context<Self>) {
		if self.calc_preview.is_some() {
			cx.stop_propagation();
			self.keep_calc_answer(window, cx);
		}
	}

	/// Esc dismisses the shown calculator answer; when none is shown, Esc passes through normally.
	fn dismiss_on_escape(&mut self, _: &Escape, _: &mut Window, cx: &mut Context<Self>) {
		if self.calc_preview.is_some() {
			cx.stop_propagation();
			self.dismiss_calc(cx);
		}
	}

	/// Makes the small copy that the chip of each picture draws and that is not made yet, away from the
	/// window's thread.
	fn make_previews(&mut self, cx: &mut Context<Self>) {
		for file in self.tray.files().iter().filter(|file| file.preview.is_none() && !is_pdf_type(&file.attachment.mime_type)) {
			let (id, data) = (file.id, file.attachment.data.clone());
			cx.spawn(async move |this, cx| {
				let preview = cx.background_executor().spawn(async move { preview_image(&base64::decode(&data)) }).await;
				let _ = this.update(cx, |box_, cx| {
					box_.tray.set_preview(id, preview);
					cx.notify();
				});
			})
			.detach();
		}
	}

	/// Files are attached, and so is a picture that comes without words. Words go on to the input as
	/// usual, also when a picture of them comes along, as Excel on Windows copies its cells.
	fn paste_files(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
		let Some(clipboard) = cx.read_from_clipboard() else { return };
		let mut paths: Vec<PathBuf> = Vec::new();
		let mut images: Vec<gpui_kit::Image> = Vec::new();
		for entry in clipboard.entries() {
			match entry {
				ClipboardEntry::ExternalPaths(ext) => paths.extend(ext.paths().iter().cloned()),
				ClipboardEntry::Image(image) => images.push(image.clone()),
				ClipboardEntry::String(_) => {}
			}
		}
		let has_words = clipboard.entries().iter().any(|entry| matches!(entry, ClipboardEntry::String(words) if !words.text.trim().is_empty()));
		if paths.is_empty() && has_words {
			return;
		}
		if !paths.is_empty() || !images.is_empty() {
			cx.stop_propagation();
			for image in images {
				self.tray.add_clipboard_image(&image);
			}
			self.make_previews(cx);
			if !paths.is_empty() {
				self.attach_paths(&paths, cx);
			} else {
				cx.emit(BoxEvent::Changed);
				cx.notify();
			}
		}
	}
}

impl Render for WritingBox {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		if let Some(next_text) = self.pending_text.take() {
			self.loading = true;
			put_words(&self.input, next_text, window, cx);
			self.loading = false;
		}
		if std::mem::take(&mut self.placeholder_due) {
			let own = if self.typed.is_some() { SharedString::default() } else { self.placeholder.clone() };
			self.input.update(cx, |input, cx| input.set_placeholder(own, window, cx));
		}
		if let Some(preview) = &self.calc_preview {
			let sel = self.input.read(cx).selected_range();
			if !sel.is_empty() || sel.end != preview.caret {
				self.calc_preview = None;
			}
		}

		let this_remove = cx.weak_entity();
		let tray = draw_tray(
			&self.tray,
			move |id, cx| {
				let _ = this_remove.update(cx, |box_, cx| box_.remove_attachment(id, cx));
			},
			cx,
		);
		let input_row = draw_input_row(&self.input, self.placeholder.clone(), self.typed_shown(cx), cx);
		let this_keep = cx.weak_entity();
		let calc_chip = draw_calc_preview(
			self.calc_preview.as_ref(),
			move |window, cx| {
				let _ = this_keep.update(cx, |box_, cx| box_.keep_calc_answer(window, cx));
			},
			cx,
		);

		let content = v_flex()
			.w_full()
			.gap(px(10.))
			.capture_action(cx.listener(Self::paste_files))
			.capture_action(cx.listener(Self::keep_on_tab))
			.capture_action(cx.listener(Self::dismiss_on_escape))
			// The writing row pulls this box out by the text field's own padding, so its words line up
			// with the keys; the parts around the field take that padding back.
			.children(tray.map(|tray| div().px(Size::Medium.input_px()).pt(Size::Medium.input_py()).child(tray)))
			.child(input_row)
			.children(calc_chip.map(|chip| div().px(Size::Medium.input_px()).child(chip)));

		let this_drop = cx.weak_entity();
		drop_zone(
			DropSpec {
				id: ElementId::Name("writing-box".into()),
				page: "lesson",
				thing: SharedString::from("writing-box"),
				label: SharedString::from("Drop pictures or PDFs"),
			},
			content,
			Rc::new(move |paths, cx| {
				let _ = this_drop.update(cx, |box_, cx| box_.attach_paths(&paths, cx));
			}),
			cx,
		)
	}
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
	use gpui_kit::test::TestWindowExt as _;
	use gpui_kit::{AnyWindowHandle, ClipboardItem, ExternalPaths, FileDropEvent, HeadlessAppContext, Image, ImageFormat, PlatformInput, size};
	use gs_base::ids;

	use super::*;
	use crate::headless;
	use crate::kit::files_in::tests::answer_picker;

	fn temp_file(name: &str, bytes: &[u8]) -> PathBuf {
		let dir = std::env::temp_dir().join(format!("gs-wb-{}", ids::uuid()));
		std::fs::create_dir_all(&dir).unwrap();
		let path = dir.join(name);
		gs_base::fsx::write_atomic(&path, bytes, None).unwrap();
		path
	}

	fn open(cx: &mut HeadlessAppContext) -> (AnyWindowHandle, Entity<WritingBox>) {
		let (window, writing) = headless::open(cx, size(px(600.), px(400.)), |window, cx| {
			cx.new(|cx| {
				let mut writing = WritingBox::new(window, cx);
				writing.set_state("An answer or a question".into(), true, cx);
				writing
			})
		});
		cx.update_window(window, |_, window, cx| {
			window.render_frame(cx);
			writing.read(cx).input.clone().update(cx, |input, cx| input.focus(window, cx));
		})
		.unwrap();
		(window, writing)
	}

	#[test]
	fn enter_asks_for_the_bright_key_and_the_placeholder_follows_the_state() {
		let mut cx = headless::context();
		let (window, writing) = open(&mut cx);
		let entered = std::rc::Rc::new(std::cell::Cell::new(false));
		let seen = entered.clone();
		cx.update(|cx| {
			cx.subscribe(&writing, move |_, event: &BoxEvent, _| {
				if matches!(event, BoxEvent::Enter) {
					seen.set(true);
				}
			})
			.detach();
		});
		cx.update_window(window, |_, window, cx| window.press("enter", cx)).unwrap();
		assert!(entered.get(), "Enter was not passed on");
		let (placeholder, due) = cx.update(|cx| (writing.read(cx).placeholder.clone(), writing.read(cx).placeholder_due));
		assert_eq!((placeholder.as_ref(), due), ("An answer or a question", false), "the placeholder was not handed to the box");
	}

	#[test]
	fn typing_goes_on_after_words_put_back_into_the_box() {
		let mut cx = headless::context();
		let (window, writing) = open(&mut cx);
		cx.update(|cx| writing.update(cx, |box_, cx| box_.set_text("Explain é".into(), cx)));
		cx.update_window(window, |_, window, cx| {
			window.render_frame(cx);
			window.input(" recursion", cx);
		})
		.unwrap();
		assert_eq!(cx.update(|cx| writing.read(cx).text(cx).to_string()), "Explain é recursion");
	}

	/// A typing hint is drawn only over an empty field: letters still being composed take it off.
	#[test]
	fn letters_being_composed_take_the_typing_hint_off() {
		let mut cx = headless::context();
		let (window, writing) = open(&mut cx);
		cx.update(|cx| writing.update(cx, |box_, cx| box_.set_typed(Some("A new langu".into()), cx)));
		assert_eq!(cx.update(|cx| writing.read(cx).typed_shown(cx)), Some("A new langu".into()), "an empty field drew no typing hint");
		let input = cx.update(|cx| writing.read(cx).input.clone());
		cx.update_window(window, |_, window, cx| input.update(cx, |input, cx| input.replace_and_mark_text_in_range(None, "に", Some(1..1), window, cx))).unwrap();
		assert_eq!(cx.update(|cx| writing.read(cx).typed_shown(cx)), None, "the typing hint stayed over letters being composed");
	}

	#[test]
	fn text_composed_with_an_input_method_is_in_the_box_once_it_is_committed() {
		let mut cx = headless::context();
		let (window, writing) = open(&mut cx);
		let input = cx.update(|cx| writing.read(cx).input.clone());
		let marked = cx
			.update_window(window, |_, window, cx| {
				input.update(cx, |input, cx| {
					input.replace_and_mark_text_in_range(None, "n", Some(1..1), window, cx);
					input.replace_and_mark_text_in_range(None, "ni", Some(2..2), window, cx);
					input.marked_text_range(window, cx)
				})
			})
			.unwrap();
		assert_eq!(marked, Some(0..2));
		cx.update_window(window, |_, window, cx| input.update(cx, |input, cx| input.replace_text_in_range(None, "你", window, cx))).unwrap();
		assert_eq!(cx.update(|cx| writing.read(cx).text(cx).to_string()), "你");
	}

	#[test]
	fn a_pasted_file_is_attached_and_pasted_text_goes_into_the_box() {
		let mut cx = headless::context();
		let (window, writing) = open(&mut cx);
		let file = temp_file("notes.pdf", b"%PDF-1.4\n");
		let files = ClipboardItem { entries: vec![ClipboardEntry::ExternalPaths(ExternalPaths(vec![file.clone()].into()))] };
		cx.update(|cx| cx.write_to_clipboard(files));
		cx.update_window(window, |_, window, cx| window.press("cmd-v", cx)).unwrap();
		cx.run_until_parked();
		cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string("typed".to_owned())));
		cx.update_window(window, |_, window, cx| window.press("cmd-v", cx)).unwrap();
		let (names, value) = cx.update(|cx| {
			let writing = writing.read(cx);
			(writing.tray.files().iter().map(|f| f.attachment.name.clone()).collect::<Vec<_>>(), writing.text(cx).to_string())
		});
		assert_eq!(names, ["notes.pdf"]);
		assert_eq!(value, "typed");
		if let Some(parent) = file.parent() {
			let _ = std::fs::remove_dir_all(parent);
		}
	}

	#[test]
	fn a_pasted_picture_gets_a_small_copy_for_its_chip() {
		let mut cx = headless::context();
		let (window, writing) = open(&mut cx);
		let mut screen = Vec::new();
		image::DynamicImage::new_rgb8(640, 480).write_to(&mut std::io::Cursor::new(&mut screen), image::ImageFormat::Bmp).unwrap();
		cx.update(|cx| cx.write_to_clipboard(ClipboardItem { entries: vec![ClipboardEntry::Image(Image::from_bytes(ImageFormat::Bmp, screen))] }));
		cx.update_window(window, |_, window, cx| window.press("cmd-v", cx)).unwrap();
		cx.run_until_parked();
		let kept = cx.update(|cx| writing.read(cx).tray.files()[0].preview.clone()).expect("a pasted picture has a preview");
		assert_eq!(image::load_from_memory(kept.bytes()).unwrap().width(), 108);

		// So does one that leaves the box before its copy is made, once it is back.
		cx.update_window(window, |_, window, cx| window.press("cmd-v", cx)).unwrap();
		let taken = cx.update(|cx| writing.update(cx, WritingBox::take_drafts));
		assert!(taken.len() == 2 && taken[1].preview.is_none(), "the copy was made before the picture left");
		cx.run_until_parked();
		cx.update(|cx| writing.update(cx, |writing, cx| writing.restore_drafts(taken, cx)));
		cx.run_until_parked();
		assert!(cx.update(|cx| writing.read(cx).tray.files().iter().all(|file| file.preview.is_some())), "a picture put back shows as a plain file");
	}

	/// Windows hands over every form of a copy: Excel's cells as words and as a picture of them.
	#[test]
	fn a_picture_is_pasted_only_when_no_words_come_with_it() {
		let picture = || ClipboardEntry::Image(Image::from_bytes(ImageFormat::Png, b"\x89PNG\r\n\x1a\n".to_vec()));
		let words = |text: &str| ClipboardEntry::from(text.to_owned());
		let file = temp_file("notes.pdf", b"%PDF-1.4\n");
		let files = ClipboardEntry::ExternalPaths(ExternalPaths(vec![file.clone()].into()));
		let cases = [
			(vec![words("a b"), picture()], vec![], "a b"),
			(vec![picture()], vec!["pasted-1.png"], ""),
			(vec![words(" \r\n"), picture()], vec!["pasted-1.png"], ""),
			(vec![files, words("notes.pdf")], vec!["notes.pdf"], ""),
		];
		for (entries, attached, typed) in cases {
			let mut cx = headless::context();
			let (window, writing) = open(&mut cx);
			cx.update(|cx| cx.write_to_clipboard(ClipboardItem { entries }));
			cx.update_window(window, |_, window, cx| window.press("cmd-v", cx)).unwrap();
			cx.run_until_parked();
			let (names, value) = cx.update(|cx| {
				let writing = writing.read(cx);
				(writing.tray.files().iter().map(|f| f.attachment.name.clone()).collect::<Vec<_>>(), writing.text(cx).to_string())
			});
			assert_eq!(names, attached);
			assert_eq!(value, typed);
		}
		if let Some(parent) = file.parent() {
			let _ = std::fs::remove_dir_all(parent);
		}
	}

	#[test]
	fn a_file_dropped_on_the_box_is_attached() {
		let mut cx = headless::context();
		let (window, writing) = open(&mut cx);
		let file = temp_file("graph.png", b"\x89PNG\r\n\x1a\n");
		cx.update_window(window, |_, window, cx| {
			let position = window.find("writing-box").bounds().center();
			let paths = ExternalPaths(vec![file.clone()].into());
			window.dispatch_event(PlatformInput::FileDrop(FileDropEvent::Entered { position, paths }), cx);
			window.dispatch_event(PlatformInput::FileDrop(FileDropEvent::Submit { position }), cx);
		})
		.unwrap();
		cx.run_until_parked();
		let names: Vec<String> = cx.update(|cx| writing.read(cx).tray.files().iter().map(|f| f.attachment.name.clone()).collect());
		assert_eq!(names, ["graph.png"]);
		if let Some(parent) = file.parent() {
			let _ = std::fs::remove_dir_all(parent);
		}
	}

	/// The picker leaves the window free, so the `+` key can open another before the first answers.
	#[test]
	fn each_of_two_open_pickers_attaches_its_file() {
		let mut cx = headless::context();
		let (_window, writing) = open(&mut cx);
		let files = [temp_file("notes.pdf", b"%PDF-1.4\n"), temp_file("graph.png", b"\x89PNG\r\n\x1a\n")];
		cx.update(|cx| {
			for _ in &files {
				writing.update(cx, WritingBox::open_picker);
			}
		});
		for file in &files {
			cx.update(|cx| answer_picker("Add pictures or PDFs", Ok(Some(vec![file.clone()])), cx));
			cx.run_until_parked();
		}
		let names: Vec<String> = cx.update(|cx| writing.read(cx).tray.files().iter().map(|f| f.attachment.name.clone()).collect());
		assert_eq!(names, ["notes.pdf", "graph.png"]);
		for dir in files.iter().filter_map(|file| file.parent()) {
			let _ = std::fs::remove_dir_all(dir);
		}
	}
}
