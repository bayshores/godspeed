//! The space page's one glass panel: the lesson tile (what to go on with), the Ask box, a Quick
//! check row while reviews are due, and the row that opens the Chats and files sheet. On a tab
//! switch the lesson tile's words slide, and a part one space has and the other has not fades and
//! closes up with the words; the panel and the rest hold still.

use std::rc::Rc;

use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, SharedString, TestSupportExt as _, Window, div, px};

use super::words::{Named, changing};
use super::{CHEVRON, PAGE};
use crate::derive::space_page::{Large, SpaceWords};
use crate::kit::glass;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::words::{Role, Words};
use crate::kit::writing_row::OnPress;
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::moves::Move;
use crate::motion::glide::glide_unless;
use crate::motion::{self, Travel, inert};
use crate::motion::words::Layer;

const PAD: f32 = 7.;
const GAP: f32 = 8.;
/// Between a tile's or a row's words and what stands at its end.
const INSIDE: f32 = 12.;

pub(crate) struct Panel {
	/// Goes on with the lesson tile's lesson; none when the space has nothing to go on with.
	pub(crate) on_lesson: Option<OnPress>,
	/// Whether another key is the view's one bright key (an open Quick check, or Send while the Ask
	/// box holds words to send), so the lesson tile is a plain tile.
	pub(crate) lesson_quiet: bool,
	/// The Ask box.
	pub(crate) ask: AnyElement,
	/// How much the Ask box keeps its own frame inside the panel: none while it is the panel's only
	/// part, so the two are one surface.
	pub(crate) framed: f32,
	/// The reviews due and what opens them, while any are due.
	pub(crate) quick_check: Option<(usize, OnPress)>,
	/// Opens the Chats and files sheet; none in an empty space, which has nothing to list.
	pub(crate) on_chats: Option<OnPress>,
}

/// The panel, and how tall this frame its parts that come and go are, with its sides above and
/// below: the page centers it on that and on the rest as last measured, so it moves on the same
/// frame as its parts and never turns back.
pub(super) fn panel(panel: Panel, layers: Vec<Layer<Rc<SpaceWords>>>, window: &mut Window, cx: &mut App) -> (AnyElement, f32) {
	let switching = layers.len() > 1;
	let lesson_share = eased("lesson", share(&layers, panel.on_lesson.is_some(), has_lesson), switching, window, cx);
	let quick_share = eased("quick-check", share(&layers, panel.quick_check.is_some(), has_due), switching, window, cx);
	let chats_share = eased("chats", share(&layers, panel.on_chats.is_some(), has_chats), switching, window, cx);
	let shown = last_shown(&layers, window, cx);
	let tokens = &cx.look().tokens;
	let kind = if panel.lesson_quiet { KeyKind::Tile } else { KeyKind::Lesson };
	let lesson_h = f32::from(tokens.size.lesson_tile) + GAP;
	let lesson = (lesson_share > 0.).then(|| {
		let tile = lesson_tile(&drawn_from(&layers, shown.lesson, has_lesson), kind, panel.on_lesson, cx);
		div().w_full().h(px(lesson_h * lesson_share)).opacity(lesson_share).overflow_hidden().child(tile)
	});
	let quick_check = (quick_share > 0.).then(|| {
		let row = match panel.quick_check {
			Some((due, on_press)) => quick_row(PAGE, due, Some(on_press), cx),
			None => leaving_part(&drawn_from(&layers, shown.quick_check, has_due), has_due, |words, page, cx| quick_row(page, words.due, None, cx), cx),
		};
		below(row, quick_share, cx)
	});
	let chats = (chats_share > 0.).then(|| {
		let row = match panel.on_chats {
			Some(on_chats) => chats_row(PAGE, Some(on_chats), cx),
			None => leaving_part(&drawn_from(&layers, shown.chats, has_chats), has_chats, |_, page, cx| chats_row(page, None, cx), cx),
		};
		below(row, chats_share, cx)
	});
	let moving = lesson_h * lesson_share + row_h(cx) * (quick_share + chats_share) + 2. * PAD * panel.framed;
	let parts = v_flex().w_full().children(lesson).child(panel.ask).children(quick_check).children(chats);
	// The parts move by themselves while a switch's layers overlap and on every frame the parts that
	// come and go change height, a long frame or Reduce Motion included, so the box follows them.
	let last = window.use_keyed_state(ElementId::Name(format!("{PAGE}:moving").into()), cx, |_, _| moving);
	let follow = switching || *last.read(cx) != moving;
	last.update(cx, |kept, _| *kept = moving);
	let panel = v_flex()
		.id(reg(&format!("{PAGE}:panel")))
		.relative()
		.w_full()
		.p(px(PAD * panel.framed))
		.child(glass::backdrop(cx.look().tokens.glass.panel))
		.child(glide_unless(&format!("{PAGE}-panel"), follow, parts, window, cx))
		.test_support()
		.into_any_element();
	(panel, moving)
}

