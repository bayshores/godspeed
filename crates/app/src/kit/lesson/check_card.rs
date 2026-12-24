//! In-stream active check card for `Waits::Asking`: borderless `surface.raised` card rendered
//! inside the reading column under the shared `glide("check:{tool_call_id}")` key so submitting or
//! skipping smoothly collapses it into its `44 pt` `Block::Answered` row.

use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::base::Selectable as _;
use gpui_kit::component::input::TextareaState;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, Div, ElementId, Entity, FontWeight, HighlightStyle, Hsla, KeyDownEvent, Pixels, Role as A11yRole, SharedString, Stateful, StyledText, TestSupportExt as _, Window, div, px};
use gs_core::session::turn_cause::{DONT_KNOW, HINT_LINE, SIMPLER_LINE};

use super::choice_keys::how_sure;
use super::choices::choices;
use super::code_question;
use super::seen::LessonSeen;
use super::turn::typed_answer;
use crate::kit::{field, glass};
use crate::kit::keys::{Key, KeyKind};
use crate::kit::menu::{self, MenuItem};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::popup;
use crate::kit::tool_words::{is_plain, tool_words};
use crate::kit::words::{Role, Words, in_role};
use crate::kit::writing_row::OnPress;
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::glass::Glass;
use crate::look::compose::is_short;
use crate::motion::{self, Travel};
use crate::pages::lesson::{Answer, Asking, LessonPage};
use crate::derive::lesson_box::BrightKey;
use crate::reading::fitted_math;

const CARD_PAD: f32 = 20.;
/// The size and line of a choice question's letters, at the usual text size.
pub(super) const CHOICE_LETTERS: (f32, f32) = (22., 30.);
const STUCK_POPUP: &str = "lesson-stuck";

/// A question card's glass box, named `name`.
pub(super) fn card_box(name: &str, cx: &App) -> Stateful<Div> {
	v_flex().id(reg(name)).w_full().p(px(CARD_PAD)).gap(px(14.)).relative().child(glass::backdrop(cx.look().tokens.glass.card))
}

/// A question card's head: the question, its letters of a size and line and in an ink, and the pill
/// of its `tag`. `suffix` ends its names, so two cards share none. `lit` are the places Find lights
/// in the question, which it finds only in plain words. Those are drawn as they are written: read
/// as Markdown, `a*b + c*d` would lose its signs.
pub(super) fn card_head(question: &SharedString, ((size, line), ink): ((f32, f32), Hsla), tag: Option<&'static str>, suffix: &str, lit: Vec<(Range<usize>, HighlightStyle)>, window: &mut Window, cx: &mut App) -> Div {
	let words = if !is_plain(question) {
		fitted_math(&format!("lesson-question{suffix}"), question.clone(), window, cx).into_any_element()
	} else {
		div()
			.id(ElementId::Name(format!("lesson-question{suffix}:plain").into()))
			.role(A11yRole::Label)
			.aria_value(question.clone())
			.child(StyledText::new(question.clone()).with_highlights(lit))
			.into_any_element()
	};
	let tokens = &cx.look().tokens;
	let text_scale = tokens.type_.question.size / tokens.base_type.question.size;
	let prompt = in_role(Role::Question, ink, cx)
		.id(reg(&format!("lesson:question{suffix}")))
		.flex_1()
		.min_w_0()
		.text_size(px(size * text_scale))
		.line_height(px(line * text_scale))
		.font_weight(FontWeight::LIGHT)
		.child(words)
		.test_support();
	let kind_pill = tag.map(|tag| {
		div()
			.flex_none()
			.h(tokens.size.chip)
			.px(px(8.))
			.rounded(tokens.radius.block)
			.bg(tokens.surface.well)
			.flex()
			.items_center()
			.child(Words::new(tag, Role::Small, tokens.text.two).named("lesson", &format!("question-kind{suffix}")))
	});
	h_flex().w_full().min_w_0().items_start().gap(px(12.)).child(prompt).children(kind_pill)
}

