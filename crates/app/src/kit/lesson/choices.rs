//! A choice question's answer control in Your turn: its choice rows, "How sure?" once one is
//! picked, and after the verdict the rows washed right or wrong with the verdict's word, and the
//! line under them that a wrong answer or "I don't know" gets.

use gpui_kit::assets::IconName;
use gpui_kit::base::Selectable as _;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Hsla, Pixels, TestSupportExt as _, Window, div, px};

use crate::derive::lesson::{Verdict, answer_was, letter};
use crate::derive::progress::CONFIDENCE_WORDS;
use crate::kit::focus;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::motion::moment::Moment;
use crate::motion::{self, Travel, glide::glide};
use crate::pages::lesson::{Answer, Asking, LessonPage};

/// The least width a choice takes beside the others; narrower, the four make a two by two grid.
const SIDE_BY_SIDE: f32 = 150.;
const APART: f32 = 8.;
/// The least width of a row that holds the verdict's word at its end; narrower, the word sits under
/// the choice's words.
const WORD_BESIDE: f32 = 300.;

/// How a choice row is drawn once the answer is sent.
#[derive(Clone, Copy, PartialEq)]
enum Mark {
	/// Not marked: before the verdict, or neither picked nor right.
	None,
	Right,
	Wrong,
}

/// The rows of the question in `asking`, `width` wide: up to four in a row where each keeps
/// `SIDE_BY_SIDE`, else two by two.
pub(crate) fn choices(page: &Entity<LessonPage>, asking: &Asking, busy: bool, width: Pixels, window: &mut Window, cx: &mut App) -> AnyElement {
	let judged = asking.sent.as_ref().zip(asking.judged);
	let options = asking.question.choices();
	let right = asking.question.right_indices();
	let max_per_row = options.len().clamp(1, 4);
	let per_row = if max_per_row <= 2 || (width - px(APART) * (max_per_row - 1) as f32) / max_per_row as f32 >= px(SIDE_BY_SIDE) { max_per_row } else { 2 };
	let beside = (width - px(APART) * (per_row - 1) as f32) / per_row as f32 >= px(WORD_BESIDE);
	let rows: Vec<AnyElement> = options
		.iter()
		.enumerate()
		.map(|(at, option)| {
			let mark = match judged {
				Some(((Answer::Picked(picked), Verdict::Right), _)) if *picked == at => Mark::Right,
				Some(((Answer::Picked(picked), _), _)) if *picked == at => Mark::Wrong,
				Some(_) if right.contains(&at) => Mark::Right,
				_ => Mark::None,
			};
			let picked = asking.picked == Some(at);
			let open = asking.sent.is_none() && !busy;
			row(page, at, option.label.as_ref(), picked, open, (mark, judged.map(|(_, moment)| moment), beside), window, cx)
		})
		.collect();
	let mut rows = rows.into_iter();
	// The tiles of a line stretch to its tallest, each with its content centred.
	let lines = (0..options.len().div_ceil(per_row)).map(|_| h_flex().w_full().items_stretch().gap(px(APART)).children(rows.by_ref().take(per_row).map(|row| div().flex_1().min_w_0().flex().flex_col().child(row))));
	let sure = how_sure(page, asking, width, window, cx);
	let after = judged.and_then(|((answer, verdict), _)| after_line(asking, answer, *verdict, cx));
	v_flex().id(reg("lesson:choices")).w_full().gap(px(APART)).children(lines).child(sure).children(after).test_support().into_any_element()
}

/// One choice: its letter tile and its words. Picked, the tile turns near white; marked, the row
/// takes its wash, the tile a check or a cross, and the picked one the verdict's word at its end,
/// or under its words where the row is narrow.
#[expect(clippy::too_many_arguments, reason = "a row's place, words and state are all it is drawn from")]
fn row(page: &Entity<LessonPage>, at: usize, label: &str, picked: bool, open: bool, (mark, judged, beside): (Mark, Option<Moment>, bool), window: &mut Window, cx: &mut App) -> AnyElement {
	let thing = format!("choice-{at}");
	let moves = cx.look().moves.lesson;
	let tokens = &cx.look().tokens;
	let (tile_fill, tile_ink) = if picked && mark == Mark::None { (tokens.text.one, tokens.text.on_main) } else { (tokens.surface.track, tokens.text.two) };
	let (tile_fill, tile_ink) = window.with_element_namespace(ctl("lesson", &thing), |window| (motion::to("tile", tile_fill, moves.verdict, Travel::Tone, window, cx), motion::to("ink", tile_ink, moves.verdict, Travel::Tone, window, cx)));
	let tokens = &cx.look().tokens;
	let (shown, slid) = judged.map_or((1., 1.), |judged| (judged.at(moves.verdict, std::time::Duration::ZERO, Travel::Tone, window, cx), judged.at(moves.verdict, std::time::Duration::ZERO, Travel::Place, window, cx)));
	let tile_mark = match mark {
		Mark::None => Words::new(letter(at).to_string(), Role::Key, tile_ink).named("lesson", &format!("{thing}-letter")).into_any_element(),
		Mark::Right => div().opacity(shown).child(Icon::new(IconName::Check).size(px(14.)).text_color(tokens.status.right)).into_any_element(),
		Mark::Wrong => div().opacity(shown).child(Icon::new(IconName::Close).size(px(14.)).text_color(tokens.status.wrong)).into_any_element(),
	};
	let tile = div().size(px(24.)).flex_none().flex().items_center().justify_center().rounded(px(6.)).bg(tile_fill).child(tile_mark);
	let label = Words::new(label.to_owned(), Role::Talk, tokens.text.one).named("lesson", &thing).wraps();
	let word = (picked && mark != Mark::None).then(|| {
		let (said, color) = if mark == Mark::Right { (Verdict::Right.word(), tokens.status.right) } else { (Verdict::Wrong.word(), tokens.status.wrong) };
		div().flex_none().ml(px(4. * (1. - slid))).opacity(shown).child(Words::new(said, Role::Key, color).named("lesson", &format!("{thing}-verdict")))
	});
	let (words, word) = if beside { (v_flex().flex_1().min_w_0().child(label), word) } else { (v_flex().flex_1().min_w_0().gap(px(2.)).child(label).children(word), None) };
	let parts: Vec<AnyElement> = [tile.into_any_element(), words.into_any_element()].into_iter().chain(word.map(IntoElement::into_any_element)).collect();
	if open {
		let page = page.clone();
		let key = Key::new(ctl("lesson", &thing), KeyKind::Flat).selected(picked).w_full().min_h(px(48.)).px(px(14.)).py(px(12.)).gap(px(10.)).corner(tokens.radius.row).children(parts);
		let key = key.on_click(move |_, _, cx| page.update(cx, |page, cx| page.pick(at, cx)));
		return div().w_full().flex_1().flex().flex_col().rounded(tokens.radius.row).bg(tokens.surface.page).child(key.flex_1()).into_any_element();
	}
	let wash = match mark {
		Mark::Right => tokens.status.right_wash,
		Mark::Wrong => tokens.status.wrong_wash,
		Mark::None if picked => tokens.surface.selected,
		Mark::None => tokens.surface.page,
	};
	let fill = window.with_element_namespace(ctl("lesson", &thing), |window| motion::to("wash", wash, moves.verdict, Travel::Tone, window, cx));
	h_flex()
		.id(reg(&format!("lesson:{thing}")))
		.w_full()
		.flex_1()
		.min_h(px(48.))
		.px(px(14.))
		.py(px(12.))
		.gap(px(10.))
		.rounded(cx.look().tokens.radius.row)
		.bg(fill)
		.children(parts)
		.test_support()
		.into_any_element()
}