/// A row under the Ask box with the gap above it.
fn row_h(cx: &App) -> f32 {
	GAP + f32::from(cx.look().tokens.size.key)
}

/// How much of a part shows, 0 to 1: the share of the drawn layers' opacity in layers that have it,
/// so a part every layer has stays whole however many switches overlap. The newest layer has it
/// when `live`; a layer a switch replaces has it when its words do.
fn share(layers: &[Layer<Rc<SpaceWords>>], live: bool, has: impl Fn(&SpaceWords) -> bool) -> f32 {
	let Some((newest, leaving)) = layers.split_last() else { return 0. };
	let all = newest.opacity + leaving.iter().map(|layer| layer.opacity).sum::<f32>();
	let with = if live { newest.opacity } else { 0. } + leaving.iter().filter(|layer| has(&layer.words)).map(|layer| layer.opacity).sum::<f32>();
	// The first frame of a change can draw every layer clear; the newest words decide then.
	if all <= f32::EPSILON { return if live { 1. } else { 0. } }
	(with / all).min(1.)
}

fn has_lesson(words: &SpaceWords) -> bool {
	words.lesson.is_some()
}

fn has_due(words: &SpaceWords) -> bool {
	words.due > 0
}

fn has_chats(words: &SpaceWords) -> bool {
	words.large != Large::Empty
}

/// The newest words that had each part, kept from frame to frame. A part still closing after its
/// words left (on a resting page, or after the switch that sent them away has ended) is drawn from
/// them, so it goes out whole: its words, its count and its name.
#[derive(Clone, Default)]
struct LastShown {
	lesson: Option<Rc<SpaceWords>>,
	quick_check: Option<Rc<SpaceWords>>,
	chats: Option<Rc<SpaceWords>>,
}

fn last_shown(layers: &[Layer<Rc<SpaceWords>>], window: &mut Window, cx: &mut App) -> LastShown {
	let kept = window.use_keyed_state(ElementId::Name(format!("{PAGE}:last-shown").into()), cx, |_, _| LastShown::default());
	if let Some(newest) = layers.last() {
		let words = &newest.words;
		kept.update(cx, |kept, _| {
			for (has, part) in [(has_lesson(words), &mut kept.lesson), (has_due(words), &mut kept.quick_check), (has_chats(words), &mut kept.chats)] {
				if has {
					*part = Some(words.clone());
				}
			}
		});
	}
	kept.read(cx).clone()
}

/// The layers a part is drawn from: the drawn ones while one of them has it, else the newest words
/// that had it, as one layer in the newest's place.
fn drawn_from(layers: &[Layer<Rc<SpaceWords>>], kept: Option<Rc<SpaceWords>>, has: fn(&SpaceWords) -> bool) -> Vec<Layer<Rc<SpaceWords>>> {
	match (layers.iter().any(|layer| has(&layer.words)), kept, layers.last()) {
		(false, Some(words), Some(newest)) => vec![Layer { words, ..newest.clone() }],
		_ => layers.to_vec(),
	}
}

/// A part's `share` as drawn: on a switch the layers' own, which move with the words; on a resting
/// page a part that comes or goes glides, so the parts under it travel instead of jumping.
fn eased(part: &str, share: f32, switching: bool, window: &mut Window, cx: &mut App) -> f32 {
	let mv = if switching { Move::NONE } else { cx.look().moves.glide };
	motion::to(format!("{PAGE}-{part}-share"), share, mv, Travel::Place, window, cx)
}

