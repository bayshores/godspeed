//! The Chats and files sheet: every chat, file and made thing of a space, over the space's page.
//! Its head holds the back key with the sheet's name and one Find field; under it the chats stand
//! at the left and the files and what was made at the right, or all in one column when the sheet
//! is narrow. It rises 8 and fades in over 0.22 s while the page recedes to 35%, and fades out in
//! 0.11 s. Back, Esc and a press outside close it.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, KeyDownEvent, MouseButton, Pixels, ScrollHandle, Size, TestSupportExt as _, Window, div, px};

use crate::kit::backdrop::{RECEDE, veil};
use crate::kit::dialog::Open;
use crate::kit::corner_room;
use crate::kit::glass;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::one_window::chats_rail::{CHAT_ROW, UNDER_HEAD};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::scroll_edges::under_panel_fades;
use crate::kit::words::{Role, Words};
use crate::kit::writing_row::OnPress;
use crate::kit::{ROW_GAP, ctl, reg};
use crate::look::ActiveLook as _;
use crate::motion::{self, Travel};

pub(crate) const PAGE: &str = "chats-files";
/// The sheet's width in a window 1440 wide, as the approved board has it.
const WIDTH: f32 = 898.;
/// From the window's right, and from the sheet's foot to the window's foot at the most.
const SIDE: f32 = 20.;
const BELOW_BAR: f32 = 8.;
/// Narrower than this, the sheet is one column.
const TWO_COLUMNS: f32 = 720.;
const PAD: f32 = 12.;
/// Between the sheet's head and its lists.
const UNDER_SHEET_HEAD: f32 = 14.;
/// The most the Find field is wide: a field's size, at the end of the head.
const FIND_MOST: f32 = 320.;

pub(crate) struct ChatsFilesSheet<'a> {
	pub(crate) open: &'a Open,
	/// The room under the top bar.
	pub(crate) room: Size<Pixels>,
	pub(crate) find: AnyElement,
	pub(crate) chats: AnyElement,
	/// The files, then what was made.
	pub(crate) files: AnyElement,
	pub(crate) scroll: &'a ScrollHandle,
	pub(crate) on_close: OnPress,
}

/// The least the sheet is ever as tall: its head with its key, and the chats' head with its key and
/// two of their rows.
fn least_height(cx: &App) -> f32 {
	let key = f32::from(cx.look().tokens.size.key);
	2. * PAD + key + UNDER_SHEET_HEAD + key + UNDER_HEAD + 2. * CHAT_ROW + ROW_GAP
}

fn sheet_width(room: Size<Pixels>) -> f32 {
	WIDTH.min(f32::from(room.width) - 2. * SIDE)
}

/// Whether the sheet holds the chats and the files side by side in `room`, or the files below.
pub(crate) fn two_columns(room: Size<Pixels>) -> bool {
	sheet_width(room) >= TWO_COLUMNS
}

pub(crate) fn chats_files_sheet(sheet: ChatsFilesSheet<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	let shown = sheet.open.shown(window, cx);
	// It ends above the corner cards, so none of its rows is ever under them, and its foot glides
	// when a card comes or goes. However many cards stand, it keeps its head and two chat rows.
	let corner = motion::to("chats-files-corner", f32::from(corner_room::height(cx)), cx.look().moves.glide, Travel::Place, window, cx);
	let max_h = (f32::from(sheet.room.height) - BELOW_BAR - SIDE - corner).max(least_height(cx));
	let tokens = &cx.look().tokens;
	let rise = if sheet.open.closing() || cx.reduce_motion() { 0. } else { f32::from(cx.look().moves.dialog.rise) * (1. - shown) };
	let width = sheet_width(sheet.room);

	let on_back = sheet.on_close.clone();
	let back = Key::new(ctl(PAGE, "back"), KeyKind::Tile)
		.aria_label("Back")
		.tip("Back")
		.size(tokens.size.key)
		.justify_center()
		.child(PixelIcon::new(PixelGlyph::Chevron).rotate(180).size(px(16.)).color(tokens.text.one))
		.on_click(move |_, window, cx| on_back(window, cx));
	let head = h_flex()
		.w_full()
		.items_center()
		.gap(px(12.))
		.child(back)
		.child(div().flex_none().child(Words::new("Chats and files", Role::Section, tokens.text.one).named(PAGE, "name")))
		.child(div().flex_1().min_w_0().flex().justify_end().child(div().w_full().max_w(px(FIND_MOST)).child(sheet.find)));

	let columns = if two_columns(sheet.room) {
		h_flex().w_full().items_start().gap(px(24.)).child(div().flex_1().min_w_0().child(sheet.chats)).child(div().flex_1().min_w_0().child(sheet.files))
	} else {
		v_flex().w_full().gap(px(18.)).child(sheet.chats).child(sheet.files)
	};
	let scroller = div()
		.id(reg(&format!("scroll:{PAGE}")))
		.flex_1()
		.min_h_0()
		.w_full()
		.overflow_y_scroll()
		.track_scroll(sheet.scroll)
		.child(columns)
		.test_support();
	let body = under_panel_fades(scroller, sheet.scroll);

	let on_esc = sheet.on_close.clone();
	let card = v_flex()
		.id(reg(&format!("{PAGE}:sheet")))
		.test_support()
		.track_focus(&sheet.open.keys())
		.on_key_down(move |event: &KeyDownEvent, window, cx| {
			if event.keystroke.key == "escape" {
				cx.stop_propagation();
				on_esc(window, cx);
			}
		})
		.occlude()
		.absolute()
		.top(px(BELOW_BAR + rise))
		.right(px(SIDE))
		.w(px(width))
		.max_h(px(max_h))
		.p(px(PAD))
		.gap(px(UNDER_SHEET_HEAD))
		.opacity(shown)
		.child(glass::over_words(tokens.glass.panel))
		.child(head)
		.child(body);

	let on_outside = sheet.on_close;
	// Like a dialog's dimmed page, the layer a press outside lands on is no region of its own.
	let outside = div()
		.absolute()
		.inset_0()
		.child(veil(RECEDE * shown))
		.when(!sheet.open.closing(), |outside| {
			outside.occlude().on_mouse_down(MouseButton::Left, move |_, window, cx| {
				cx.stop_propagation();
				on_outside(window, cx);
			})
		});
	div().absolute().inset_0().child(outside).child(card).into_any_element()
}
