//! Parts of Settings → Teacher's teaching cards: the search key row under Web search, and the
//! "Remembered" card of saved notes with its inline delete confirmation.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, TestSupportExt as _, Window, div, px};

use super::settings_teaching::{PAGE, card, card_error};
use crate::derive::settings_agent::{comma_number, saved_day_label, tavily_usage_line};
use crate::kit::field::field;
use crate::kit::keys;
use crate::kit::settings::settings_row;
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::pages::settings_teaching::{SettingsTeachingPage, TeachingCard};
use crate::records::Read;
use crate::records::settings_agent::WebSearchRecord;

const TAVILY_SIGNUP_URL: &str = "https://app.tavily.com/home";

/// The optional Tavily key under Web search, set in a well: the saved key's end and this month's
/// use, or the way to add one. While it is typed it is a field with Save and Cancel.
pub(super) fn draw_search_key(page: &Entity<SettingsTeachingPage>, window: &mut Window, cx: &mut App) -> AnyElement {
	let (search, tavily_input, changing, checking, error) = {
		let s = page.read(cx);
		(s.web_search.clone(), s.tavily_input.clone(), s.changing_tavily, s.checking_key, s.tavily_error.clone())
	};
	let inner: AnyElement = match search {
		Read::Waiting { .. } => Words::new("Checking web search…", Role::Ui, cx.look().tokens.text.two).named(PAGE, "tavily-loading").into_any_element(),
		Read::Failed(msg) => Words::new(msg, Role::Ui, cx.look().tokens.error_ink()).named(PAGE, "tavily-failed").wraps().into_any_element(),
		Read::Ready(_) if changing => draw_key_editor(page, &tavily_input, checking, error, window, cx),
		Read::Ready(record) => draw_key_row(page, &record, checking, error, cx),
	};
	let tokens = &cx.look().tokens;
	div().w_full().pb(px(14.)).child(div().w_full().px(px(14.)).rounded(tokens.radius.block).bg(tokens.surface.well).child(inner)).into_any_element()
}

fn draw_key_row(page: &Entity<SettingsTeachingPage>, record: &WebSearchRecord, checking: bool, error: Option<gpui_kit::SharedString>, cx: &App) -> AnyElement {
	let change_page = page.clone();
	let open_editor = move |_: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut App| {
		change_page.update(cx, |p, cx| {
			p.changing_tavily = true;
			p.tavily_error = None;
			cx.notify();
		});
	};
	let tokens = &cx.look().tokens;
	let (hint, control) = match &record.key_end {
		Some(end) => {
			let rm_page = page.clone();
			let remove = keys::quiet(PAGE, "tavily-remove", "Remove", cx).disabled(checking).on_click(move |_, _, cx| rm_page.update(cx, SettingsTeachingPage::remove_tavily));
			let hint = match (record.used, &record.error) {
				(Some(used), _) => format!("{} {}", comma_number(used), tavily_usage_line(record.limit)),
				(None, Some(why)) => why.clone(),
				(None, None) => "Its use shows after your next search.".to_owned(),
			};
			let value = h_flex()
				.min_w_0()
				.items_center()
				.gap(px(8.))
				.child(Words::new(format!("tvly-...{end}"), Role::Code, tokens.text.two).named(PAGE, "tavily-key-end"))
				.child(keys::quiet(PAGE, "tavily-change", "Change", cx).on_click(open_editor))
				.child(remove);
			(hint, value.into_any_element())
		}
		None => (
			"Optional. A free Tavily key includes 1,000 searches each month.".to_owned(),
			keys::quiet(PAGE, "tavily-add", "Add a key", cx).on_click(open_editor).into_any_element(),
		),
	};
	v_flex()
		.w_full()
		.child(settings_row("search-key", "Search key", Some(hint.into()), control, cx))
		.children(error.map(|msg| div().pb(px(14.)).child(Words::new(msg, Role::Ui, tokens.error_ink()).named(PAGE, "tavily-error").wraps())))
		.into_any_element()
}

fn draw_key_editor(
	page: &Entity<SettingsTeachingPage>,
	tavily_input: &Entity<gpui_kit::component::input::InputState>,
	checking: bool,
	error: Option<gpui_kit::SharedString>,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let input_el = field(PAGE, "tavily-input", "Search key", tavily_input, error, window, cx);
	let save_page = page.clone();
	let save_btn = keys::main(PAGE, "tavily-save", if checking { "Checking…" } else { "Save key" }, cx).disabled(checking).on_click(move |_, window, cx| save_page.update(cx, |p, cx| p.save_tavily(window, cx)));
	let cancel_page = page.clone();
	// The service saves the key once the check accepts it, so Cancel could not keep its word then.
	let cancel_btn = keys::quiet(PAGE, "tavily-cancel", "Cancel", cx).disabled(checking).on_click(move |_, _, cx| {
		cancel_page.update(cx, |p, cx| {
			p.changing_tavily = false;
			p.tavily_error = None;
			cx.notify();
		});
	});
	let signup_page = page.clone();
	let get_btn = keys::quiet(PAGE, "tavily-get-key", "Get free key", cx).on_click(move |_, _, cx| signup_page.update(cx, |p, cx| p.open_tavily_signup(TAVILY_SIGNUP_URL, cx)));
	let tokens = &cx.look().tokens;
	v_flex()
		.w_full()
		.gap(px(8.))
		.py(px(14.))
		// The row keeps its name's look while it is changed, as every row in Settings names itself.
		.child(Words::new("Search key", Role::Section, tokens.text.one).named(PAGE, "tavily-key-title"))
		.child(input_el)
		.child(h_flex().w_full().items_center().justify_between().gap(px(8.)).child(get_btn).child(h_flex().gap(px(8.)).child(cancel_btn).child(save_btn)))
		.into_any_element()
}

