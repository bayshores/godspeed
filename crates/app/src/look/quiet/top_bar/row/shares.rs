//! How much room each tab's parts take as the row moves: its name's room in a crowded row, and its
//! tags' and `⋮` rooms as they come and go.

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::{App, ElementId, Window};

use super::super::more::more_width;
use super::super::tabs::{Tab, TabLook, width};
use super::{BarForm, REST, RowState};
use crate::derive::bar_tabs::{Shows, names_in};
use crate::kit::bar_tile::GAP;
use crate::look::ActiveLook as _;
use crate::motion::room::Presence;
use crate::motion::spring::{Channel, Spring};

/// Closer than this share of the way, a tag that leaves or comes back is at rest.
const TAG_REST: f64 = 0.001;

/// The room the names leave free, so they come to whole points without taking the row past its room
/// or folding a tab: half a point, and a point for each tag, whose words the layout rounds up to a
/// whole point.
pub(super) fn spare(tabs: &[Tab]) -> f32 {
	0.5 + tabs.iter().flat_map(|tab| &tab.tags).filter(|tag| !tag.leaves()).count() as f32
}

/// Each tab's name room in `room`, the row's room less what the bar keeps for the teacher's key
/// (`derive::bar_tabs::names_in`), and each name sent toward
/// it: while the row only follows the window's edge, with the window's width changed and the look
/// and the bar's form not, a name slides with its room, so one at rest is there at once and one on
/// its way keeps its way; otherwise it travels on the spring the tiles travel on, so a change of the
/// look, the form, the page or the open tab never changes a name's width in one frame. With no
/// spring every name is at its room at once. Gives the rooms and whether a name still moves.
pub(super) fn share_names(state: &Rc<RefCell<RowState>>, tabs: &mut [Tab], (look, room, form): (TabLook, f32, BarForm), (spring, now): (Option<Spring>, f64), window: &Window, cx: &App) -> (Vec<f32>, bool) {
	let open = tabs.iter().position(|tab| tab.open);
	let whole: Vec<f32> = tabs.iter().map(|tab| width(tab, look, tab.name_rooms.0, true, window, cx)).collect();
	let more = |count: usize| more_width(count, window, cx);
	let short = Shows::of(&whole, open, &more, f32::from(cx.look().tokens.size.bar_tile_h()), GAP).every_tab() - room;
	let rooms: Vec<(f32, f32)> = tabs.iter().map(|tab| tab.name_rooms).collect();
	let names: Vec<f32> = names_in(&rooms, open, short + spare(tabs)).into_iter().map(f32::floor).collect();
	let mut kept = state.borrow_mut();
	let sent = (f32::from(window.viewport_size().width), look, form == BarForm::Settled);
	let follows = kept.names_sent.replace(sent).is_some_and(|(width, was_look, settled)| width != sent.0 && was_look == sent.1 && settled && sent.2);
	kept.names.retain(|key, _| tabs.iter().any(|tab| tab.key == *key));
	let mut moving = false;
	for (tab, name) in tabs.iter_mut().zip(&names) {
		let channel = kept.names.entry(tab.key.clone()).or_insert_with(|| Channel::at(f64::from(*name), REST, now));
		if follows && spring.is_some() {
			channel.slide(f64::from(*name) - channel.target(), now);
		} else {
			channel.to(f64::from(*name), spring, now);
		}
		tab.name_w = channel.advance(now) as f32;
		moving |= channel.moving();
	}
	(names, moving)
}

/// Sends each tag's room toward open, or toward shut while the page says its words, and each tab's
/// `⋮` room toward showing while it is the open space's, on the spring the tiles travel on, so its
/// tab's width follows in one move and the tiles after it with it. A tag fades in once its room is
/// nearly open and out before its room closes (`motion::room`), so its words are never seen cut; with
/// `at_once` its fade is at its end on this frame. Under Reduce Motion nothing travels: a room is
/// there or gone at once, so a leaving tag goes with its room instead of holding it while it fades.
/// Gives whether a room still moves.
pub(super) fn share_tags(state: &Rc<RefCell<RowState>>, tabs: &mut [Tab], (spring, now, at_once): (Option<Spring>, f64, bool), window: &mut Window, cx: &mut App) -> bool {
	let more_of = |tab: &Tab| format!("more-{}", tab.key);
	let mut kept = state.borrow_mut();
	kept.tags.retain(|thing, _| tabs.iter().any(|tab| more_of(tab) == *thing || tab.tags.iter().any(|tag| tag.thing == *thing)));
	let mut moving = false;
	let reduced = cx.reduce_motion();
	let mut share = |thing: &str, show: bool| {
		let target = if show { 1. } else { 0. };
		let share = kept.tags.entry(thing.to_owned()).or_insert_with(|| Channel::at(target, TAG_REST, now));
		share.to(target, spring, now);
		let shown = share.advance(now).clamp(0., 1.) as f32;
		moving |= share.moving();
		shown
	};
	for tab in tabs.iter_mut() {
		tab.more = share(&more_of(tab), tab.has_more());
		for tag in &mut tab.tags {
			let id = ElementId::Name(format!("top-bar:tag:{}", tag.thing).into());
			let at_once = at_once || (reduced && tag.leaves());
			let room = Presence::moved_by(&id, !tag.leaves(), (|open: bool, _: &mut Window, _: &mut App| share(&tag.thing, open), at_once), window, cx);
			(tag.room, tag.fade) = (room.room, room.fade);
		}
	}
	moving
}
