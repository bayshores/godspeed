//! Command's foot bar along the bottom, on the floor, every control in it the same flat key. At its
//! left the teacher key, which opens and closes Activity and says what the teacher is doing; while
//! the teacher works its square breathes and the loader line sweeps along the bar's top edge. After
//! it, the soonest deadline in its last day. At its right on Home, the picked thing's keys with its
//! main key last, filled with its space's colour, and on Home and the lesson "Actions". At a narrow
//! window the picked thing's other keys, the teacher's step and the deadline's name fold away.

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::base::Selectable as _;
use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{Animation, AnimationExt as _, AnyElement, App, Hsla, TestSupportExt as _, Window, div, linear_color_stop, linear_gradient, px};

use super::home::listed;
use super::tokens::{KEY, ink, space_key};
use crate::derive::nearest::Nearest;
use crate::frame::{Frame, act, go_to};
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::lead_keys::{Weight, attach, lead_keys};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::compose::FrameParts;
use crate::pages::activity::ActivityRow;
use crate::pages::home::HomeModel;
use crate::pages::home_next::Lead;
use crate::pages::{Place, SpacePage};

const FOOT: f32 = 48.;
const SIDE: f32 = 12.;
const TEACHER_SQUARE: f32 = 12.;
const LAST_DAY: f32 = 20.;
/// Between the picked thing's other keys and its main key.
const BEFORE_MAIN: f32 = 16.;
const LOADER: f32 = 200.;
const BREATH: Duration = Duration::from_millis(1600);
/// One sweep of the loader line across the bar; it sweeps back in the same time.
const SWEEP: Duration = Duration::from_millis(2000);

pub(super) fn foot_bar(parts: &FrameParts, narrow: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let working = !parts.watched.is_empty() && !parts.watched.contains(&ActivityRow::Replied);
	let teacher = teacher_key(parts, working, narrow, window, cx);
	let last_day = parts.nearest.iter().find(|near| near.last_day).map(|near| last_day_key(parts, near, narrow, window, cx));
	let home = parts.home.as_deref().filter(|home| parts.place == Place::Home && listed(home));
	let keys = home.map(|home| picked_keys(home, Keys::InBar { narrow }, window, cx)).unwrap_or_default();
	let actions = matches!(parts.place, Place::Home | Place::Lesson).then(|| {
		let key = if narrow { keys::icon("foot", "actions", IconName::Ellipsis, "Actions", cx) } else { flat("actions", "Actions", cx) };
		key.on_click(go_to(&parts.frame, Place::Outside("Actions"), window))
	});
	let tokens = &cx.look().tokens;
	let loader = working.then(|| loader(tokens.text.one, window.viewport_size().width, cx));
	let row = h_flex().size_full().px(px(SIDE)).gap(px(8.)).child(teacher).children(last_day).child(div().flex_1()).children(keys).children(actions);
	div().id(reg("foot")).relative().w_full().h(px(FOOT)).flex_none().bg(tokens.surface.frame).child(row).children(loader).test_support().into_any_element()
}

/// A flat bar key with `words`, named `ctl:foot:<thing>`.
fn flat(thing: &str, words: &'static str, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	Key::new(ctl("foot", thing), KeyKind::Flat).h(px(KEY)).px(tokens.space.key_side).child(Words::new(words, Role::Key, tokens.text.two).named("foot", thing))
}

/// The teacher's square and name, and what it is doing while it works: the key that opens and
/// closes Activity, with the selected fill while Activity is open.
fn teacher_key(parts: &FrameParts, working: bool, narrow: bool, window: &Window, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let step = parts.watched.iter().rev().find_map(|row| match row {
		ActivityRow::Step(step) if working && !narrow => Some(*step),
		_ => None,
	});
	let square = div().size(px(TEACHER_SQUARE)).flex_none().rounded(px(3.)).bg(if working { tokens.text.one } else { tokens.text.three });
	let square = if working && !cx.reduce_motion() {
		square
			.with_animation("foot:breath", Animation::new(BREATH).repeat(), |square, delta| {
				let wave = (1. - (std::f32::consts::TAU * delta).cos()) / 2.;
				square.opacity(1. - 0.55 * wave)
			})
			.into_any_element()
	} else {
		square.into_any_element()
	};
	let step = step.map(|step| div().min_w_0().flex().child(Words::new(step, Role::Ui, tokens.text.two).named("foot", "step").cut()));
	Key::new(ctl("foot", "teacher"), KeyKind::Flat)
		.h(px(KEY))
		.min_w_0()
		.flex_shrink(1.)
		.px(tokens.space.key_side)
		.gap(px(8.))
		.selected(parts.activity.is_open())
		.child(square)
		.child(Words::new(parts.teacher.clone(), Role::Ui, tokens.text.one).named("foot", "teacher"))
		.children(step)
		.on_click(act(&parts.frame, window, Frame::toggle_activity))
		.into_any_element()
}

