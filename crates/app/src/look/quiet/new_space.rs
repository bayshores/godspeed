//! The "+" page (`Place::NewSpace`): where the window is for a moment while no space is open,
//! as it makes one to type in. Until the spaces are read it waits, or says the read failed with
//! Try again; if the new space could not be made it says so with Try again.

use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, TestSupportExt as _, Window, div, px};

use super::sparse;
use crate::frame::Frame;
use crate::kit::error_line::error_line;
use crate::kit::placeholder::{block, part};
use crate::kit::{reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::look::compose::Room;
use crate::records::Read;
use crate::records::spaces::Space;

const PAGE: &str = "new-space";
const FAILED: &str = "Couldn't load your spaces.";
const ADD_FAILED: &str = "Couldn't add a space.";
/// As wide as the page's few words grow.
const GROUP_W: f32 = 520.;

/// What the "+" page shows, kept until the spaces change or a new space fails.
pub(crate) struct NewSpaceModel {
	pub(crate) frame: Entity<Frame>,
	/// A window that just opened still reads where to go: the page draws empty.
	pub(crate) opening: bool,
	pub(crate) spaces: Read<Vec<Space>>,
	/// The new space could not be made.
	pub(crate) add_failed: bool,
}

/// The "+" page in `room`: empty while the new space is made, which the window then goes to.
pub(crate) fn new_space(model: &NewSpaceModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	let id = reg_fills(&format!("new-space:{}", room.width.name()), "the page's few words sit in its free room");
	if model.opening {
		return div().id(id).size_full().test_support().into_any_element();
	}
	let side = cx.look().tokens.space.page_side.at(room.width);
	let frame = &model.frame;
	let add_failed = model.add_failed.then(|| {
		let frame = frame.clone();
		error_line(PAGE, "add-failed", ADD_FAILED, move |_, cx| frame.update(cx, |frame, cx| frame.add_new_space(cx)), window, cx)
	});
	let shown = part((PAGE, "spaces"), &model.spaces, |cx| v_flex().items_center().gap(px(20.)).child(block(px(220.), px(24.), cx)), |_, _, _| add_failed, (FAILED, frame), window, cx);
	let group = v_flex().id(reg("new-space:group")).w_full().max_w(px(GROUP_W)).items_center().children(shown).test_support();
	sparse(v_flex().size_full().items_center().px(side), group, px(24.), cx).id(id).test_support().into_any_element()
}