/// "Remembered": the notes the teacher saved about the learner, each with its Delete.
pub(crate) fn draw_remembered(page: &Entity<SettingsTeachingPage>, teacher: &str, cx: &App) -> AnyElement {
	let (notes, asking, busy) = {
		let s = page.read(cx);
		(s.notes.clone(), s.asking_note_delete.clone(), s.busy)
	};
	let tokens = &cx.look().tokens;
	let body: AnyElement = match notes {
		Read::Waiting { .. } => Words::new("Loading notes…", Role::Body, tokens.text.two).named(PAGE, "notes-loading").into_any_element(),
		Read::Failed(err) => Words::new(err, Role::Ui, tokens.error_ink()).named(PAGE, "notes-error").wraps().into_any_element(),
		Read::Ready(items) if items.is_empty() => Words::new(format!("{teacher} hasn't saved any notes about you yet."), Role::Body, tokens.text.three).named(PAGE, "notes-empty").wraps().into_any_element(),
		Read::Ready(items) => {
			let rows: Vec<AnyElement> = items
				.into_iter()
				.enumerate()
				.map(|(i, note)| draw_remembered_row(page, i, note, asking.as_deref(), busy, cx))
				.collect();
			v_flex().w_full().gap(px(8.)).children(rows).into_any_element()
		}
	};
	card(PAGE, "remembered", "Remembered", cx)
		.child(Words::new(format!("Things {teacher} remembered about how you learn."), Role::Ui, tokens.text.two).named(PAGE, "remembered-about").wraps())
		.child(body)
		.children(card_error(page, TeachingCard::Remembered, "notes-action-error", cx))
		.test_support()
		.into_any_element()
}

/// One saved note with its Delete key. The question before a delete stands on its own line under the
/// note, so it never squeezes the note's words.
fn draw_remembered_row(
	page: &Entity<SettingsTeachingPage>,
	i: usize,
	note: crate::records::settings_agent::RememberedNoteRecord,
	asking: Option<&str>,
	busy: bool,
	cx: &App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let day = saved_day_label(&note.created_at);
	let meta_row = h_flex()
		.items_center()
		.gap(px(10.))
		.children(note.space_name.map(|space| Words::new(space, Role::Ui, tokens.text.three).named(PAGE, &format!("note-space-{i}"))))
		.child(Words::new(day, Role::Ui, tokens.text.three).named(PAGE, &format!("note-meta-{i}")));
	let (delete, question) = if asking == Some(note.id.as_str()) {
		let confirm_page = page.clone();
		let cancel_page = page.clone();
		let id = note.id.clone();
		let mut del = keys::danger(PAGE, &format!("note-confirm-{i}"), "Delete", cx);
		if busy {
			del = del.disabled(true);
		} else {
			del = del.on_click(move |_, _, cx| confirm_page.update(cx, |p, cx| p.confirm_delete_note(id.clone(), cx)));
		}
		let cancel = keys::quiet(PAGE, &format!("note-cancel-{i}"), "Keep", cx).on_click(move |_, _, cx| {
			cancel_page.update(cx, |p, cx| {
				p.asking_note_delete = None;
				cx.notify();
			});
		});
		let question = h_flex()
			.w_full()
			.flex_wrap()
			.items_center()
			.justify_end()
			.gap(px(8.))
			.child(Words::new("Delete this note?", Role::Ui, tokens.text.two).named(PAGE, &format!("note-ask-{i}")))
			.child(cancel)
			.child(del);
		(None, Some(question))
	} else {
		let ask_page = page.clone();
		let id = note.id.clone();
		let delete = keys::quiet(PAGE, &format!("note-delete-{i}"), "Delete", cx).aria_label(format!("Delete, {}", note.text.lines().next().unwrap_or_default())).on_click(move |_, _, cx| {
			ask_page.update(cx, |p, cx| {
				p.asking_note_delete = Some(id.clone());
				cx.notify();
			});
		});
		(Some(delete), None)
	};
	let line = h_flex()
		.w_full()
		.items_center()
		.justify_between()
		.gap(px(12.))
		.child(
			v_flex()
				.flex_1()
				.min_w_0()
				.gap(px(4.))
				.child(Words::new(note.text, Role::Body, tokens.text.one).named(PAGE, &format!("note-text-{i}")).wraps())
				.child(meta_row),
		)
		.children(delete);
	v_flex()
		.w_full()
		.gap(px(12.))
		.p(px(12.))
		.rounded(tokens.radius.block)
		.bg(tokens.surface.well)
		.child(line)
		.children(question)
		.into_any_element()
}
