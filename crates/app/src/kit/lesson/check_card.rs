//! In-stream active check card for `Waits::Asking`: borderless `surface.raised` card rendered
//! inside the reading column under the shared `glide("check:{tool_call_id}")` key so submitting or
//! skipping smoothly collapses it into its `44 pt` `Block::Answered` row.

use std::rc::Rc;
use std::time::Duration;

use gpui_kit::base::{Interpolate as _, Selectable as _};
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, Entity, Focusable as _, FontWeight, KeyDownEvent, Pixels, Role as A11yRole, SharedString, TestSupportExt as _, Window, div, px};
use gs_core::session::turn_cause::{DONT_KNOW, HINT_LINE, SIMPLER_LINE};

use super::choice_keys::how_sure;
use super::choices::choices;
use super::code_question;
use super::turn::typed_answer;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::menu::{self, MenuItem};
use crate::kit::pixel;
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::popup;
use crate::kit::words::{Role, Words, in_role};
use crate::kit::writing_row::OnPress;
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::compose::is_short;
use crate::look::fonts::display_face;
use crate::motion::{self, Travel};
use crate::pages::lesson::{Asking, LessonPage};
use crate::pages::lesson_state::{BoxView, BrightKey};
use crate::reading::math_line;

const CARD_PAD: f32 = 20.;
const CARD_RADIUS: f32 = 10.;
const CARD_KEY_H: f32 = 36.;
const STUCK_POPUP: &str = "lesson-stuck";

/// Renders the active check card content (caller wraps it in `glide("check:{tool_call_id}")`).
#[expect(clippy::too_many_arguments, reason = "pure renderer taking the active check state and geometry")]
pub(crate) fn check_card(
	page: &Entity<LessonPage>,
	asking: &Asking,
	written_input: &Entity<TextareaState>,
	view: &BoxView,
	space_color: Option<usize>,
	width: Pixels,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	if page.read(cx).has_pending_written() {
		page.update(cx, |p, cx| p.flush_pending_written(window, cx));
	}

	let is_code = asking.question.is_code();
	let is_choice = asking.question.is_choice() && !is_code;
	let inner_width = (width - px(CARD_PAD * 2.)).max(px(220.));
	let tokens = &cx.look().tokens;
	let (q_size, q_line) = if is_choice {
		(px(22.), px(30.))
	} else if asking.question.question.len() <= 140 && !is_short(window) {
		(px(28.), px(36.))
	} else {
		(px(24.), px(32.))
	};
	let q_ink = if asking.sent.is_some() { tokens.text.two } else { tokens.text.one };
	let prompt = in_role(Role::Question, q_ink, cx)
		.id(reg("lesson:question"))
		.flex_1()
		.min_w_0()
		.font_family(display_face(q_size))
		.text_size(q_size)
		.line_height(q_line)
		.font_weight(FontWeight::LIGHT)
		.child(math_line("lesson-question", asking.question.question.clone()))
		.test_support();
	let kind_pill = asking.question.tag().map(|tag| {
		div()
			.flex_none()
			.h(tokens.size.chip)
			.px(px(8.))
			.rounded(tokens.radius.block)
			.bg(tokens.surface.well)
			.flex()
			.items_center()
			.child(Words::new(tag, Role::Small, tokens.text.two).named("lesson", "question-kind"))
	});
	let head = h_flex().w_full().min_w_0().items_start().gap(px(12.)).child(prompt).children(kind_pill);

	let mut body: Vec<AnyElement> = Vec::new();
	if is_code {
		body.push(code_question::draw(page, asking, view.busy, cx));
	} else if is_choice {
		body.push(choices(page, asking, view.busy, inner_width, space_color, window, cx));
		if asking.question.allow_other() && asking.sent.is_none() && asking.review_row.is_none() {
			body.push(written_answer_box(page, written_input, true, window, cx));
		}
	} else {
		if let Some(details) = asking.question.details() {
			body.push(Words::new(details.clone(), Role::Body, cx.look().tokens.text.two).named("lesson", "question-details").wraps().into_any_element());
		}
		if let Some((answer, _)) = &asking.sent {
			let verdict = asking.judged.and(asking.sent.as_ref()).map(|(_, verdict)| *verdict);
			body.push(typed_answer(answer, verdict, asking.typed_right.as_ref(), cx));
		} else {
			body.push(written_answer_box(page, written_input, false, window, cx));
		}
	}

	let foot = (asking.sent.is_none() && asking.review_row.is_none()).then(|| check_foot(page, asking, view, space_color, inner_width, window, cx));

	let (moves, card_fill) = {
		let look = cx.look();
		(look.moves.lesson, look.tokens.in_sheet_card_fill())
	};
	let (shown, risen) = asking.opened.map_or((1., 1.), |opened| {
		(opened.at(moves.turn, Duration::ZERO, Travel::Tone, window, cx), opened.at(moves.turn, Duration::ZERO, Travel::Place, window, cx))
	});

	let card = v_flex()
		.id(reg("lesson:check-card"))
		.w_full()
		.p(px(CARD_PAD))
		.gap(px(14.))
		.rounded(px(CARD_RADIUS))
		.bg(card_fill)
		.child(head)
		.children(body)
		.children(foot)
		.test_support();

	div().w_full().pt(moves.rise * (1. - risen)).opacity(shown).child(card).into_any_element()
}

