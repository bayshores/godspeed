//! Native macOS menu bar countdown (`NSStatusBar` / `NSStatusItem` / `NSMenu`) driven directly by
//! `gs_services::app::menu_bar_countdown` over the in-process `ShellLink`.

use std::cell::RefCell;

use gs_shell_rpc::CountdownRow;
use objc2::rc::Retained;
use objc2::runtime::NSObject;
use objc2::{AnyThread as _, DefinedClass as _, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{NSCellImagePosition, NSImage, NSMenu, NSMenuItem, NSStatusBar, NSStatusItem, NSVariableStatusItemLength};
use objc2_foundation::{NSData, NSObjectProtocol, NSSize, NSString};

/// The template mark, drawn at two pixels to a point. `scripts/make-icons.mjs` sets its size.
const MENU_BAR_ICON: &[u8] = include_bytes!("../../../package/icons/menu-bar-countdown.png");

/// The mark's size in points: the width and height in its PNG header, at two pixels to a point.
fn mark_size() -> NSSize {
	let pixels = |at: usize| MENU_BAR_ICON.get(at..at + 4).and_then(|b| <[u8; 4]>::try_from(b).ok()).map_or(0.0, |b| f64::from(u32::from_be_bytes(b)));
	NSSize::new(pixels(16) / 2.0, pixels(20) / 2.0)
}

/// Action chosen from the menu bar countdown dropdown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CountdownAction {
	OpenPage(String),
	OpenWindow,
	Quit,
}

struct MenuTargetState {
	on_action: Box<dyn Fn(CountdownAction)>,
	actions: RefCell<Vec<CountdownAction>>,
}

define_class!(
	// SAFETY: NSObject has no subclassing invariants, and MenuTarget adds no custom Drop.
	#[unsafe(super(NSObject))]
	#[thread_kind = MainThreadOnly]
	#[name = "GodspeedCountdownMenuTarget"]
	#[ivars = MenuTargetState]
	struct MenuTarget;

	// SAFETY: NSObjectProtocol requires no extra invariants.
	unsafe impl NSObjectProtocol for MenuTarget {}

	impl MenuTarget {
		#[unsafe(method(onMenuItem:))]
		fn on_menu_item(&self, sender: &NSMenuItem) {
			let Ok(idx) = usize::try_from(sender.tag()) else { return };
			let action = self.ivars().actions.borrow().get(idx).cloned();
			if let Some(action) = action {
				(self.ivars().on_action)(action);
			}
		}
	}
);

impl MenuTarget {
	fn new(mtm: MainThreadMarker, on_action: impl Fn(CountdownAction) + 'static) -> Retained<Self> {
		let this = Self::alloc(mtm).set_ivars(MenuTargetState { on_action: Box::new(on_action), actions: RefCell::new(Vec::new()) });
		// SAFETY: standard `-[NSObject init]` on a freshly allocated subclass instance.
		unsafe { msg_send![super(this), init] }
	}
}

struct ActiveCountdown {
	item: Retained<NSStatusItem>,
	target: Retained<MenuTarget>,
}

thread_local! {
	static ACTIVE: RefCell<Option<ActiveCountdown>> = const { RefCell::new(None) };
}

/// Shows or updates the macOS menu bar countdown item on the main thread.
pub(crate) fn show(title: Option<&str>, rows: &[CountdownRow], on_action: impl Fn(CountdownAction) + 'static) {
	let Some(mtm) = MainThreadMarker::new() else {
		eprintln!("[countdown] menu bar countdown must update on the main thread");
		return;
	};
	ACTIVE.with(|slot| {
		let mut slot = slot.borrow_mut();
		let state = slot.get_or_insert_with(|| {
			let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
			if let Some(button) = item.button(mtm)
				&& let Some(img) = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(MENU_BAR_ICON))
			{
				img.setTemplate(true);
				img.setSize(mark_size());
				button.setImage(Some(&img));
			}
			ActiveCountdown { item, target: MenuTarget::new(mtm, on_action) }
		});
		update_button(&state.item, title, mtm);
		let menu = build_menu(&state.target, rows, mtm);
		state.item.setMenu(Some(&menu));
	});
}

/// Removes the menu bar countdown item if currently shown.
pub(crate) fn remove() {
	ACTIVE.with(|slot| {
		if let Some(active) = slot.borrow_mut().take() {
			NSStatusBar::systemStatusBar().removeStatusItem(&active.item);
		}
	});
}

fn update_button(item: &NSStatusItem, title: Option<&str>, mtm: MainThreadMarker) {
	let Some(button) = item.button(mtm) else { return };
	match title.filter(|t| !t.is_empty()) {
		Some(text) => {
			button.setTitle(&NSString::from_str(&format!(" {text}")));
			button.setImagePosition(NSCellImagePosition::ImageLeft);
		}
		None => {
			button.setTitle(&NSString::from_str(""));
			button.setImagePosition(NSCellImagePosition::ImageOnly);
		}
	}
}

fn build_menu(target: &MenuTarget, rows: &[CountdownRow], mtm: MainThreadMarker) -> Retained<NSMenu> {
	let menu = NSMenu::new(mtm);
	let mut actions = Vec::with_capacity(rows.len() + 2);

	for row in rows {
		let idx = actions.len();
		actions.push(CountdownAction::OpenPage(row.page.clone()));
		menu.addItem(&make_item(&row.text, idx, target, mtm));
	}
	if !rows.is_empty() {
		menu.addItem(&NSMenuItem::separatorItem(mtm));
	}
	let open_idx = actions.len();
	actions.push(CountdownAction::OpenWindow);
	menu.addItem(&make_item("Open godspeed", open_idx, target, mtm));

	let quit_idx = actions.len();
	actions.push(CountdownAction::Quit);
	menu.addItem(&make_item("Quit godspeed", quit_idx, target, mtm));

	*target.ivars().actions.borrow_mut() = actions;
	menu
}

fn make_item(title: &str, tag: usize, target: &MenuTarget, mtm: MainThreadMarker) -> Retained<NSMenuItem> {
	let empty = NSString::from_str("");
	// SAFETY: `onMenuItem:` is defined on `MenuTarget` and `target` is kept alive in `ActiveCountdown`.
	let item = unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &NSString::from_str(title), Some(sel!(onMenuItem:)), &empty) };
	item.setTag(tag as isize);
	// SAFETY: `MenuTarget` stays retained for at least as long as the menu is attached to the status item.
	unsafe { item.setTarget(Some(target)) };
	item
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_mark_size_is_read_from_its_picture() {
		let size = mark_size();
		assert!(size.width > 0.0 && size.height > 0.0, "{size:?}");
		assert!(size.height > size.width, "the g is taller than wide: {size:?}");
	}
}
