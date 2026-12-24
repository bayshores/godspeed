//! The file choosers of Settings. On the Mac an open one outlives its window, so neither the
//! chooser nor what is picked in it hangs on the page that opened it.

use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{App, Context, Global, SharedString, Task};
use tokio::task::JoinHandle;

use super::SettingsPage;
use crate::frame::kept_files::say_refused;
use crate::frame::window::main_window;
use crate::kit::files_in::{PickOptions, pick_paths};

/// One chooser of the page `P`.
pub(crate) struct SettingsPicker<P> {
	/// The words on its key, which also tell it from the others.
	pub(crate) prompt: &'static str,
	/// It picks a file, else a folder.
	pub(crate) file: bool,
	/// Takes the pick on the page.
	pub(crate) land: fn(&mut P, PathBuf, &mut Context<P>),
	/// Where the page says that no chooser could open.
	pub(crate) error: fn(&mut P) -> &mut Option<SharedString>,
	/// Makes the same change with the page gone.
	pub(crate) save: fn(Arc<gs_services::App>, PathBuf) -> JoinHandle<Result<(), String>>,
}

/// The choosers opened, by their prompts.
#[derive(Default)]
struct Opened(HashMap<&'static str, Task<()>>);

impl Global for Opened {}

impl<P: 'static> SettingsPicker<P> {
	/// Opens the chooser. Only the newest one of a prompt is answered.
	pub(crate) fn open(self, app: Arc<gs_services::App>, cx: &mut Context<P>) {
		let Self { prompt, file, land, error, save } = self;
		let (page, failed) = (cx.weak_entity(), cx.weak_entity());
		let on_pick = move |paths: Vec<PathBuf>, cx: &mut App| {
			let Some(path) = paths.into_iter().next() else { return };
			match page.upgrade() {
				Some(page) => page.update(cx, |page, cx| land(page, path, cx)),
				None => end_without_page(save(app.clone(), path), cx),
			}
		};
		let on_fail = move |why: SharedString, cx: &mut App| {
			let _ = failed.update(cx, |page, cx| {
				*error(page) = Some(why);
				cx.notify();
			});
		};
		let options = PickOptions { files: file, directories: !file, multiple: false, prompt: Some(prompt.into()) };
		let picking = pick_paths(options, Rc::new(on_pick), on_fail, cx);
		cx.default_global::<Opened>().0.insert(prompt, picking);
	}
}

/// Shows how a change made with its page gone ended: in the window open by then, or a refusal in
/// the next one. The services' own events tell the window of any change but the look's.
fn end_without_page(saving: JoinHandle<Result<(), String>>, cx: &mut App) {
	cx.spawn(async move |cx| {
		let saved = saving.await.map_err(|err| err.to_string()).and_then(|saved| saved);
		cx.update(|cx| match saved {
			Ok(()) => {
				if let Some((_, frame)) = main_window(cx) {
					let settings = frame.read(cx).settings().clone();
					settings.update(cx, SettingsPage::show_saved_look);
				}
			}
			Err(why) => {
				eprintln!("[settings] a pick was refused after its window closed: {why}");
				say_refused(why.into(), cx);
			}
		});
	})
	.detach();
}
