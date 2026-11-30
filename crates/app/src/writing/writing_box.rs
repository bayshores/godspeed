//! The lesson's one writing box. For a question answered with math, what is typed is drawn in a
//! band above the typed source once typing pauses; the band is not there until the first key.
//! Files picked with the Attach button, dropped on the box, or pasted (files or images) land in
//! the attachment tray above the input. Enter tells the lesson to press its bright key, and Shift
//! and Enter makes a new line.

use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::input::{InputEvent, Paste, TextareaState};
use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{App, ClipboardEntry, Context, ElementId, Entity, EventEmitter, SharedString, Subscription, Task, Window, px};

use super::attachments::{AttachmentTray, DraftAttachment, draw_tray};
use super::lay_out_typed;
use super::row::{draw_input_row, draw_math_band};
use crate::kit::files_in::{DropSpec, PickOptions, drop_zone, pick_paths};
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::math::Laid;

/// How long typing must pause before the drawing is redone, so it is not redone for every key.
const REDRAW_AFTER: Duration = Duration::from_millis(60);

/// What the box tells the lesson.
pub(crate) enum BoxEvent {
	/// Its words or waiting attachments changed.
	Changed,
	/// Enter was pressed.
	Enter,
}

pub(crate) struct WritingBox {
	input: Entity<TextareaState>,
	/// The math band's drawing of the source, and whether the source as it now stands cannot be
	/// drawn; none until something drawable is typed.
	drawn: Option<Laid>,
	undrawable: bool,
	/// The box's words are math, drawn in the band.
	math: bool,
	/// Whether what this box sends accepts attached pictures or PDFs.
	attach_allowed: bool,
	placeholder: SharedString,
	/// Applied inside `Render::render`, where a `Window` is available.
	pending_text: Option<String>,
	placeholder_due: bool,
	tray: AttachmentTray,
	redraw: Task<()>,
	picker: Task<()>,
	loading: bool,
	_typing: Subscription,
}

impl EventEmitter<BoxEvent> for WritingBox {}

impl WritingBox {
	pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
		let input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 6).submit_on_enter(true));
		let _typing = cx.subscribe(&input, |this, _, event: &InputEvent, cx| match event {
			InputEvent::Change if !this.loading => {
				this.redraw_soon(cx);
				cx.emit(BoxEvent::Changed);
			}
			InputEvent::PressEnter { shift: false, .. } => cx.emit(BoxEvent::Enter),
			InputEvent::Change | InputEvent::PressEnter { .. } | InputEvent::Focus | InputEvent::Blur => {}
		});
		Self {
			input,
			drawn: None,
			undrawable: false,
			math: false,
			attach_allowed: false,
			placeholder: SharedString::default(),
			pending_text: None,
			placeholder_due: false,
			tray: AttachmentTray::default(),
			redraw: Task::ready(()),
			picker: Task::ready(()),
			loading: false,
			_typing,
		}
	}

	#[cfg(all(test, target_os = "macos"))]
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

	pub(crate) fn has_files(&self) -> bool {
		!self.tray.is_empty()
	}

	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn tray(&self) -> &AttachmentTray {
		&self.tray
	}

	/// Restores saved composer text without firing a synthetic change event.
	pub(crate) fn set_text(&mut self, text: String, cx: &mut Context<Self>) {
		self.pending_text = Some(text);
		self.drawn = None;
		self.undrawable = false;
		cx.notify();
	}

	/// Empties the box once its words are sent, and its attachments go with them.
	pub(crate) fn clear(&mut self, cx: &mut Context<Self>) {
		self.pending_text = Some(String::new());
		self.drawn = None;
		self.undrawable = false;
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

	/// Restores waiting attachments if a send fails.
	pub(crate) fn restore_drafts(&mut self, prev: Vec<DraftAttachment>, cx: &mut Context<Self>) {
		if prev.is_empty() {
			return;
		}
		self.tray.restore_drafts(prev);
		cx.emit(BoxEvent::Changed);
		cx.notify();
	}

	/// Updates the box's placeholder, math preview mode, and whether the Attach button shows.
	pub(crate) fn set_state(&mut self, placeholder: SharedString, math: bool, attach_allowed: bool, cx: &mut Context<Self>) {
		if self.placeholder != placeholder || self.math != math || self.attach_allowed != attach_allowed {
			self.placeholder_due |= self.placeholder != placeholder;
			self.placeholder = placeholder;
			self.math = math;
			self.attach_allowed = attach_allowed;
			cx.notify();
		}
	}

	fn redraw_soon(&mut self, cx: &mut Context<Self>) {
		self.redraw = cx.spawn(async move |this, cx| {
			cx.background_executor().timer(REDRAW_AFTER).await;
			let _ = this.update(cx, |this, cx| {
				let typed = this.input.read(cx).value();
				match lay_out_typed(&typed) {
					None => (this.drawn, this.undrawable) = (None, false),
					Some(Ok(laid)) => (this.drawn, this.undrawable) = (Some(laid), false),
					Some(Err(_)) => this.undrawable = true,
				}
				cx.notify();
			});
		});
	}

	pub(crate) fn attach_paths(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
		if paths.is_empty() {
			return;
		}
		self.tray.add_paths(paths);
		cx.emit(BoxEvent::Changed);
		cx.notify();
	}

	fn open_picker(&mut self, cx: &mut Context<Self>) {
		let this = cx.weak_entity();
		let on_pick = Rc::new(move |paths: Vec<PathBuf>, cx: &mut App| {
			let _ = this.update(cx, |box_, cx| box_.attach_paths(&paths, cx));
		});
		self.picker = pick_paths(
			PickOptions { files: true, directories: false, multiple: true, prompt: Some(SharedString::from("Add pictures or PDFs")) },
			on_pick,
			cx,
		);
	}

	fn remove_attachment(&mut self, id: u64, cx: &mut Context<Self>) {
		self.tray.remove(id);
		cx.emit(BoxEvent::Changed);
		cx.notify();
	}

	/// Files or images on the clipboard are attached. Text goes on to the input as usual.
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
		if !paths.is_empty() || !images.is_empty() {
			cx.stop_propagation();
			if !paths.is_empty() {
				self.tray.add_paths(&paths);
			}
			for image in &images {
				self.tray.add_clipboard_image(image);
			}
			cx.emit(BoxEvent::Changed);
			cx.notify();
		}
	}
}

