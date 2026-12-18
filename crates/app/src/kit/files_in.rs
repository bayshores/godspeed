//! File picking and file drop zones.
//!
//! `pick_paths` opens the native path picker via `cx.prompt_for_paths`, forwarding chosen paths to
//! the caller and logging platform errors on stderr (never silently dropped). `drop_zone` wraps any
//! target with `on_drop::<ExternalPaths>` and a Quiet `tokens.drop` overlay while files hover over
//! it.

use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, ExternalPaths, PathPromptOptions, SharedString, Task, TestSupportExt as _, div};

use super::words::{Role, Words};
use crate::look::ActiveLook as _;

/// Callback invoked when files are picked or dropped.
pub(crate) type OnPaths = Rc<dyn Fn(Vec<PathBuf>, &mut App)>;

/// The folder a drop of files links, when one is among them; with none, the files are copied in.
pub(crate) fn dropped_folder(paths: &[PathBuf]) -> Option<&PathBuf> {
	paths.iter().find(|path| path.is_dir())
}

/// Options for opening the native file or folder picker.
pub(crate) struct PickOptions {
	pub(crate) files: bool,
	pub(crate) directories: bool,
	pub(crate) multiple: bool,
	pub(crate) prompt: Option<SharedString>,
}

/// Opens the native path picker and calls `on_pick` with the chosen paths when confirmed.
/// Platform errors are logged on stderr with `[files-in]`.
pub(crate) fn pick_paths(options: PickOptions, on_pick: OnPaths, cx: &mut App) -> Task<()> {
	let receiver = cx.prompt_for_paths(PathPromptOptions {
		files: options.files,
		directories: options.directories,
		multiple: options.multiple,
		prompt: options.prompt,
	});
	cx.spawn(async move |cx| match receiver.await {
		Ok(Ok(Some(paths))) if !paths.is_empty() => {
			cx.update(|cx| on_pick(paths, cx));
		}
		Ok(Ok(_)) => {}
		Ok(Err(err)) => eprintln!("[files-in] file picker failed: {err}"),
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
	drop_zone_box(spec, content, on_drop, cx).test_support().into_any_element()
}

/// Like `drop_zone`, stretched to fill its flex parent (for tall surfaces such as the sidebar).
pub(crate) fn drop_zone_fill(spec: DropSpec, content: impl IntoElement, on_drop: OnPaths, cx: &App) -> AnyElement {
	drop_zone_box(spec, content, on_drop, cx).flex_1().h_full().min_h_0().min_w_0().test_support().into_any_element()
}

fn drop_zone_box(spec: DropSpec, content: impl IntoElement, on_drop: OnPaths, cx: &App) -> gpui_kit::Stateful<gpui_kit::Div> {
	let tokens = &cx.look().tokens;
	let look = &tokens.drop;
	let (fill, words, radius) = (look.fill, look.words, tokens.radius.row);
	let overlay = cx.has_active_drag().then(|| {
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
		.on_drop(move |paths: &ExternalPaths, _, cx| {
			let dropped = paths.paths().to_vec();
			if !dropped.is_empty() {
				on_drop(dropped, cx);
			}
		})
		.child(content)
		.children(overlay)
}
