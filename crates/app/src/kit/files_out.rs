//! Saving a file the learner asked for (a figure, a demo, a lesson's Markdown): the system's save
//! panel picks the place and the name, the bytes are written off the UI thread, and a notice says
//! how it went.

use std::path::PathBuf;

use gpui_kit::{App, WeakEntity};
use gs_base::fsx::{plain_reason, write_atomic};

use super::notice::NoticeSpec;
use crate::frame::Frame;

/// Asks where to save `name`, then writes `bytes` there. Closing the panel saves nothing.
pub(crate) fn save_as(name: &str, bytes: Vec<u8>, frame: WeakEntity<Frame>, cx: &mut App) {
	let receiver = cx.prompt_for_new_path(&start_folder(), Some(name));
	let asked = name.to_owned();
	cx.spawn(async move |cx| {
		let path = match receiver.await {
			Ok(Ok(Some(path))) => path,
			Ok(Ok(None)) => return,
			Ok(Err(err)) => {
				eprintln!("[files-out] the save panel failed for {asked}: {err}");
				cx.update(|cx| notice(&frame, format!("Couldn't save {asked}."), true, cx));
				return;
			}
			Err(err) => {
				eprintln!("[files-out] the save panel closed unexpectedly for {asked}: {err}");
				return;
			}
		};
		let file = path.file_name().map_or(asked, |name| name.to_string_lossy().into_owned());
		let target = path.clone();
		let written = cx.background_executor().spawn(async move { write_atomic(&target, &bytes, None) }).await;
		let (words, error) = match written {
			Ok(()) => (format!("Saved {file}."), false),
			Err(err) => {
				eprintln!("[files-out] could not write {}: {err}", path.display());
				(format!("Couldn't save {file}. {}", plain_reason(&err)), true)
			}
		};
		cx.update(|cx| notice(&frame, words, error, cx));
	})
	.detach();
}

fn notice(frame: &WeakEntity<Frame>, words: String, error: bool, cx: &mut App) {
	let _ = frame.update(cx, |frame, cx| frame.notify_notice(NoticeSpec { space_color: None, words: words.into(), error, undo: None }, cx));
}

/// The panel opens in Downloads, where a browser's download would land, or else the home folder.
fn start_folder() -> PathBuf {
	let home = gs_base::config::home_dir();
	let downloads = home.join("Downloads");
	if downloads.is_dir() { downloads } else { home }
}
