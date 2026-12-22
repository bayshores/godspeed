//! Quiet inline card for a teacher's interactive HTML demo in the lesson reading column.
//! Opens the demo on demand in `browser::DemoSession`'s dedicated Wry `PageWindow` and surfaces
//! any uncaught `demo-error` with a "Send to teacher" fix-loop button.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Hsla, SharedString, TestSupportExt as _, div, px};

use gs_core::session::download_slug::slugify;
use gs_core::session::tool_activity::TOOL_STOPPED;

use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::lesson_bar::LessonBar;
use crate::look::ActiveLook as _;
use crate::pages::lesson::LessonModel;
use crate::records::plugins_runtime::{DemoArtifact, DemoOutcome};

type ClickAction = Box<dyn Fn(&mut App)>;
type SendErrorAction = Box<dyn Fn(SharedString, &mut App)>;

/// Live window state for one `DemoArtifact` card in a lesson.
struct DemoCardState {
	is_open: bool,
	error: Option<SharedString>,
	can_send: bool,
}

/// Callbacks for a ready `DemoCard`.
struct DemoCardActions {
	on_open: ClickAction,
	on_download: ClickAction,
	on_close: ClickAction,
	on_send_error: SendErrorAction,
}

/// Renders one Quiet inline `DemoCard` wired to `model.frame`'s `LessonBar` and `model.page`.
pub(crate) fn demo_block(model: &LessonModel, demo: &DemoArtifact, at: usize, can_send: bool, cx: &App) -> AnyElement {
	let bar = model.frame.read(cx).bar().cloned();
	let (is_open, error) = bar
		.as_ref()
		.map(|b| {
			let b = b.read(cx);
			(b.open_demo_id() == Some(&demo.id), b.demo_error(&demo.id).cloned())
		})
		.unwrap_or((false, None));
	let (bar_open, bar_close, page_send, page_save) = (bar.clone(), bar, model.page.clone(), model.page.clone());
	// A title with no letters or digits saves as "demo.html".
	let stem = if demo.title.chars().any(char::is_alphanumeric) { slugify(&demo.title) } else { "demo".to_owned() };
	let (file, html_bytes) = (format!("{stem}.html"), demo.html.as_bytes().to_vec());
	let (did, title, html) = (demo.id.clone(), demo.title.clone(), demo.html.clone());
	draw_demo_card(
		demo,
		at,
		&DemoCardState { is_open, error, can_send },
		DemoCardActions {
			on_open: Box::new(move |cx| {
				if let Some(b) = &bar_open {
					b.update(cx, |b, cx| {
						b.open_lesson_demo(&did, &title, &html, true, cx);
					});
				}
			}),
			on_download: Box::new(move |cx| {
				let bytes = html_bytes.clone();
				page_save.update(cx, |page, cx| page.save_file(&file, bytes, cx));
			}),
			on_close: Box::new(move |cx| {
				if let Some(b) = &bar_close {
					b.update(cx, LessonBar::close_lesson_demo);
				}
			}),
			on_send_error: Box::new(move |report, cx| {
				page_send.update(cx, |page, cx| page.say(report, cx));
			}),
		},
		cx,
	)
}