impl Render for WritingBox {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		if let Some(next_text) = self.pending_text.take() {
			self.loading = true;
			self.input.update(cx, |input, cx| input.set_value(next_text, window, cx));
			self.loading = false;
		}
		if std::mem::take(&mut self.placeholder_due) {
			let placeholder = self.placeholder.clone();
			self.input.update(cx, |input, cx| input.set_placeholder(placeholder, window, cx));
		}

		let this_remove = cx.weak_entity();
		let tray = draw_tray(
			&self.tray,
			move |id, cx| {
				let _ = this_remove.update(cx, |box_, cx| box_.remove_attachment(id, cx));
			},
			cx,
		);
		let this_attach = cx.weak_entity();
		let input_row = draw_input_row(
			&self.input,
			self.math,
			self.attach_allowed,
			move |cx| {
				let _ = this_attach.update(cx, WritingBox::open_picker);
			},
			cx,
		);
		let band = draw_math_band(self.drawn.clone(), self.math, self.undrawable, cx);
		let tokens = &cx.look().tokens;
		let cannot = (self.math && self.undrawable).then(|| Words::new("Can't draw this yet.", Role::Ui, tokens.text.three).named("lesson", "cannot-draw"));

		let content = v_flex()
			.w_full()
			.gap(px(10.))
			.capture_action(cx.listener(Self::paste_files))
			.children(tray)
			.children(band)
			.child(input_row)
			.children(cannot);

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
	use gpui_kit::{AnyWindowHandle, ClipboardItem, EntityInputHandler as _, ExternalPaths, FileDropEvent, HeadlessAppContext, PlatformInput, size};
	use gs_base::ids;

	use super::*;
	use crate::headless;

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
				writing.set_state("An answer or a question".into(), true, true, cx);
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

	fn band(cx: &mut HeadlessAppContext, writing: &Entity<WritingBox>) -> (bool, bool) {
		cx.run_until_parked();
		cx.update(|cx| {
			let writing = writing.read(cx);
			(writing.drawn.is_some(), writing.undrawable)
		})
	}

	#[test]
	fn what_is_typed_is_drawn_once_typing_has_paused_for_60_ms_and_kept_faint_while_it_cannot_be() {
		let mut cx = headless::context();
		let (window, writing) = open(&mut cx);
		assert_eq!(band(&mut cx, &writing), (false, false), "no band before the first key");
		cx.update_window(window, |_, window, cx| window.input("\\frac{1}{2}", cx)).unwrap();
		cx.advance_clock(Duration::from_millis(50));
		assert_eq!(band(&mut cx, &writing), (false, false));
		cx.advance_clock(Duration::from_millis(10));
		assert_eq!(band(&mut cx, &writing), (true, false));
		cx.update_window(window, |_, window, cx| window.input("\\frac{", cx)).unwrap();
		cx.advance_clock(REDRAW_AFTER);
		assert_eq!(band(&mut cx, &writing), (true, true), "the last drawing stays while the source cannot be drawn");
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
		let names: Vec<String> = cx.update(|cx| writing.read(cx).tray.files().iter().map(|f| f.attachment.name.clone()).collect());
		assert_eq!(names, ["graph.png"]);
		if let Some(parent) = file.parent() {
			let _ = std::fs::remove_dir_all(parent);
		}
	}
}
