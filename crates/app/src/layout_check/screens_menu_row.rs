//! The menu row above the top bar (Windows and Linux after a lone Alt), shown here on the Mac by
//! hand: at every width it sits inside the window above the top bar with nothing covered or cut
//! off, a menu opens from it, Esc closes the menu and then the row, and a pick runs its item and
//! hides the row.

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, ElementId, Entity, HeadlessAppContext};
use gs_base::clock;

use super::rules::{self, Found};
use super::{WIDTHS, click_and_settle, open, settle, views};
use crate::frame::Frame;
use crate::headless;
use crate::kit::{ctl, reg};
use crate::pages::{Place, SpacePage};

fn press(cx: &mut HeadlessAppContext, window: AnyWindowHandle, key: &str) {
	cx.update_window(window, |_, window, cx| window.press(key, cx)).unwrap();
	settle(cx, window);
}

fn shows(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) -> bool {
	cx.update_window(window, |_, window, _| window.try_find(id).is_some()).unwrap()
}

fn show_row(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) {
	cx.update(|cx| frame.update(cx, Frame::show_menu_row));
	settle(cx, window);
}

fn check_region(cx: &mut HeadlessAppContext, window: AnyWindowHandle, region: &str, label: &str) {
	let (found, viewport) = cx.update_window(window, |_, window, _| (Found::all(&window.elements()), window.viewport_size())).unwrap();
	let hanging = [rules::hanging(&found, viewport), rules::key_in_sight(&found)].concat();
	let part = rules::within(found, region);
	assert!(!part.is_empty(), "{label}: region {region} not drawn");
	let breaches = [rules::inside_the_window(&part, viewport), rules::not_covered(&part), rules::no_text_cut_off(&part), rules::hollow_boxes(&part), hanging].concat();
	assert!(breaches.is_empty(), "{label}:\n{}", breaches.join("\n"));
}

#[test]
fn menu_row_sits_above_the_top_bar_opens_its_menus_and_hides_on_esc_and_a_pick() {
	for (width, _) in WIDTHS {
		let (mut cx, window, frame) = open(width, |_| views::with_data(clock::now_ms()), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
		settle(&mut cx, window);
		assert!(!shows(&mut cx, window, reg("menu-row")), "{width}: the row shows before a lone Alt");
		show_row(&mut cx, window, &frame);
		check_region(&mut cx, window, "reg:menu-row", &format!("menu row at {width}"));
		check_region(&mut cx, window, "reg:top-bar", &format!("top bar under the menu row at {width}"));
		let (row, bar) = cx.update_window(window, |_, window, _| (window.find(reg("menu-row")).bounds(), window.find(reg("top-bar")).bounds())).unwrap();
		assert!(row.top() == gpui_kit::px(0.) && row.bottom() <= bar.top(), "{width}: the row is not above the top bar: {row:?} {bar:?}");

		click_and_settle(&mut cx, window, ctl("menu-row", "view"));
		assert!(shows(&mut cx, window, reg("menu:menu-row-view")), "{width}: View did not open");
		check_region(&mut cx, window, "reg:menu:menu-row-view", &format!("View menu at {width}"));
		headless::save_picture(&mut cx, window, &format!("menu-row-view-{width}"));
		press(&mut cx, window, "escape");
		assert!(!shows(&mut cx, window, reg("menu:menu-row-view")), "{width}: Esc did not close View");
		assert!(shows(&mut cx, window, reg("menu-row")), "{width}: the first Esc hid the row, not the menu");
		press(&mut cx, window, "escape");
		assert!(!shows(&mut cx, window, reg("menu-row")), "{width}: the second Esc did not hide the row");

		show_row(&mut cx, window, &frame);
		click_and_settle(&mut cx, window, ctl("menu-row", "help"));
		press(&mut cx, window, "down");
		press(&mut cx, window, "enter");
		assert!(!shows(&mut cx, window, reg("menu-row")), "{width}: a pick did not hide the row");
		assert!(shows(&mut cx, window, reg("dialog:shortcuts")), "{width}: Help, Keyboard Shortcuts did not open the list");
	}
}
