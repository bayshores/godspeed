//! "Your turn": the box the learner writes in. The math in what they type is drawn under it once
//! typing pauses, and files dropped on it or pasted into it are attached.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::input::{InputEvent, Paste, Textarea, TextareaState};
use gpui_kit::component::label::Label;
use gpui_kit::component::text::{TextView, TextViewState};
use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{ClipboardEntry, Context, Entity, ExternalPaths, Subscription, Task, TestSupportExt as _, Window};

use crate::reading::{MathTally, with_math};

/// How long typing must pause before the drawing is redone, so it is not redone for every key.
const REDRAW_AFTER: Duration = Duration::from_millis(60);

pub(crate) struct WritingBox {
	input: Entity<TextareaState>,
	/// What was typed, drawn: the text with its math.
	drawn: Entity<TextViewState>,
	math: Arc<MathTally>,
	attached: Vec<PathBuf>,
	redraw: Task<()>,
	_typing: Subscription,
}

impl WritingBox {
	pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
		let input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 6).placeholder("Your answer"));
		let _typing = cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
			if matches!(event, InputEvent::Change) {
				this.redraw_soon(cx);
			}
		});
		Self {
			input,
			drawn: cx.new(|cx| TextViewState::markdown("", cx)),
			math: Arc::default(),
			attached: Vec::new(),
			redraw: Task::ready(()),
			_typing,
		}
	}

	fn redraw_soon(&mut self, cx: &mut Context<Self>) {
		// Replacing the task drops the one waiting, so only the last key's redraw runs.
		self.redraw = cx.spawn(async move |this, cx| {
			cx.background_executor().timer(REDRAW_AFTER).await;
			// An error means the box is gone, and there is nothing left to draw.
			this.update(cx, |this, cx| {
				let typed = this.input.read(cx).value();
				this.drawn.update(cx, |drawn, cx| drawn.set_text(&typed, cx));
			})
			.ok();
		});
	}

	fn attach(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
		self.attached.extend_from_slice(paths);
		cx.notify();
	}

	/// Files on the clipboard are attached. The box takes only text, so they stop here, and text
	/// goes on to the box.
	fn paste_files(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
		let Some(clipboard) = cx.read_from_clipboard() else { return };
		let paths: Vec<PathBuf> = clipboard
			.entries()
			.iter()
			.filter_map(|entry| match entry {
				ClipboardEntry::ExternalPaths(paths) => Some(paths.paths()),
				_ => None,
			})
			.flatten()
			.cloned()
			.collect();
		if !paths.is_empty() {
			cx.stop_propagation();
			self.attach(&paths, cx);
		}
	}
}

impl Render for WritingBox {
	fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		v_flex()
			.id("writing-box")
			.test_support()
			.gap_2()
			.p_3()
			.rounded_md()
			.bg(cx.theme().secondary)
			.capture_action(cx.listener(Self::paste_files))
			.on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| this.attach(paths.paths(), cx)))
			.drag_over::<ExternalPaths>(|style, _, _, cx| style.bg(cx.theme().accent))
			.child(Textarea::new(&self.input))
			.child(with_math(TextView::new(&self.drawn), &self.math))
			.children(self.attached.iter().map(|path| Label::new(format!("Attached {}", path.display()))))
	}
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
	use gpui_kit::test::TestWindowExt as _;
	use gpui_kit::{AnyWindowHandle, ClipboardItem, EntityInputHandler as _, FileDropEvent, HeadlessAppContext, PlatformInput, px, size};

	use super::*;
	use crate::headless;

	fn open(cx: &mut HeadlessAppContext) -> (AnyWindowHandle, Entity<WritingBox>) {
		let (window, writing) = headless::open(cx, size(px(600.), px(400.)), |window, cx| cx.new(|cx| WritingBox::new(window, cx)));
		cx.update_window(window, |_, window, cx| {
			window.render_frame(cx);
			writing.read(cx).input.clone().update(cx, |input, cx| input.focus(window, cx));
		})
		.unwrap();
		(window, writing)
	}

	/// The source of what the box last drew.
	fn drawn(cx: &mut HeadlessAppContext, writing: &Entity<WritingBox>) -> String {
		cx.run_until_parked();
		cx.update(|cx| writing.read(cx).drawn.read(cx).rendered_text().source().to_owned())
	}

	#[test]
	fn what_is_typed_is_drawn_once_typing_has_paused_for_60_ms() {
		let mut cx = headless::context();
		let (window, writing) = open(&mut cx);
		cx.update_window(window, |_, window, cx| window.input("$x^2$", cx)).unwrap();
		cx.advance_clock(Duration::from_millis(50));
		assert_eq!(drawn(&mut cx, &writing), "");
		cx.advance_clock(Duration::from_millis(10));
		assert_eq!(drawn(&mut cx, &writing), "$x^2$");
	}

	#[test]
	fn text_composed_with_an_input_method_is_drawn_once_it_is_committed() {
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
		cx.advance_clock(REDRAW_AFTER);
		assert_eq!(drawn(&mut cx, &writing), "你");
		assert_eq!(cx.update(|cx| input.read(cx).value().to_string()), "你");
	}

	#[test]
	fn a_pasted_file_is_attached_and_pasted_text_goes_into_the_box() {
		let mut cx = headless::context();
		let (window, writing) = open(&mut cx);
		let file = PathBuf::from("/tmp/notes.pdf");
		let files = ClipboardItem { entries: vec![ClipboardEntry::ExternalPaths(ExternalPaths(vec![file.clone()].into()))] };
		cx.update(|cx| cx.write_to_clipboard(files));
		cx.update_window(window, |_, window, cx| window.press("cmd-v", cx)).unwrap();
		cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string("typed".to_owned())));
		cx.update_window(window, |_, window, cx| window.press("cmd-v", cx)).unwrap();
		let (attached, value) = cx.update(|cx| {
			let writing = writing.read(cx);
			(writing.attached.clone(), writing.input.read(cx).value().to_string())
		});
		assert_eq!(attached, [file]);
		assert_eq!(value, "typed");
	}

	#[test]
	fn a_file_dropped_on_the_box_is_attached() {
		let mut cx = headless::context();
		let (window, writing) = open(&mut cx);
		let file = PathBuf::from("/tmp/graph.png");
		cx.update_window(window, |_, window, cx| {
			let position = window.find("writing-box").bounds().center();
			let paths = ExternalPaths(vec![file.clone()].into());
			window.dispatch_event(PlatformInput::FileDrop(FileDropEvent::Entered { position, paths }), cx);
			window.dispatch_event(PlatformInput::FileDrop(FileDropEvent::Submit { position }), cx);
		})
		.unwrap();
		assert_eq!(cx.update(|cx| writing.read(cx).attached.clone()), [file]);
	}
}