/// A part the live words no longer have, drawn from the newest layer that has it (see `drawn_from`),
/// named as leaving and taking no press.
fn leaving_part(layers: &[Layer<Rc<SpaceWords>>], has: fn(&SpaceWords) -> bool, draw: impl Fn(&SpaceWords, &str, &App) -> AnyElement, cx: &App) -> AnyElement {
	// A part is drawn only with a share, and a share above 0 means some words had it, so these do.
	let Some(layer) = layers.iter().rev().find(|layer| has(&layer.words)) else { return div().into_any_element() };
	inert(div().w_full().child(draw(&layer.words, &Named::of(layer, false).page, cx))).into_any_element()
}

/// A row under the Ask box, shown by `share`: faded, and as tall as that share of the row and the
/// gap above it, so the parts below close up as it goes.
fn below(row: AnyElement, share: f32, cx: &App) -> gpui_kit::Div {
	div().w_full().h(px(row_h(cx) * share)).opacity(share).overflow_hidden().child(div().pt(px(GAP)).child(row))
}

/// The lesson tile: the lesson's name, how far along it is, and the way in; it takes no press while
/// only the words a switch replaces have a lesson.
fn lesson_tile(layers: &[Layer<Rc<SpaceWords>>], kind: KeyKind, on_lesson: Option<OnPress>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let name = changing(layers, |words, named, cx| words.lesson.as_ref().map(|(name, _)| Words::new(name.clone(), Role::Section, cx.look().tokens.text.one).named(&named.page, "lesson-name").medium().cut().into_any_element()), cx);
	let count = changing(layers, |words, named, cx| words.lesson.as_ref().and_then(|(_, count)| count.clone()).map(|count| Words::new(count, Role::Count, cx.look().tokens.text.two).named(&named.page, "lesson-count").into_any_element()), cx);
	let label: SharedString = layers.iter().rev().find_map(|layer| layer.words.lesson.as_ref()).map_or_else(SharedString::default, |(name, _)| name.clone());
	let key = Key::new(ctl(PAGE, "lesson"), kind)
		.aria_label(label)
		.w_full()
		.h(tokens.size.lesson_tile)
		.px(tokens.size.lesson_side)
		.gap(px(INSIDE))
		.corner(tokens.radius.large)
		.child(div().flex_1().min_w_0().child(name))
		.child(div().flex_none().child(count))
		.child(PixelIcon::new(PixelGlyph::Chevron).size(px(CHEVRON)).color(tokens.text.two));
	match on_lesson {
		Some(on_lesson) => key.on_click(move |_, window, cx| on_lesson(window, cx)).into_any_element(),
		None => inert(div().w_full().child(key)).into_any_element(),
	}
}

fn quick_row(page: &str, due: usize, on_press: Option<OnPress>, cx: &App) -> AnyElement {
	let due = Words::new(format!("{due} due"), Role::Count, cx.look().tokens.text.two).named(page, "quick-check-due");
	row(page, "quick-check", "Quick check", due.into_any_element(), on_press, cx)
}

fn chats_row(page: &str, on_press: Option<OnPress>, cx: &App) -> AnyElement {
	let chevron = PixelIcon::new(PixelGlyph::Chevron).size(px(CHEVRON)).color(cx.look().tokens.text.two);
	row(page, "chats-and-files", "Chats and files", chevron.into_any_element(), on_press, cx)
}

/// A row of the panel: its words, what stands at its end, and what it opens.
fn row(page: &str, thing: &str, words: &'static str, end: AnyElement, on_press: Option<OnPress>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let key = Key::new(ctl(page, thing), KeyKind::Quiet)
		.aria_label(words)
		.w_full()
		.h(tokens.size.key)
		.px(tokens.size.lesson_side)
		.gap(px(INSIDE))
		.corner(tokens.radius.row)
		.child(div().flex_1().min_w_0().child(Words::new(words, Role::Ui, tokens.text.two).named(page, thing)))
		.child(end);
	match on_press {
		Some(on_press) => key.on_click(move |_, window, cx| on_press(window, cx)).into_any_element(),
		None => key.into_any_element(),
	}
}