/// The card of a demo that was never built: its name, how it ended on a small `(word, ink, fill)`
/// badge, and `note` under them.
fn unbuilt_demo_card(demo: &DemoArtifact, at: usize, (word, ink, fill): (&'static str, Hsla, Hsla), note: &'static str, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	sheet(cx)
		.id(reg(&format!("lesson:demo-{at}")))
		.w_full()
		.flex()
		.flex_col()
		.p(px(16.))
		.gap(px(8.))
		.child(
			h_flex()
				.w_full()
				.items_center()
				.gap(px(8.))
				.child(div().min_w_0().child(Words::new(demo.title.clone(), Role::Section, tokens.text.one).named("lesson", &format!("demo-title-{at}")).wraps()))
				.child(
					div()
						.flex_none()
						.px(px(7.))
						.py(px(2.))
						.rounded(tokens.radius.block)
						.bg(fill)
						.child(Words::new(word, Role::Small, ink).named("lesson", &format!("demo-ended-{at}"))),
				),
		)
		.child(Words::new(note, Role::Ui, tokens.text.two).named("lesson", &format!("demo-note-{at}")).wraps())
		.test_support()
		.into_any_element()
}

fn error_banner(title: &str, msg: &SharedString, at: usize, can_send: bool, on_send: SendErrorAction, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let report: SharedString = format!("The demo \"{title}\" threw an error: {msg}").into();
	let send_btn = can_send.then(|| {
		keys::plain("lesson", &format!("demo-err-send-{at}"), "Send to teacher", cx).on_click(move |_, _, cx| on_send(report.clone(), cx))
	});
	h_flex()
		.id(reg(&format!("lesson:demo-err-{at}")))
		.w_full()
		.flex_wrap()
		.items_center()
		.gap(px(10.))
		.p(px(10.))
		.rounded(tokens.radius.row)
		.bg(tokens.surface.hover)
		.child(
			v_flex()
				.flex_1()
				.min_w_0()
				.gap(px(2.))
				.child(Words::new("This demo threw an error", Role::Ui, tokens.error_ink()).named("lesson", &format!("demo-err-head-{at}")))
				.child(Words::new(msg.clone(), Role::Ui, tokens.text.two).named("lesson", &format!("demo-err-msg-{at}")).wraps()),
		)
		.children(send_btn)
		.test_support()
		.into_any_element()
}

/// Renders one inline sheet `DemoCard` in the lesson column.
fn draw_demo_card(demo: &DemoArtifact, at: usize, state: &DemoCardState, actions: DemoCardActions, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	match demo.outcome {
		DemoOutcome::Ready => {}
		DemoOutcome::Failed => return unbuilt_demo_card(demo, at, ("Failed", tokens.error_ink_on_wash(), tokens.status.wrong_wash), "This demo couldn't be built.", cx),
		DemoOutcome::Stopped => return unbuilt_demo_card(demo, at, (TOOL_STOPPED, tokens.text.two, tokens.surface.well), "You stopped this demo.", cx),
	}
	let on_open = actions.on_open;
	let open_label = if state.is_open { "Focus window" } else { "Open demo" };
	let open_btn = Key::new(ctl("lesson", &format!("demo-open-{at}")), KeyKind::Tile)
		.h(tokens.size.key)
		.px(px(12.))
		.child(Words::new(open_label, Role::Key, tokens.text.one).named("lesson", &format!("demo-open-lbl-{at}")))
		.on_click(move |_, _, cx| on_open(cx));
	let close_btn = state.is_open.then(|| {
		let on_close = actions.on_close;
		keys::quiet("lesson", &format!("demo-close-{at}"), "Close", cx).h(tokens.size.key).on_click(move |_, _, cx| on_close(cx))
	});
	let on_download = actions.on_download;
	let download_btn = keys::quiet("lesson", &format!("demo-download-{at}"), "Download demo as HTML", cx).h(tokens.size.key).on_click(move |_, _, cx| on_download(cx));
	let status = state.is_open.then(|| {
		Words::new("Open in window", Role::Count, tokens.status.right).named("lesson", &format!("demo-status-{at}"))
	});
	let header = h_flex()
		.w_full()
		.flex_wrap()
		.items_center()
		.gap(px(10.))
		.child(
			v_flex()
				.flex_1()
				.min_w(px(180.))
				.gap(px(4.))
				.child(Words::new(demo.title.clone(), Role::Section, tokens.text.one).named("lesson", &format!("demo-title-{at}")).wraps())
				.child(
					h_flex()
						.flex_wrap()
						.items_center()
						.gap(px(8.))
						.child(Words::new("Interactive demo", Role::Count, tokens.text.three).named("lesson", &format!("demo-kind-{at}")))
						.children(status),
				),
		)
		.child(h_flex().flex_wrap().max_w_full().items_center().gap(px(6.)).child(download_btn).children(close_btn).child(open_btn));
	let note_el = demo.notes.as_ref().map(|notes| {
		Words::new(notes.clone(), Role::Ui, tokens.text.two).named("lesson", &format!("demo-notes-{at}")).wraps()
	});
	let err_el = state.error.as_ref().map(|msg| error_banner(&demo.title, msg, at, state.can_send, actions.on_send_error, cx));

	sheet(cx)
		.id(reg(&format!("lesson:demo-{at}")))
		.w_full()
		.flex()
		.flex_col()
		.p(px(16.))
		.gap(px(10.))
		.child(header)
		.children(note_el)
		.children(err_el)
		.test_support()
		.into_any_element()
}