/// The soonest deadline in its last day: a square in its space's colour with the hours left in the
/// space's ink, then its name, which leads to its space's Deadlines.
fn last_day_key(parts: &FrameParts, near: &Nearest, narrow: bool, window: &Window, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let hours = Words::new(near.short.clone(), Role::Count, ink(near.colour)).named("foot", "deadline-left");
	let square = div().min_w(px(LAST_DAY)).h(px(LAST_DAY)).px(px(3.)).flex_none().rounded(px(5.)).bg(tokens.spaces[near.colour % 8].fill).flex().items_center().justify_center().child(hours);
	let name = (!narrow).then(|| div().min_w_0().flex().child(Words::new(near.name.clone(), Role::Ui, tokens.text.two).named("foot", "deadline").cut()));
	let page = Place::Space { id: near.space_id.clone(), page: SpacePage::Deadlines };
	Key::new(ctl("foot", "deadline"), KeyKind::Flat).h(px(KEY)).min_w_0().flex_shrink(1.).px(px(6.)).gap(px(8.)).child(square).children(name).on_click(go_to(&parts.frame, page, window)).into_any_element()
}

/// The loader line along the bar's top edge, `across` wide: two halves fading in and out of
/// `colour`, sweeping to the far end and back. It stands still under reduced motion.
fn loader(colour: Hsla, across: gpui_kit::Pixels, cx: &App) -> AnyElement {
	let half = |from: Hsla, to: Hsla| div().w(px(LOADER / 2.)).h_full().bg(linear_gradient(90., linear_color_stop(from, 0.), linear_color_stop(to, 1.)));
	let line = div().absolute().top_0().left_0().h(px(1.)).w(px(LOADER)).flex().child(half(colour.opacity(0.), colour)).child(half(colour, colour.opacity(0.)));
	if cx.reduce_motion() {
		return line.into_any_element();
	}
	let travel = f32::from(across) - LOADER;
	line.with_animation("foot:loader", Animation::new(SWEEP * 2).repeat(), move |line, delta| {
		// There and back, easing in and out each way.
		let way = if delta < 0.5 { delta * 2. } else { 2. - delta * 2. };
		let eased = way * way * (3. - 2. * way);
		line.left(px(travel * eased))
	})
	.into_any_element()
}

/// Where the picked thing's keys are drawn.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Keys {
	/// In the foot bar, flat; at a narrow window only the main key.
	InBar { narrow: bool },
	/// Inside the lead object of a sparse Home, raised.
	InPage,
}

/// The picked thing's keys, the main one last in its space's colour (the graphite key where it
/// belongs to no space); where it has no main key, its last key is drawn as one.
pub(super) fn picked_keys(home: &HomeModel, place: Keys, window: &Window, cx: &App) -> Vec<AnyElement> {
	let Some(next) = home.next.ready() else { return Vec::new() };
	let lead = &next.lead;
	let colour = match lead {
		Lead::Week { colour, .. } => Some(*colour),
		Lead::Next { colour, .. } => *colour,
		Lead::Nothing => None,
	};
	let keys = lead_keys(home, lead);
	let main_at = keys.iter().rposition(|key| key.weight == Weight::Main).unwrap_or(keys.len().saturating_sub(1));
	let tokens = &cx.look().tokens;
	let kind = if place == Keys::InPage { KeyKind::Plain } else { KeyKind::Flat };
	let mut drawn = Vec::new();
	for (at, key) in keys.iter().enumerate() {
		if at != main_at && place == (Keys::InBar { narrow: true }) {
			continue;
		}
		let words = if at == main_at { colour.map_or(tokens.text.one, ink) } else { tokens.text.two };
		let role = if at == main_at { Role::Strong } else { Role::Key };
		let base = Key::new(ctl("home", key.thing), kind).h(px(KEY)).px(tokens.space.key_side).child(Words::new(key.words.clone(), role, words).named("home", key.thing));
		let base = match (at == main_at, colour) {
			(true, Some(colour)) => base.tones(space_key(colour, cx)),
			(true, None) => base.tones(tokens.keys.main),
			(false, _) => base,
		};
		if at == main_at && !drawn.is_empty() {
			drawn.push(div().w(px(BEFORE_MAIN - 8.)).flex_none().into_any_element());
		}
		drawn.push(attach(base, &key.does, home, window));
	}
	drawn
}