/// Multi-line borderless `surface.well` input owned by the check card (`ctl:lesson:check-input`).
fn written_answer_box(
	page: &Entity<LessonPage>,
	written_input: &Entity<TextareaState>,
	compact: bool,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let id = ctl("lesson", "check-input");
	let focused = written_input.read(cx).focus_handle(cx).is_focused(window);
	let (move_focus, well_bg, ring, radius, font, body_size, body_line, ink) = {
		let look = cx.look();
		let t = &look.tokens;
		(look.moves.focus, t.surface.well, t.field.focus_border, t.field.radius, t.fonts.ui, t.type_.body.size, t.type_.body.line, t.text.one)
	};
	let ring_alpha = window.with_element_namespace(id.clone(), |window| {
		motion::to("ring", if focused { 1. } else { 0. }, move_focus, Travel::Tone, window, cx).clamp(0., 1.)
	});
	let inset_border = (ring_alpha > 0.01).then_some(ring.opacity(ring_alpha));
	let textarea = Textarea::new(written_input)
		.appearance(false)
		.font_family(font)
		.text_size(body_size)
		.line_height(body_line)
		.text_color(ink);
	let min_h = if compact { px(64.) } else { px(88.) };
	let submit_page = page.clone();
	div()
		.id(id)
		.role(A11yRole::TextInput)
		.aria_label("Your answer")
		.relative()
		.w_full()
		.min_h(min_h)
		.px(px(12.))
		.py(px(10.))
		.rounded(radius)
		.child(pixel::notched_backdrop(well_bg, inset_border))
		.on_key_down(move |event: &KeyDownEvent, _, cx| {
			let m = &event.keystroke.modifiers;
			if event.keystroke.key == "enter" && (m.platform || m.control) {
				submit_page.update(cx, |page, cx| page.submit_answer(cx));
				cx.stop_propagation();
			}
		})
		.child(textarea)
		.test_support()
		.into_any_element()
}

/// Bottom row of the check card: `How sure?` replaces `Stuck?` once a choice is picked on a
/// confidence-rated choice check; `Skip` and `Answer` stay pinned on the right.
fn check_foot(
	page: &Entity<LessonPage>,
	asking: &Asking,
	view: &BoxView,
	space_color: Option<usize>,
	inner_width: Pixels,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let is_review = asking.question.is_review();
	let locked = view.busy && !is_review;
	let is_choice = asking.question.is_choice() && !asking.question.is_code();
	let show_sure = is_choice && asking.question.show_confidence() && !asking.picked_all.is_empty();
	let left_el = if show_sure {
		how_sure(page, asking, (inner_width - px(180.)).max(px(180.)), window, cx)
	} else {
		stuck_menu_key(page, locked, window, cx)
	};
	let tokens = &cx.look().tokens;
	let skip_el = (!is_review).then(|| {
		let skip_page = page.clone();
		let key = Key::new(ctl("lesson", "skip"), KeyKind::OnRaised)
			.h(px(CARD_KEY_H))
			.px(px(14.))
			.disabled(locked)
			.child(Words::new("Skip", Role::Key, tokens.text.one).named("lesson", "skip"));
		if locked { key } else { key.on_click(move |_, _, cx| skip_page.update(cx, LessonPage::skip_question)) }
	});
	let submit_page = page.clone();
	let answer_el = card_bright_key(
		"answer",
		SharedString::from("Answer"),
		view.bright == BrightKey::Answer,
		!view.answer_ready || locked,
		space_color,
		Rc::new(move |_, cx| submit_page.update(cx, |page, cx| page.submit_answer(cx))),
		window,
		cx,
	);
	h_flex()
		.w_full()
		.flex_wrap()
		.items_center()
		.justify_between()
		.gap(px(8.))
		.child(left_el)
		.child(h_flex().flex_none().items_center().gap(px(8.)).children(skip_el).child(answer_el))
		.into_any_element()
}

