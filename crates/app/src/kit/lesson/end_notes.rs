//! Compact Obsidian / notes-folder strip at the foot of the lesson's reading column.
//! Sits inside the reading scroll (never pinned over the lesson text), glides in smoothly when
//! notes arrive live, swaps status text as saving finishes, lets each saved note open straight in
//! Obsidian (or the system file browser), and glides shut on dismiss or once the learner sends a
//! new message.

use std::time::Duration;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Hsla, SharedString, TestSupportExt as _, Window, div, px, rgb};

use super::book::BLOCKS_APART;
use crate::os::open::file_browser_name;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::pixel;
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::settings::open_label;
use crate::kit::sheet::inset;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::motion::Travel;
use crate::motion::glide::glide;
use crate::motion::moment::Moment;
use crate::motion::swap::Swap;
use crate::pages::lesson::LessonPage;
use crate::records::lesson_sheets::{EndNotesData, NoteKind, VaultNoteCard};

/// Renders the glided Obsidian / notes-folder strip at the end of the reading column.
/// Collapses smoothly to zero height when hidden so it takes no space until notes are shown.
pub(crate) fn end_notes_block(
	page: &Entity<LessonPage>,
	notes: Option<&EndNotesData>,
	arrived: Option<Moment>,
	accent: Hsla,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let content = match notes.filter(|n| !n.pages.is_empty()) {
		Some(notes) => end_notes_strip(page, notes, arrived, accent, window, cx),
		None => div().w_full().into_any_element(),
	};
	glide("lesson:end-notes", content, window, cx)
}

fn end_notes_strip(
	page: &Entity<LessonPage>,
	notes: &EndNotesData,
	arrived: Option<Moment>,
	accent: Hsla,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let (glide_move, turn_move, next_moves) = {
		let moves = &cx.look().moves;
		(moves.glide, moves.lesson.turn, moves.next)
	};
	let opacity = arrived.map_or(1., |moment| {
		// While the strip glides open, keep the reading column following its growth rather than
		// misreading the taller scroll bounds as a manual drag upward.
		if moment.at(glide_move, Duration::ZERO, Travel::Place, window, cx) < 1. {
			page.read(cx).let_go_of_view();
		}
		moment.at(turn_move, Duration::ZERO, Travel::Tone, window, cx)
	});

	let status_line = notes.saved_line.clone();
	let swap = window.use_keyed_state("lesson:end-notes-status", cx, |_, _| Swap::new(status_line.clone()));
	let drawn = swap.update(cx, |swap, cx| {
		if swap.shown().is_some() && status_line.is_some() && *swap.shown() != status_line {
			swap.swap_to(status_line.clone(), cx);
		} else {
			swap.renew(status_line.clone());
		}
		swap.drawn(next_moves, window, cx)
	});

	let text_two = cx.look().tokens.text.two;
	let crystal = notes.obsidian.then(|| PixelIcon::new(PixelGlyph::Crystal).size(px(14.)).color(text_two));
	let saved = drawn.content.map(|line| {
		div()
			.relative()
			.left(drawn.off.0)
			.top(drawn.off.1)
			.opacity(drawn.opacity)
			.flex_shrink_1()
			.min_w_0()
			.child(Words::new(line, Role::Ui, text_two).named("lesson", "notes-saved").wraps())
	});
	let dismiss_page = page.clone();
	let dismiss = keys::close("lesson", "notes-dismiss", cx).tip("Dismiss").aria_label("Dismiss")
		.on_click(move |_, _, cx| dismiss_page.update(cx, LessonPage::dismiss_end_notes));
	let head = h_flex()
		.w_full()
		.items_center()
		.justify_between()
		.gap(px(8.))
		.child(h_flex().flex_1().min_w_0().items_center().gap(px(8.)).children(crystal).children(saved))
		.child(dismiss);

	let tip = SharedString::from(open_label(notes.obsidian, file_browser_name()));
	let chips = notes.pages.iter().enumerate().map(|(at, card)| note_chip(page, card, at, (accent, notes.obsidian, &tip), cx));
	let row = h_flex().w_full().flex_wrap().items_center().gap(px(8.)).children(chips);

	let strip = inset(cx)
		.id(reg("lesson:end-notes"))
		.w_full()
		.flex()
		.flex_col()
		.gap(px(8.))
		.px(px(14.))
		.py(px(10.))
		.child(head)
		.child(row)
		.test_support();

	v_flex().w_full().pt(px(BLOCKS_APART)).opacity(opacity).child(strip).into_any_element()
}

fn note_chip(
	page: &Entity<LessonPage>,
	card: &VaultNoteCard,
	at: usize,
	(fallback_accent, obsidian, tip): (Hsla, bool, &SharedString),
	cx: &App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let band_color = parse_hex_color(&card.color).unwrap_or(fallback_accent);
	let square = |color: Hsla| div().size(px(10.)).flex_none().rounded(tokens.radius.square).bg(color);

	if card.saving || card.path.is_none() {
		return h_flex()
			.id(reg(&format!("lesson:note-page-{at}")))
			.relative()
			.max_w_full()
			.min_h(tokens.size.key)
			.px(px(10.))
			.py(px(4.))
			.gap(px(6.))
			.items_center()
			.child(pixel::notched_backdrop(tokens.surface.sheet, None))
			.child(square(tokens.surface.border))
			.child(div().flex_shrink_1().min_w_0().child(Words::new(card.name.clone(), Role::Ui, tokens.text.two).named("lesson", &format!("note-name-{at}")).wraps()))
			.test_support()
			.into_any_element();
	}

	let path = card.path.clone().unwrap_or_default();
	let open_page = page.clone();
	let mark = (card.kind == NoteKind::Mine).then(|| Words::new("Yours", Role::Count, tokens.text.three).named("lesson", &format!("note-mark-{at}")));
	Key::new(ctl("lesson", &format!("note-page-{at}")), KeyKind::Tile)
		.snug()
		.h_auto()
		.min_h(tokens.size.key)
		.max_w_full()
		.px(px(10.))
		.py(px(4.))
		.gap(px(6.))
		.tip(tip.clone())
		.aria_label(if card.kind == NoteKind::Mine { format!("{}, yours, {tip}", card.name) } else { format!("{}, {tip}", card.name) })
		.child(square(band_color))
		.child(div().flex_shrink_1().min_w_0().child(Words::new(card.name.clone(), Role::Ui, tokens.text.one).named("lesson", &format!("note-name-{at}")).wraps()))
		.children(mark)
		.on_click(move |_, _, cx| open_page.update(cx, |p, cx| p.open_end_note(path.clone(), obsidian, cx)))
		.into_any_element()
}

fn parse_hex_color(raw: &str) -> Option<Hsla> {
	let hex = raw.trim().strip_prefix('#')?;
	if hex.len() != 6 {
		return None;
	}
	let value = u32::from_str_radix(hex, 16).ok()?;
	Some(rgb(value).into())
}