/// Renders the active check card content (caller wraps it in `glide("check:{tool_call_id}")`).
pub(crate) fn check_card(
	page: &Entity<LessonPage>,
	asking: &Asking,
	seen: &LessonSeen,
	space_color: Option<usize>,
	width: Pixels,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	if page.read(cx).has_pending_written() {
		page.update(cx, |p, cx| p.flush_pending_written(window, cx));
	}

	let written_input = &seen.written_input;
	// A chat begun in a terminal writes its math as plain characters.
	let math_band = seen.folder.is_none();
	let is_code = asking.question.is_code();
	let is_choice = asking.question.is_choice() && !is_code;
	let inner_width = (width - px(CARD_PAD * 2.)).max(px(220.));
	let tokens = &cx.look().tokens;
	let letters = if is_choice {
		CHOICE_LETTERS
	} else if asking.question.question.len() <= 140 && !is_short(window) {
		(28., 36.)
	} else {
		(24., 32.)
	};
	let q_ink = if asking.sent.is_some() { tokens.text.two } else { tokens.text.one };
	let head = card_head(&asking.question.question, (letters, q_ink), asking.question.tag(), "", Vec::new(), window, cx);

	let mut body: Vec<AnyElement> = Vec::new();
	if is_code {
		body.push(code_question::draw(page, asking, seen.keys_rest(), window, cx));
	} else if is_choice {
		body.push(choices(page, asking, seen.keys_rest(), inner_width, space_color, window, cx));
		if asking.question.allow_other() && asking.sent.is_none() && asking.review_row.is_none() {
			body.push(written_answer_box(page, written_input, true, math_band, window, cx));
		}
		if let Some(told) = told_under_choices(asking) {
			body.push(typed_answer(&told, None, None, window, cx));
		}
	} else {
		if let Some(details) = asking.question.details() {
			let quiet = cx.look().tokens.text.two;
			body.push(tool_words("lesson", "question-details", details, (Role::Body, quiet), window, cx));
		}
		if let Some((answer, _)) = &asking.sent {
			let verdict = asking.judged.and(asking.sent.as_ref()).map(|(_, verdict)| *verdict);
			body.push(typed_answer(answer, verdict, asking.typed_right.as_ref(), window, cx));
		} else {
			body.push(written_answer_box(page, written_input, false, math_band, window, cx));
		}
	}

	let foot = (asking.sent.is_none() && asking.review_row.is_none()).then(|| check_foot(page, asking, seen, inner_width, window, cx));

	let moves = cx.look().moves.lesson;
	let (shown, risen) = asking.opened.map_or((1., 1.), |opened| {
		(opened.at(moves.turn, Duration::ZERO, Travel::Tone, window, cx), opened.at(moves.turn, Duration::ZERO, Travel::Place, window, cx))
	});

	let card = card_box("lesson:check-card", cx).child(head).children(body).children(foot).test_support();

	div().w_full().pt(moves.rise * (1. - risen)).opacity(shown).child(card).into_any_element()
}

/// What the options themselves don't show of the answer sent to them: the learner's own words, or
/// that they don't know, which a judged question's verdict line already says.
pub(crate) fn told_under_choices(asking: &Asking) -> Option<Answer> {
	let (answer, _) = asking.sent.as_ref().filter(|_| asking.review_row.is_none())?;
	match answer {
		Answer::DontKnow => asking.judged.is_none().then_some(Answer::DontKnow),
		_ => asking.own_words.clone().map(Answer::Typed),
	}
}

/// Multi-line input on the typing boxes' glass, owned by the check card (`ctl:lesson:check-input`).
/// A written question's answer (not `compact`, the box under a choice question) is drawn as math
/// above it while it is typed, when the chat shows a `math_band`.
fn written_answer_box(
	page: &Entity<LessonPage>,
	written_input: &Entity<TextareaState>,
	compact: bool,
	math_band: bool,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let id = ctl("lesson", "check-input");
	let (radius, side) = (cx.look().tokens.field.radius, cx.look().tokens.field.side);
	let min_h = if compact { px(64.) } else { px(88.) };
	let submit_page = page.clone();
	let well = field::area_box(id, "Your answer", written_input, (radius, side), |area| area, window, cx)
		.min_h(min_h)
		.on_key_down(move |event: &KeyDownEvent, _, cx| {
			let m = &event.keystroke.modifiers;
			if event.keystroke.key == "enter" && (m.platform || m.control) {
				submit_page.update(cx, |page, cx| page.submit_answer(cx));
				cx.stop_propagation();
			}
		})
		.test_support()
		.into_any_element();
	if compact || !math_band {
		return well;
	}
	let math = page.read(cx).written_math.read(cx);
	let (band, cannot) = (math.band(cx), math.cannot(cx));
	v_flex().w_full().gap(px(10.)).children(band).child(well).children(cannot).into_any_element()
}

