//! File picking and file drop zones.
//!
//! `pick_paths` opens the native path picker via `cx.prompt_for_paths`, forwarding chosen paths to
//! the caller, which is also told when no picker could open. `drop_zone` wraps any target with
//! `on_drop::<ExternalPaths>` and a Quiet `tokens.drop` overlay while files hover over it.

use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, ExternalPaths, PathPromptOptions, SharedString, Task, TestSupportExt as _, div};

use super::words::{Role, Words};
use crate::look::ActiveLook as _;

/// Callback invoked when files are picked or dropped.
pub(crate) type OnPaths = Rc<dyn Fn(Vec<PathBuf>, &mut App)>;

/// Said when a folder is chosen while another change runs: the picker stays open and the keys behind
/// it still work.
pub(crate) const PICK_AGAIN: &str = "Wait for the last change to finish, then pick the folder again.";

/// Options for opening the native file or folder picker.
pub(crate) struct PickOptions {
	pub(crate) files: bool,
	pub(crate) directories: bool,
	pub(crate) multiple: bool,
	pub(crate) prompt: Option<SharedString>,
}

/// Opens the native path picker and calls `on_pick` with the chosen paths when confirmed, or
/// `on_fail` with the line to show when the system could not open one. A cancel calls neither.
/// Dropping the task drops what is picked, so only a picker whose newest answer wins is kept in a
/// field; any other is detached.
pub(crate) fn pick_paths(options: PickOptions, on_pick: OnPaths, on_fail: impl FnOnce(SharedString, &mut App) + 'static, cx: &mut App) -> Task<()> {
	let options = PathPromptOptions {
		files: options.files,
		directories: options.directories,
		multiple: options.multiple,
		prompt: options.prompt,
	};
	#[cfg(not(all(test, target_os = "macos")))]
	let receiver = cx.prompt_for_paths(options);
	// The headless tests open no picker: each test gives the answer itself.
	#[cfg(all(test, target_os = "macos"))]
	let receiver = tests::ask(options, cx);
	cx.spawn(async move |cx| match receiver.await {
		Ok(Ok(Some(paths))) if !paths.is_empty() => {
			cx.update(|cx| on_pick(paths, cx));
		}
		Ok(Ok(_)) => {}
		Ok(Err(err)) => {
			eprintln!("[files-in] file picker failed: {err}");
			cx.update(|cx| on_fail("Couldn't open the file picker.".into(), cx));
		}
		Err(err) => eprintln!("[files-in] file picker closed unexpectedly: {err}"),
	})
}

/// What `drop_zone` needs to draw a Quiet drop target.
pub(crate) struct DropSpec {
	pub(crate) id: ElementId,
	pub(crate) page: &'static str,
	pub(crate) thing: SharedString,
	pub(crate) label: SharedString,
}

/// Wraps `content` as a drop zone accepting `ExternalPaths`. While an external file drag hovers
/// over it, Quiet's `tokens.drop` fill and words overlay paint on top of `content`; at rest no
/// overlay is mounted so clicks pass straight through.
pub(crate) fn drop_zone(spec: DropSpec, content: impl IntoElement, on_drop: OnPaths, cx: &App) -> AnyElement {
	drop_zone_while(true, spec, content, on_drop, cx)
}

/// `drop_zone` that takes files only while `open`. Shut, it stays the same box, so what is inside
/// keeps its hover and its motion, but it shows no overlay and takes no drop.
pub(crate) fn drop_zone_while(open: bool, spec: DropSpec, content: impl IntoElement, on_drop: OnPaths, cx: &App) -> AnyElement {
	drop_zone_box(open, spec, content, on_drop, cx).test_support().into_any_element()
}

/// Like `drop_zone`, stretched to fill its flex parent (for tall surfaces such as the sidebar).
pub(crate) fn drop_zone_fill(spec: DropSpec, content: impl IntoElement, on_drop: OnPaths, cx: &App) -> AnyElement {
	drop_zone_box(true, spec, content, on_drop, cx).flex_1().h_full().min_h_0().min_w_0().test_support().into_any_element()
}

fn drop_zone_box(open: bool, spec: DropSpec, content: impl IntoElement, on_drop: OnPaths, cx: &App) -> gpui_kit::Stateful<gpui_kit::Div> {
	let tokens = &cx.look().tokens;
	let look = &tokens.drop;
	let (fill, words, radius) = (look.fill, look.words, tokens.radius.row);
	let overlay = (open && cx.has_active_drag()).then(|| {
		div()
			.absolute()
			.inset_0()
			.rounded(radius)
			.bg(fill.opacity(0.92))
			.flex()
			.items_center()
			.justify_center()
			.opacity(0.)
			.drag_over::<ExternalPaths>(|style, _, _, _| style.opacity(1.))
			.child(Words::new(spec.label, Role::Key, words).named(spec.page, &format!("{}-drop", spec.thing)))
	});
	div()
		.id(spec.id)
		.relative()
		.w_full()
		.rounded(radius)
		.when(open, |zone| {
			zone.on_drop(move |paths: &ExternalPaths, _, cx| {
				let dropped = paths.paths().to_vec();
				if !dropped.is_empty() {
					on_drop(dropped, cx);
				}
			})
		})
		.child(content)
		.children(overlay)
}

#[cfg(all(test, target_os = "macos"))]
pub(crate) mod tests {
	use std::cell::RefCell;

	use gpui_kit::Global;
	use tokio::sync::oneshot;

	use super::*;
	use crate::headless;

	/// What a picker answers: the paths, nothing on a cancel, or why it could not open.
	pub(crate) type Answer = gpui_kit::Result<Option<Vec<PathBuf>>>;

	/// The pickers waiting for an answer, oldest first.
	#[derive(Default)]
	struct Asked(Vec<(PathPromptOptions, oneshot::Sender<Answer>)>);

	impl Global for Asked {}

	pub(super) fn ask(options: PathPromptOptions, cx: &mut App) -> oneshot::Receiver<Answer> {
		let (answer, answered) = oneshot::channel();
		cx.default_global::<Asked>().0.push((options, answer));
		answered
	}

	/// Answers the oldest open picker whose confirm key reads `prompt`.
	pub(crate) fn answer_picker(prompt: &str, answer: Answer, cx: &mut App) {
		let asked = &mut cx.default_global::<Asked>().0;
		let at = asked.iter().position(|(options, _)| options.prompt.as_deref() == Some(prompt)).unwrap();
		assert!(asked.remove(at).1.send(answer).is_ok(), "nothing waits for the answer of the {prompt} picker any more");
	}

	#[test]
	fn a_picker_that_cannot_open_says_so_and_a_cancelled_one_says_nothing() {
		let mut cx = headless::context();
		let said = Rc::new(RefCell::new(Vec::<SharedString>::new()));
		let answers: [Answer; 2] = [Ok(None), Err(std::io::Error::other("no file chooser").into())];
		for answer in answers {
			let heard = said.clone();
			cx.update(|cx| {
				let options = PickOptions { files: true, directories: false, multiple: true, prompt: Some("Add files".into()) };
				pick_paths(options, Rc::new(|paths, _| assert!(paths.is_empty(), "nothing was picked")), move |why, _| heard.borrow_mut().push(why), cx).detach();
				answer_picker("Add files", answer, cx);
			});
			cx.run_until_parked();
		}
		assert_eq!(*said.borrow(), ["Couldn't open the file picker."]);
	}
}
