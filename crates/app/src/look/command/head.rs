//! Command's page head, on the floor above the page's panels: on Home the studying line; on a
//! space's page its square, its name, the page switch (a flat key per page, with one page fill that
//! slides to the page on screen) and "Edit space"; on the lesson, Back and the lesson's title;
//! elsewhere the place's name. At a narrow window the studying line wraps, and a space's head takes
//! two lines, the page switch on the second.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, TestSupportExt as _, Window, div, px};

use super::marks::{TILE, mark};
use super::tokens::KEY;
use crate::frame::{Frame, go_to};
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::compose::{FrameParts, Head};
use crate::motion::fill::sliding;
use crate::pages::{Place, SpacePage};
use crate::records::spaces::Space;

/// The head's content starts this far inside the gutter, in line with the rows' content below.
const SIDE: f32 = 16.;
/// A narrow space head's two lines.
const FIRST_LINE: f32 = 48.;
const SECOND_LINE: f32 = 40.;

pub(super) fn head(parts: &FrameParts, narrow: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let height = tokens.size.head;
	let line = || h_flex().w_full().min_w_0().px(px(SIDE)).gap(px(12.));
	let content = match &parts.head {
		Head::Home { studied, .. } => {
			let words = studied.as_ref().map(|studied| Words::new(studied.line.clone(), Role::Body, tokens.text.two).named("head", "studied"));
			let words = words.map(|words| if narrow { div().w_full().child(words.wraps()) } else { div().min_w_0().flex().child(words.cut()) });
			line().h(height).children(words).into_any_element()
		}
		Head::Lesson { title } => {
			let back = Key::new(ctl("head", "back"), KeyKind::Flat).h(px(KEY)).px(px(10.)).ml(px(-10.)).gap(px(6.)).child(Icon::new(IconName::ChevronLeft).size(px(16.)).text_color(tokens.text.two)).child(Words::new("Home", Role::Ui, tokens.text.two).named("head", "back"));
			let back = back.on_click(go_to(&parts.frame, Place::Home, window));
			line().h(height).child(back).child(div().min_w_0().flex().child(Words::new(title.clone(), Role::Section, tokens.text.one).named("head", "where").cut())).into_any_element()
		}
		Head::Named { title } => line().h(height).child(div().min_w_0().flex().child(Words::new(title.clone(), Role::Section, tokens.text.one).named("head", "where").cut())).into_any_element(),
		Head::Space { space, page } => space_head(&parts.frame, space, *page, narrow, window, cx),
	};
	div().id(reg("head")).w_full().flex_none().child(content).test_support().into_any_element()
}

/// A space's square and name, the page switch and "Edit space", in one line or two.
fn space_head(frame: &Entity<Frame>, space: &Space, page: SpacePage, narrow: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let switch = page_switch(frame, space, page, window, cx);
	let tokens = &cx.look().tokens;
	let name = div().min_w_0().flex().child(Words::new(space.name.clone(), Role::Section, tokens.text.one).named("head", "where").cut());
	let square = mark(space.colour, None, px(TILE), cx);
	let edit = if narrow {
		keys::icon("head", "edit-space", IconName::Pencil, "Edit space", cx)
	} else {
		let words = Words::new("Edit space", Role::Ui, tokens.text.two).named("head", "edit-space");
		Key::new(ctl("head", "edit-space"), KeyKind::Flat).h(px(KEY)).px(px(10.)).gap(px(6.)).child(Icon::new(IconName::Pencil).size(px(16.)).text_color(tokens.text.two)).child(words)
	};
	let edit = edit.on_click(go_to(frame, Place::Outside("Edit space"), window));
	let line = h_flex().w_full().min_w_0().px(px(SIDE)).gap(px(12.)).child(square).child(name);
	if narrow {
		let first = line.h(px(FIRST_LINE)).child(div().flex_1()).child(edit);
		let second = h_flex().w_full().h(px(SECOND_LINE)).px(px(SIDE - 10.)).child(switch);
		v_flex().w_full().child(first).child(second).into_any_element()
	} else {
		line.h(tokens.size.head).child(div().w(px(8.)).flex_none()).child(switch).child(div().flex_1()).child(edit).into_any_element()
	}
}

/// One flat key per page, 2 points apart, with the page fill behind the page on screen.
fn page_switch(frame: &Entity<Frame>, space: &Space, on: SpacePage, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let keys = SpacePage::ALL.map(|page| {
		let thing = format!("tab-{}", page.name().to_lowercase());
		let tone = if page == on { tokens.text.one } else { tokens.text.two };
		let place = Place::Space { id: space.id.clone(), page };
		Key::new(ctl("head", &thing), KeyKind::Flat).h(px(KEY)).px(px(10.)).slid(page == on).child(Words::new(page.name(), Role::Ui, tone).named("head", &thing)).on_click(go_to(frame, place, window)).into_any_element()
	});
	let picked = SpacePage::ALL.iter().position(|page| *page == on);
	let selected = tokens.surface.selected;
	sliding("head:pages", h_flex().flex_none().gap(px(2.)).children(keys), picked, selected, window, cx)
}
