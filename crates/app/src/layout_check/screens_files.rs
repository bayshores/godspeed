//! Layout checks of a file row's tools in the sidebar: the menu under its More key, the name's
//! field in the row while it is renamed, and the question before it moves to the Trash.

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, ElementId, HeadlessAppContext, px, size};
use gs_base::clock;

use super::reach::click_in_sight;
use super::rules::{self, Found};
use super::screens_one_window::{PROB, one_window_snapshot};
use super::{HEIGHT, WIDTHS, check_frame_rules, click_and_settle, open_in, overlay_breaches, settle, show_sidebar, sidebar_shown, tab_order, window_breaches};
use crate::headless;
use crate::kit::{ctl, reg};
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::feed::Snapshot;
use crate::records::files::FileOrigin;

/// A file of the sample space that lives in its linked folder, and one copied into the space.
pub(super) const LINKED: &str = "f_l1";
const COPIED: &str = "f_l2";

/// The sample space, with `LINKED` in its linked folder.
pub(super) fn with_a_linked_file(now: i64) -> Snapshot {
	let mut data = one_window_snapshot(now, 0, false, false);
	let Some(Read::Ready(progress)) = data.progress.get_mut(PROB) else { panic!("the sample space has no files") };
	let file = progress.space_files.iter_mut().find(|file| file.id.as_ref() == LINKED).expect("the sample space lost its first lecture");
	file.origin = FileOrigin::Linked;
	file.path = "Lectures/Lecture 04.pdf".into();
	data
}

fn shows(cx: &mut HeadlessAppContext, window: AnyWindowHandle, thing: ElementId) -> bool {
	cx.update_window(window, |_, window, _| window.try_find(thing).is_some()).unwrap()
}

/// Opens the menu under `file`'s More key, shown with the pointer on its row, and checks it as a
/// pop-up hanging from that key.
fn open_menu(cx: &mut HeadlessAppContext, window: AnyWindowHandle, file: &str, what: &str) {
	let row = cx.update_window(window, |_, window, _| window.find(ctl("sidebar", &format!("file-{file}"))).bounds()).unwrap();
	super::hover_contrast::hover_at(cx, window, row.center());
	click_in_sight(cx, window, ctl("sidebar", &format!("more-{file}")));
	settle(cx, window);
	let (found, viewport) = cx.update_window(window, |_, window, _| (Found::all(&window.elements()), window.viewport_size())).unwrap();
	let breaches = overlay_breaches(found, viewport, &format!("reg:menu:file-menu:{file}"));
	headless::save_picture(cx, window, &format!("file-menu-{file}-{}", f32::from(viewport.width)));
	assert!(breaches.is_empty(), "{what}:\n{}", breaches.join("\n"));
}

fn item(thing: &str, file: &str) -> ElementId {
	ctl("menu", &format!("file-{thing}-{file}"))
}

/// Save and Cancel beside the name's field are keys of one kind: one size, on the same glass.
fn save_and_cancel_are_one_kind(cx: &mut HeadlessAppContext, window: AnyWindowHandle, width: f32) {
	let (save, cancel, field) = cx.update_window(window, |_, window, _| (window.find(ctl("sidebar", "rename-save")).bounds(), window.find(ctl("sidebar", "rename-cancel")).bounds(), window.find(ctl("sidebar", "rename")).bounds())).unwrap();
	assert_eq!(save.size, cancel.size, "Save and Cancel are not one size at {width}");
	// Off both keys, so neither is lit by the pointer.
	super::hover_contrast::hover_at(cx, window, field.center());
	let picture = headless::picture(cx, window, &format!("file-rename-keys-{width}"));
	// Between the sign and the rim, where only the key's own glass shows.
	let glass = |key: gpui_kit::Bounds<gpui_kit::Pixels>| *picture.image.get_pixel((f32::from(key.center().x) * picture.scale) as u32, (f32::from(key.top() + px(6.)) * picture.scale) as u32);
	let (save, cancel) = (glass(save), glass(cancel));
	assert!(save.0.iter().zip(cancel.0).all(|(one, other)| one.abs_diff(other) <= 6), "Save has no tile like Cancel's at {width}: {save:?} beside {cancel:?}");
}