/// `Stuck?` compact menu button with 3 items: `I don't know`, `Give me a hint`, `Make it simpler`.
fn stuck_menu_key(page: &Entity<LessonPage>, locked: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let open = !locked && popup::is_shown(STUCK_POPUP, cx);
	let trigger = Key::new(ctl("lesson", "hint"), KeyKind::OnRaised)
		.h(px(CARD_KEY_H))
		.px(px(12.))
		.gap(px(6.))
		.disabled(locked)
		.selected(open)
		.aria_expanded(open)
		.child(Words::new("Stuck?", Role::Key, tokens.text.one).named("lesson", "hint"))
		.child(PixelIcon::new(PixelGlyph::Chevron).rotate(90).size(px(10.)).color(tokens.text.two));
	if locked {
		return trigger.into_any_element();
	}
	let menu_page = page.clone();
	menu::menu_lazy(
		STUCK_POPUP,
		trigger,
		Anchor::TopLeft,
		move || {
			let dont_know_page = menu_page.clone();
			let hint_page = menu_page.clone();
			let simpler_page = menu_page.clone();
			vec![
				MenuItem {
					id: "lesson-dont-know".into(),
					square: None,
					label: DONT_KNOW.into(),
					end: None,
					danger: false,
					on_pick: Rc::new(move |_, cx| dont_know_page.update(cx, LessonPage::dont_know)),
				},
				MenuItem {
					id: "lesson-hint".into(),
					square: None,
					label: HINT_LINE.into(),
					end: None,
					danger: false,
					on_pick: Rc::new(move |_, cx| hint_page.update(cx, |p, cx| p.say(HINT_LINE.into(), cx))),
				},
				MenuItem {
					id: "lesson-simpler".into(),
					square: None,
					label: SIMPLER_LINE.into(),
					end: None,
					danger: false,
					on_pick: Rc::new(move |_, cx| simpler_page.update(cx, |p, cx| p.say(SIMPLER_LINE.into(), cx))),
				},
			]
		},
		window,
		cx,
	)
}

/// Primary card action key (`Answer` on check cards, `Continue` on checkpoint cards) that smoothly
/// cross-fades in `110 ms` between bright `KeyKind::Main` and quiet `KeyKind::OnRaised` so only
/// the active `BrightKey` stays bright across the workspace.
#[expect(clippy::too_many_arguments, reason = "shared card bright-key helper")]
pub(super) fn card_bright_key(
	thing: &'static str,
	words: SharedString,
	bright: bool,
	disabled: bool,
	space_color: Option<usize>,
	on_press: OnPress,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let id = ctl("lesson", thing);
	let focus_mv = cx.look().moves.focus;
	let lit = window.with_element_namespace(id.clone(), |window| {
		motion::to("bright", if bright { 1. } else { 0. }, focus_mv, Travel::Tone, window, cx).clamp(0., 1.)
	});
	let tokens = &cx.look().tokens;
	let tile = lit > 0.;
	let (target_ink, custom_fill) = match space_color {
		Some(idx) => (tokens.text.on_space, Some(tokens.spaces[idx % tokens.spaces.len()].fill)),
		None => (tokens.text.on_main, None),
	};
	let ink = tokens.text.one.interpolate(&target_ink, lit);
	let role = if lit >= 0.5 { Role::MainKey } else { Role::Key };
	let mut key = Key::new(id, if tile { KeyKind::Main } else { KeyKind::OnRaised });
	if tile
		&& let Some(fill) = custom_fill
	{
		key = key.fill(fill);
	}
	let key = key
		.h(px(CARD_KEY_H))
		.px(px(14.))
		.fill_share(if tile { lit } else { 1. })
		.disabled(disabled)
		.child(Words::new(words, role, ink).named("lesson", thing));
	let key = if disabled { key } else { key.on_click(move |_, window, cx| on_press(window, cx)) };
	let plate = tokens.keys.on_raised;
	let fading = 1. - lit;
	let under = (tile && lit < 1.).then(|| {
		div().absolute().top_0().left_0().right_0().bottom_0().child(pixel::key_backdrop(plate.face.rest.opacity(fading), tokens.radius.key))
	});
	div().id(if tile { "card-tile" } else { "card-plate" }).relative().flex_none().children(under).child(key).into_any_element()
}
