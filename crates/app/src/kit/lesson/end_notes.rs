//! End-of-lesson vault note cards (`end-notes.tsx`), styled in Quiet: a wrapping row of compact
//! portrait note pages (`min_w(px(152.))`) with topic color band, optional recall prompt, `"Yours"`
//! mark for learner-owned notes, dashed saving state, and the status line under them.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Hsla, TestSupportExt as _, div, px, rgb};

use crate::kit::reg;
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::records::lesson_sheets::{EndNotesData, NoteKind, VaultNoteCard};

/// Renders the end-of-lesson vault notes row and its status line (`"Saved to Obsidian"` / etc.).
pub(crate) fn end_notes(notes: &EndNotesData, accent: Hsla, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let cards = notes.pages.iter().enumerate().map(|(at, card)| note_card(card, at, accent, cx));
	let row = h_flex()
		.id(reg("lesson:end-notes"))
		.w_full()
		.flex_wrap()
		.items_stretch()
		.gap(px(10.))
		.children(cards)
		.test_support();
	let saved = notes.saved_line.as_ref().map(|line| Words::new(line.clone(), Role::Ui, tokens.text.two).named("lesson", "notes-saved").wraps());
	v_flex().w_full().gap(px(8.)).child(row).children(saved).into_any_element()
}

fn note_card(card: &VaultNoteCard, at: usize, fallback_accent: Hsla, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let band_color = parse_hex_color(&card.color).unwrap_or(fallback_accent);
	if card.saving || card.path.is_none() {
		return v_flex()
			.id(reg(&format!("lesson:note-page-{at}")))
			.min_w(px(152.))
			.w(px(156.))
			.flex_none()
			.p(px(12.))
			.gap(px(8.))
			.rounded(tokens.radius.row)
			.border_1()
			.border_dashed()
			.border_color(tokens.surface.track)
			.bg(tokens.surface.page)
			.child(Words::new(card.name.clone(), Role::Body, tokens.text.two).named("lesson", &format!("note-name-{at}")).clamped(2))
			.child(Words::new("Saving", Role::Ui, tokens.text.three).named("lesson", &format!("note-saving-{at}")))
			.child(div().w(px(64.)).h(px(4.)).rounded(px(2.)).bg(tokens.surface.track))
			.test_support()
			.into_any_element();
	}
	let recall = card.recall.as_ref().map(|q| Words::new(q.clone(), Role::Ui, tokens.text.two).named("lesson", &format!("note-recall-{at}")).clamped(3));
	let mark = (card.kind == NoteKind::Mine).then(|| Words::new("Yours", Role::Ui, tokens.text.three).named("lesson", &format!("note-mark-{at}")));
	v_flex()
		.id(reg(&format!("lesson:note-page-{at}")))
		.min_w(px(152.))
		.w(px(156.))
		.flex_none()
		.p(px(12.))
		.gap(px(8.))
		.rounded(tokens.radius.row)
		.bg(tokens.surface.page)
		.border_1()
		.border_color(tokens.surface.track)
		.child(Words::new(card.name.clone(), Role::Body, tokens.text.one).named("lesson", &format!("note-name-{at}")).clamped(2))
		.children(recall)
		.child(div().flex_1())
		.children(mark)
		.child(div().w_full().h(px(4.)).rounded(px(2.)).bg(band_color))
		.test_support()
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
