//! Quiet's Home: the starter row under the box's column, then the Spaces band across the page.
//! Each part shows placeholders while its read is out and the error line if it failed.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, Pixels, TestSupportExt as _, Window, div, px};

use crate::frame::{Frame, go_to};
use crate::kit::countdown::countdown;
use crate::kit::error_line::error_line;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::marks::square;
use crate::kit::placeholder::{self, block};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::compose::{Room, Width};
use crate::pages::home::{HomeModel, SpaceRow, Starter};
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::feed::Feed;

/// The box's column, which the starter rows share.
const COLUMN: f32 = 680.;
/// The band of Spaces is at most this wide, centred.
const BAND: f32 = 1280.;
/// The stack starts at least this far under the head.
const TOP: f32 = 48.;
/// The gap between the band's rows and between its items.
const GAP: f32 = 16.;

pub(in crate::look) fn home(model: &HomeModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let side = tokens.space.page_side.at(room.width);
	let inner = room.size.width - side * 2.;
	let (column, band) = (inner.min(px(COLUMN)), inner.min(px(BAND)));
	let per_row = match room.width {
		Width::Narrow => 1,
		Width::Medium => 2,
		Width::Wide | Width::VeryWide => 3,
	};
	let starter = starter(model, column, window, cx);
	let spaces = spaces(model, band, per_row, window, cx);
	let id = ElementId::Name(format!("reg:scroll:home:{}", room.width.name()).into());
	v_flex()
		.id(id)
		.size_full()
		.overflow_y_scroll()
		.items_center()
		.px(side)
		.pt(px(TOP))
		.pb(px(TOP))
		.gap(px(40.))
		.children(starter)
		.children(spaces)
		.test_support()
		.into_any_element()
}

/// Reads again every read that failed.
fn retry(frame: &Entity<Frame>) -> impl Fn(&mut Window, &mut App) + 'static {
	let frame = frame.clone();
	move |_, cx| {
		let feed = frame.read(cx).feed().clone();
		feed.update(cx, Feed::retry);
	}
}

fn starter(model: &HomeModel, column: Pixels, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let height = cx.look().tokens.size.starter_row;
	let part = match &model.starter {
		Read::Waiting { since } => placeholder::waiting("home:starter", *since, block(column, height, cx), window, cx),
		Read::Ready(None) => return None,
		Read::Ready(Some(starter)) => {
			let row = starter_row(starter, &model.frame, column, window, cx);
			placeholder::landed("home:starter", row, window, cx)
		}
		Read::Failed(_) => error_line("home", "starter-failed", "Couldn't load your deadlines.", retry(&model.frame), cx),
	};
	Some(div().id(reg("home:starter")).w(column).child(part).test_support().into_any_element())
}

fn starter_row(starter: &Starter, frame: &Entity<Frame>, width: Pixels, window: &mut Window, cx: &mut App) -> Key {
	let tokens = &cx.look().tokens;
	let (label, when) = (Words::new(starter.label.clone(), Role::Body, tokens.text.one).named("home", "starter").cut(), if starter.late { tokens.status.wrong } else { tokens.text.three });
	let (height, icon) = (tokens.size.starter_row, Icon::new(IconName::CalendarClock).size(px(16.)).flex_none().text_color(tokens.spaces[starter.colour].fill));
	let left = countdown("home", "starter-when", starter.detail.clone().into(), (Role::Body, when), window, cx);
	Key::new(ctl("home", "starter"), KeyKind::Flat)
		.w(width)
		.min_w_0()
		.h(height)
		.px(px(12.))
		.gap(px(12.))
		.child(icon)
		.child(div().flex_1().min_w_0().flex().child(label))
		.child(left)
		.on_click(go_to(frame, Place::Lesson, window))
}

fn spaces(model: &HomeModel, band: Pixels, per_row: usize, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let tokens = &cx.look().tokens;
	let item = (band - px(GAP) * (per_row - 1) as f32) / per_row as f32;
	let (height, label) = (tokens.size.spaces_row, tokens.type_.body.line);
	let part = match &model.spaces {
		Read::Waiting { since } => {
			let blocks = v_flex().gap(px(GAP)).w(band).child(block(px(64.), label, cx)).child(h_flex().gap(px(GAP)).children((0..per_row).map(|_| block(item, height, cx))));
			placeholder::waiting("home:spaces", *since, blocks, window, cx)
		}
		Read::Ready(rows) if rows.is_empty() => return None,
		Read::Ready(rows) => {
			let lines = rows.chunks(per_row).map(|chunk| h_flex().gap(px(GAP)).w(band).children(chunk.iter().map(|space| space_item(space, &model.frame, window, cx))));
			let band = v_flex().gap(px(GAP)).w(band).child(Words::new("Spaces", Role::Body, tokens.text.two).named("home", "spaces")).children(lines);
			placeholder::landed("home:spaces", band, window, cx)
		}
		Read::Failed(_) => error_line("home", "spaces-failed", "Couldn't load your spaces.", retry(&model.frame), cx),
	};
	Some(div().id(reg("home:spaces")).w(band).child(part).test_support().into_any_element())
}

fn space_item(space: &SpaceRow, frame: &Entity<Frame>, window: &Window, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let thing = format!("space-{}", space.id);
	let progress = Place::Space { id: space.id.clone(), page: SpacePage::Progress };
	Key::new(ctl("home", &thing), KeyKind::Flat)
		.flex_col()
		.items_stretch()
		.justify_center()
		.flex_1()
		.flex_basis(px(0.))
		.min_w_0()
		.h(tokens.size.spaces_row)
		.px(px(12.))
		.child(h_flex().min_w_0().gap(px(8.)).child(square(space.colour, cx)).child(Words::new(space.name.clone(), Role::Body, tokens.text.one).named("home", &thing).cut()))
		.child(Words::new(space.line.clone(), Role::Ui, tokens.text.three).named("home", &format!("{thing}-line")).cut())
		.on_click(go_to(frame, progress, window))
		.into_any_element()
}
