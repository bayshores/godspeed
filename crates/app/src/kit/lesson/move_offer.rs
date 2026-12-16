//! The offer to move a new chat into the space the teacher said it fits: one sentence, Keep it
//! here and Move it there. It stands under the teacher's reply once the teacher is done.

use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, TestSupportExt as _, px};

use crate::kit::keys;
use crate::kit::reg;
use crate::kit::sheet::inset;
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::pages::lesson::LessonPage;
use crate::records::spaces::SpaceRef;

/// The offer to move the lesson of `page` into `to`.
pub(crate) fn move_offer_card(page: &Entity<LessonPage>, to: &SpaceRef, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let ui = &page.read(cx).move_offer;
	let error = ui.error.clone().map(|why| Words::new(why, Role::Ui, tokens.error_ink()).named("lesson", "move-offer-error").wraps());
	let (keeping, moving) = (page.clone(), page.clone());
	let keep = keys::quiet("lesson", "keep-here", "Keep it here", cx).disabled(ui.busy).on_click(move |_, _, cx| keeping.update(cx, LessonPage::keep_chat_here));
	let go = keys::main("lesson", "move-there", "Move it there", cx).disabled(ui.busy).on_click(move |_, _, cx| moving.update(cx, LessonPage::move_to_fitting_space));
	inset(cx)
		.id(reg("lesson:move-offer"))
		.w_full()
		.flex()
		.flex_col()
		.p(px(16.))
		.gap(px(12.))
		.child(Words::new(format!("This fits your {} space.", to.name), Role::Body, tokens.text.one).named("lesson", "move-offer").wraps())
		.children(error)
		.child(h_flex().w_full().flex_wrap().gap(px(8.)).justify_end().child(keep).child(go))
		.test_support()
		.into_any_element()
}