/// The room "How sure?", its blocks and the widest level's word take in one row; narrower, the
/// label sits on its own line above the blocks.
const SURE_ONE_ROW: f32 = 372.;
/// The room held for the level's word, so picking a level moves nothing.
const SURE_WORD: f32 = 116.;

fn how_sure(page: &Entity<LessonPage>, asking: &Asking, width: Pixels, window: &mut Window, cx: &mut App) -> AnyElement {
	let shown = asking.picked.is_some();
	let target = if shown { 1. } else { 0. };
	let share = motion::to("lesson:how-sure", target, cx.look().moves.lesson.turn, Travel::Tone, window, cx);
	let risen = motion::to("lesson:how-sure-rise", target, cx.look().moves.lesson.turn, Travel::Place, window, cx);
	let blocks: Vec<AnyElement> = if shown { (1..=5).map(|level| sure_block(page, asking, level, window, cx)).collect() } else { Vec::new() };
	let tokens = &cx.look().tokens;
	let content = shown.then(|| {
		let word = asking.sure.map(|sure| Words::new(CONFIDENCE_WORDS[sure - 1], Role::Body, tokens.text.two).named("lesson", "sure-word"));
		let label = Words::new("How sure?", Role::Body, tokens.text.two).named("lesson", "how-sure");
		let rating = h_flex().gap(px(12.)).child(h_flex().flex_none().gap(px(4.)).children(blocks)).child(div().w(px(SURE_WORD)).flex_none().children(word));
		let rows = if width >= px(SURE_ONE_ROW) { h_flex().gap(px(12.)).child(label).child(rating) } else { v_flex().gap(px(8.)).child(label).child(rating) };
		rows.pt(px(4. + 4. * (1. - risen))).opacity(share)
	});
	glide("lesson:how-sure", div().w_full().children(content), window, cx)
}

/// The block of sure `level`, lit up to the level picked: a key until the answer is sent.
fn sure_block(page: &Entity<LessonPage>, asking: &Asking, level: usize, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let lit = asking.sure.is_some_and(|sure| level <= sure);
	let fill: Hsla = if lit { tokens.text.one } else { tokens.surface.track };
	let block = div().w(px(28.)).h(px(16.)).rounded(px(3.)).bg(fill);
	let id = ctl("lesson", &format!("sure-{level}"));
	if asking.sent.is_some() {
		return div().id(reg(&format!("lesson:sure-{level}"))).child(block).test_support().into_any_element();
	}
	let (page, tip) = (page.clone(), format!("{level}, {}", CONFIDENCE_WORDS[level - 1]));
	let key = div().id(id.clone()).cursor_pointer().child(block).tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx)).on_click(move |_, _, cx| page.update(cx, |page, cx| page.rate(level, cx))).test_support();
	focus::take(key, &id, px(3.), window, cx).into_any_element()
}

/// Under the choices after a verdict: the line naming the right choice for a wrong answer, and
/// "Didn't know" after "I don't know".
fn after_line(asking: &Asking, answer: &Answer, verdict: Verdict, cx: &App) -> Option<AnyElement> {
	let tokens = &cx.look().tokens;
	let line = match (answer, verdict) {
		(Answer::DontKnow, _) => Words::new(Verdict::DidntKnow.word(), Role::Body, tokens.text.two),
		(_, Verdict::Wrong) => {
			let options = asking.question.choices();
			let right: Vec<(usize, &str)> = asking.question.right_indices().iter().filter_map(|at| options.get(*at).map(|opt| (*at, opt.label.as_ref()))).collect();
			Words::new(answer_was(&right)?, Role::Body, tokens.text.two)
		}
		_ => return None,
	};
	Some(line.named("lesson", "answer-was").wraps().into_any_element())
}