#[test]
pub(super) fn a_file_rows_tools_pass_at_all_four_widths() {
	let now = clock::now_ms();
	for (width, class) in WIDTHS {
		let (mut cx, window, _) = open_in(size(px(width), px(HEIGHT)), move |_| with_a_linked_file(now), Place::Space { id: PROB.into(), page: SpacePage::Progress });
		show_sidebar(&mut cx, window);

		// A copied file is not renamed or moved to the Trash from here: both act in a linked folder.
		open_menu(&mut cx, window, COPIED, &format!("a copied file's menu at {width}"));
		for thing in ["copy-name", "copy-path", "mention", "show"] {
			assert!(shows(&mut cx, window, item(thing, COPIED)), "a copied file's menu has no {thing} at {width}");
		}
		for thing in ["rename", "trash"] {
			assert!(!shows(&mut cx, window, item(thing, COPIED)), "a copied file's menu offers {thing} at {width}");
		}
		click_and_settle(&mut cx, window, item("copy-name", COPIED));
		assert!(sidebar_shown(&mut cx, window), "a pick in a file's menu closed the sidebar at {width}");

		// Rename puts the name's field in the row, and Cancel, Enter and Esc give the row back.
		for end in ["cancel", "enter", "escape"] {
			open_menu(&mut cx, window, LINKED, &format!("a linked file's menu at {width}"));
			click_and_settle(&mut cx, window, item("rename", LINKED));
			assert!(sidebar_shown(&mut cx, window) && shows(&mut cx, window, ctl("sidebar", "rename-save")), "Rename did not put the field in the row at {width}");
			assert!(!shows(&mut cx, window, ctl("sidebar", &format!("file-{LINKED}"))), "the row shows its name beside the field at {width}");
			let breaches = check_frame_rules(&mut cx, window, class);
			headless::save_picture(&mut cx, window, &format!("file-rename-{width}"));
			assert!(breaches.is_empty(), "the rename field at {width}:\n{}", breaches.join("\n"));
			save_and_cancel_are_one_kind(&mut cx, window, width);
			if end == "cancel" {
				click_and_settle(&mut cx, window, ctl("sidebar", "rename-cancel"));
			} else {
				cx.update_window(window, |_, window, cx| window.press(end, cx)).unwrap();
				settle(&mut cx, window);
			}
			assert!(shows(&mut cx, window, ctl("sidebar", &format!("file-{LINKED}"))), "{end} did not give the row back at {width}");
			assert!(sidebar_shown(&mut cx, window), "{end} closed the sidebar with the name's field at {width}");
		}

		// The Trash asks first, and Cancel leaves the file where it is.
		open_menu(&mut cx, window, LINKED, &format!("a linked file's menu at {width}"));
		click_and_settle(&mut cx, window, item("trash", LINKED));
		let (found, viewport) = cx.update_window(window, |_, window, _| (Found::all(&window.elements()), window.viewport_size())).unwrap();
		let mut breaches = window_breaches(&rules::within(found, "reg:dialog:file-trash"), viewport);
		breaches.extend(tab_order::check_dialog_reach(&mut cx, window, "reg:dialog:file-trash"));
		headless::save_picture(&mut cx, window, &format!("file-trash-{width}"));
		assert!(breaches.is_empty(), "the Trash question at {width}:\n{}", breaches.join("\n"));
		click_and_settle(&mut cx, window, ctl("file-trash", "cancel"));
		assert!(!shows(&mut cx, window, reg("dialog:file-trash")), "Cancel left the Trash question up at {width}");
		assert!(shows(&mut cx, window, ctl("sidebar", &format!("file-{LINKED}"))), "Cancel took the file's row at {width}");
	}
}