/// Bottom row of the check card: `How sure?` replaces `Stuck?` once a choice is picked on a
/// confidence-rated choice check; `Skip` and `Answer` stay pinned on the right.
fn check_foot(
	page: &Entity<LessonPage>,
	asking: &Asking,
	seen: &LessonSeen,
	inner_width: Pixels,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let (is_review, view) = (asking.question.is_review(), &seen.view);
	let locked = (view.busy && !is_review) || seen.unsorted;
	let is_choice = asking.question.is_choice() && !asking.question.is_code();
	let show_sure = is_choice && asking.question.show_confidence() && !asking.picked_all.is_empty();
	let left_el = if show_sure {
		how_sure(page, asking, (inner_width - px(180.)).max(px(180.)), window, cx)
	} else {
		stuck_menu_key(page, locked, view.busy, window, cx)
	};
	let tokens = &cx.look().tokens;
	let skip_el = (!is_review).then(|| {
		let skip_page = page.clone();
		let key = Key::new(ctl("lesson", "skip"), KeyKind::Tile)
			.h(cx.look().tokens.size.key)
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

/// `Stuck?` compact menu button with 3 items: `I don't know`, `Give me a hint`, `Explain it simpler`.
/// The last two ask the teacher, who takes no question while it works (`busy`), so on a card from
/// earlier, which can be answered then, only the first shows.
fn stuck_menu_key(page: &Entity<LessonPage>, locked: bool, busy: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let open = !locked && popup::is_shown(STUCK_POPUP, cx);
	let trigger = Key::new(ctl("lesson", "hint"), KeyKind::Tile)
		.h(cx.look().tokens.size.key)
		.px(px(12.))
		.gap(px(6.))
		.disabled(locked)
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
		move |_| {
			let dont_know_page = menu_page.clone();
			let mut items = vec![MenuItem {
				id: "lesson-dont-know".into(),
				square: None,
				label: DONT_KNOW.into(),
				end: None,
				danger: false,
				on_pick: Rc::new(move |_, cx| dont_know_page.update(cx, LessonPage::dont_know)),
			}];
			if !busy {
				items.extend([("lesson-hint", HINT_LINE), ("lesson-simpler", SIMPLER_LINE)].map(|(id, line)| {
					let page = menu_page.clone();
					MenuItem {
						id: id.into(),
						square: None,
						label: line.into(),
						end: None,
						danger: false,
						on_pick: Rc::new(move |_, cx| page.update(cx, |p, cx| p.say(line.into(), cx))),
					}
				}));
			}
			items
		},
		window,
		cx,
	)
}

/// The check card's `Answer` key, which smoothly
/// cross-fades in `110 ms` between bright `KeyKind::Tile` and quiet `KeyKind::Tile` so only
/// the active `BrightKey` stays bright across the workspace.
pub(super) fn card_bright_key(
	thing: &'static str,
	words: SharedString,
	bright: bool,
	disabled: bool,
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
	let role = if lit >= 0.5 { Role::MainKey } else { Role::Key };
	let key = Key::new(id, KeyKind::Tile)
		.selected(tile)
		.h(cx.look().tokens.size.key)
		.px(px(14.))
		.fill_share(if tile { lit } else { 1. })
		.disabled(disabled)
		.child(Words::new(words, role, tokens.text.one).named("lesson", thing));
	let key = if disabled { key } else { key.on_click(move |_, window, cx| on_press(window, cx)) };
	let fading = 1. - lit;
	let under = (tile && lit < 1.).then(|| div().absolute().inset_0().opacity(fading).child(glass::backdrop(Glass { radius: tokens.radius.key, ..tokens.glass.tile })));
	div().id(if tile { "card-tile" } else { "card-plate" }).relative().flex_none().children(under).child(key).into_any_element()
}
