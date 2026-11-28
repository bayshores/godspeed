//! The lesson's one writing box. For a question answered with math, what is typed is drawn in a
//! band above the typed source once typing pauses; the band is not there until the first key.
//! Files dropped on the box or pasted into it are attached. Enter tells the lesson to press its
//! bright key, and Shift and Enter makes a new line.

use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::component::input::{InputEvent, Paste, Textarea, TextareaState};
use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{App, ClipboardEntry, Context, Entity, EventEmitter, ExternalPaths, SharedString, Subscription, Task, TestSupportExt as _, Window, div, px};

use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::math::{Formula, Laid, Placement, lay_out};

/// How long typing must pause before the drawing is redone, so it is not redone for every key.
const REDRAW_AFTER: Duration = Duration::from_millis(60);
/// The drawn math's size in the band.
const BAND_SIZE: f32 = 22.;
/// A drawing the source no longer makes, kept while it is not drawable.
const STALE: f32 = 0.4;

/// What the box tells the lesson.
pub(crate) enum BoxEvent {
	/// Its words changed.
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
	placeholder: SharedString,
	/// The words are to be emptied, or the placeholder changed, when the box is next drawn, which
	/// is where a window is.
	emptied: bool,
	placeholder_due: bool,
	attached: Vec<PathBuf>,
	redraw: Task<()>,
	_typing: Subscription,
}

impl EventEmitter<BoxEvent> for WritingBox {}

impl WritingBox {
	pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
		let input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 6).submit_on_enter(true));
		let _typing = cx.subscribe(&input, |this, _, event: &InputEvent, cx| match event {
			InputEvent::Change => {
				this.redraw_soon(cx);
				cx.emit(BoxEvent::Changed);
			}
			InputEvent::PressEnter { shift: false, .. } => cx.emit(BoxEvent::Enter),
			InputEvent::PressEnter { .. } | InputEvent::Focus | InputEvent::Blur => {}
		});
		Self { input, drawn: None, undrawable: false, math: false, placeholder: SharedString::default(), emptied: false, placeholder_due: false, attached: Vec::new(), redraw: Task::ready(()), _typing }
	}

	#[cfg(test)]
	pub(crate) fn input(&self) -> &Entity<TextareaState> {
		&self.input
	}

	pub(crate) fn text(&self, cx: &App) -> SharedString {
		self.input.read(cx).value()
	}

	/// Empties the box once its words are sent, and its attachments go with them.
	pub(crate) fn clear(&mut self, cx: &mut Context<Self>) {
		(self.emptied, self.drawn, self.undrawable) = (true, None, false);
		self.attached.clear();
		cx.notify();
	}

	/// The lesson's state for the box: its placeholder, and whether its words are math.
	pub(crate) fn set_state(&mut self, placeholder: SharedString, math: bool, cx: &mut Context<Self>) {
		if self.placeholder != placeholder || self.math != math {
			self.placeholder_due |= self.placeholder != placeholder;
			self.placeholder = placeholder;
			self.math = math;
			cx.notify();
		}
	}

	fn redraw_soon(&mut self, cx: &mut Context<Self>) {
		// Replacing the task drops the one waiting, so only the last key's redraw runs.
		self.redraw = cx.spawn(async move |this, cx| {
			cx.background_executor().timer(REDRAW_AFTER).await;
			// An error means the box is gone, and there is nothing left to draw.
			let _ = this.update(cx, |this, cx| {
				let typed = this.input.read(cx).value();
				let source: String = typed.chars().filter(|c| *c != '$').collect();
				match lay_out(source.trim(), Placement::Display) {
					_ if source.trim().is_empty() => (this.drawn, this.undrawable) = (None, false),
					Ok(laid) => (this.drawn, this.undrawable) = (Some(laid), false),
					Err(_) => this.undrawable = true,
				}
				cx.notify();
			});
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

	/// The band: the drawn math, at rest or kept faint while the source cannot be drawn.
	fn band(&self, cx: &App) -> Option<gpui_kit::AnyElement> {
		let tokens = &cx.look().tokens;
		let laid = self.drawn.clone().filter(|_| self.math)?;
		let formula = Formula::new(laid, px(BAND_SIZE), tokens.text.one);
		let drawing = div().id("writing-band").min_h(px(56.)).flex().items_center().opacity(if self.undrawable { STALE } else { 1. }).child(formula).test_support();
		Some(drawing.into_any_element())
	}
}

impl Render for WritingBox {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		// The words and the placeholder change only with a window, so they follow here.
		if std::mem::take(&mut self.emptied) {
			self.input.update(cx, |input, cx| input.set_value("", window, cx));
		}
		if std::mem::take(&mut self.placeholder_due) {
			let placeholder = self.placeholder.clone();
			self.input.update(cx, |input, cx| input.set_placeholder(placeholder, window, cx));
		}
		let tokens = &cx.look().tokens;
		let cannot = (self.math && self.undrawable).then(|| Words::new("Can't draw this yet.", Role::Ui, tokens.text.three).named("lesson", "cannot-draw"));
		let attached = self.attached.iter().map(|path| Words::new(format!("Attached {}", path.display()), Role::Ui, tokens.text.two).cut());
		let (face, size, line) = if self.math { (tokens.fonts.mono, px(15.), px(22.)) } else { (tokens.fonts.ui, tokens.type_.talk.size, tokens.type_.talk.line) };
		v_flex()
			.id("writing-box")
			.test_support()
			.w_full()
			.gap(px(12.))
			.capture_action(cx.listener(Self::paste_files))
			.on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| this.attach(paths.paths(), cx)))
			.children(self.band(cx))
			.child(Textarea::new(&self.input).appearance(false).font_family(face).text_size(size).line_height(line).text_color(if self.math { tokens.text.two } else { tokens.text.one }))
			.children(cannot)
			.children(attached)
	}
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
	use gpui_kit::test::TestWindowExt as _;
	use gpui_kit::{AnyWindowHandle, ClipboardItem, EntityInputHandler as _, FileDropEvent, HeadlessAppContext, PlatformInput, size};

	use super::*;
	use crate::headless;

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

	/// Whether the band has a drawing, and whether the source cannot be drawn.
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
		let file = PathBuf::from("/tmp/notes.pdf");
		let files = ClipboardItem { entries: vec![ClipboardEntry::ExternalPaths(ExternalPaths(vec![file.clone()].into()))] };
		cx.update(|cx| cx.write_to_clipboard(files));
		cx.update_window(window, |_, window, cx| window.press("cmd-v", cx)).unwrap();
		cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string("typed".to_owned())));
		cx.update_window(window, |_, window, cx| window.press("cmd-v", cx)).unwrap();
		let (attached, value) = cx.update(|cx| {
			let writing = writing.read(cx);
			(writing.attached.clone(), writing.text(cx).to_string())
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
