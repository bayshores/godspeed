//! Native Mermaid diagram plugin for `TeacherText`: intercepts ```` ```mermaid ```` fences,
//! renders themed SVGs via `merman` + `resvg`, provides a Quiet error fallback with raw source
//! toggle and Retry, and opens a click-to-enlarge focus dialog (`kit::dialog::draw`).

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use gpui_kit::assets::IconName;
use gpui_kit::component::text::{MarkdownNode, MarkdownParseContext, MarkdownPlugin, markdown_ast};
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ClipboardItem, ElementId, ImageSource, MouseButton, ScrollHandle, SharedString, Task, TestSupportExt as _, WeakEntity, Window, div, img, px};

use super::code_copy::COPIED_FOR;
use super::diagram_render::{DiagramPalette, DiagramState, evict_diagram, is_fence_incomplete, request_diagram};
use super::teacher_text::TeacherText;
use crate::kit::dialog::{self, Card, Open};
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::placeholder::block;
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;

const PLUGIN_NAME: &str = "mermaid-diagram";
const PAGE: &str = "reading";

#[derive(Clone)]
struct MermaidBlock {
	source: SharedString,
	incomplete: bool,
}

/// Block `MarkdownPlugin` that renders fenced `mermaid` code blocks natively via `merman` + `resvg`.
pub(super) struct MermaidDiagram {
	owner: u64,
	host: WeakEntity<TeacherText>,
	width: Arc<AtomicU32>,
	finished: bool,
}

impl MermaidDiagram {
	pub(super) fn new(owner: u64, host: WeakEntity<TeacherText>, width: Arc<AtomicU32>, finished: bool) -> Self {
		Self { owner, host, width, finished }
	}

	fn column_width(&self, window: &Window) -> f32 {
		let measured = f32::from_bits(self.width.load(Ordering::Relaxed));
		if measured > 1.0 {
			measured
		} else {
			(f32::from(window.viewport_size().width) - 64.).max(260.)
		}
	}
}

impl MarkdownPlugin for MermaidDiagram {
	fn is_block(&self) -> bool {
		true
	}

	fn name(&self) -> &'static str {
		PLUGIN_NAME
	}

	fn parse(&self, node: &markdown_ast::Node, cx: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
		let markdown_ast::Node::Code(code) = node else { return None };
		let lang = code.lang.as_deref()?;
		if !lang.eq_ignore_ascii_case("mermaid") {
			return None;
		}
		let raw = cx.node_source(node).unwrap_or(&code.value);
		let block_data = MermaidBlock { source: SharedString::from(code.value.clone()), incomplete: is_fence_incomplete(raw) };
		Some(MarkdownNode::new(PLUGIN_NAME, block_data).text(raw).markdown(raw))
	}

	fn render(&self, node: &MarkdownNode, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let place = node.source_range().map_or(0, |range| range.start);
		let key = format!("{}-{place}", self.owner);
		let Some(data) = node.data::<MermaidBlock>() else {
			return div().into_any_element();
		};
		if data.incomplete && !self.finished {
			let col = px(self.column_width(window).min(560.));
			return div().id(reg(&format!("reading:mermaid-loading-{key}"))).w_full().py(px(8.)).child(block(col, px(140.), cx)).test_support().into_any_element();
		}
		let palette = DiagramPalette::from_tokens(&cx.look().tokens);
		match request_diagram(&data.source, palette, false, window, cx) {
			DiagramState::Pending => {
				let col = px(self.column_width(window).min(560.));
				div().id(reg(&format!("reading:mermaid-loading-{key}"))).w_full().py(px(8.)).child(block(col, px(140.), cx)).test_support().into_any_element()
			}
			DiagramState::Ready(rendered) => render_inline_diagram(
				InlineDiagram { key: &key, source: &data.source, image: rendered.image, natural: (rendered.width, rendered.height), col_w: self.column_width(window), host: self.host.clone() },
				window,
				cx,
			),
			DiagramState::Failed(error) => render_error_card(&key, &data.source, error, window, cx),
		}
	}
}

struct CopyFlash {
	copied: bool,
	_reset: Task<()>,
}

impl CopyFlash {
	fn new() -> Self {
		Self { copied: false, _reset: Task::ready(()) }
	}
}

fn copy_source_key(key_id: &str, label_idle: &'static str, source: SharedString, bar_dark: bool, window: &mut Window, cx: &mut App) -> Key {
	let state = window.use_keyed_state(format!("mermaid-copy-{key_id}"), cx, |_, _| CopyFlash::new());
	let copied = state.read(cx).copied;
	let tokens = &cx.look().tokens;
	let (icon, label, tone) = match (copied, bar_dark) {
		(true, true) => (IconName::Check, "Copied", tokens.bar.right),
		(false, true) => (IconName::Copy, label_idle, tokens.bar.muted),
		(true, false) => (IconName::Check, "Copied", tokens.status.right),
		(false, false) => (IconName::Copy, label_idle, tokens.text.two),
	};
	let kind = if bar_dark { KeyKind::Bar } else { KeyKind::OnRaised };
	let mut key = Key::new(ctl(PAGE, &format!("mermaid-copy-{key_id}")), kind)
		.h(px(26.))
		.px(px(8.))
		.gap(px(5.))
		.child(Icon::new(icon).size(px(13.)).text_color(tone))
		.child(Words::new(label, Role::Ui, tone).named(PAGE, &format!("mermaid-copy-lbl-{key_id}")));
	if bar_dark {
		key = key.fill(tokens.bar.hover).border_1().border_color(tokens.bar.edge);
	}
	key.on_click(move |_, _, cx| {
		cx.write_to_clipboard(ClipboardItem::new_string(source.to_string()));
		state.update(cx, |this, cx| {
			this.copied = true;
			this._reset = cx.spawn(async move |this, cx| {
				cx.background_executor().timer(COPIED_FOR).await;
				this.update(cx, |this, cx| {
					this.copied = false;
					cx.notify();
				})
				.unwrap_or_default();
			});
			cx.notify();
		});
	})
}

struct InlineDiagram<'a> {
	key: &'a str,
	source: &'a SharedString,
	image: Arc<gpui_kit::RenderImage>,
	natural: (f32, f32),
	col_w: f32,
	host: WeakEntity<TeacherText>,
}

fn render_inline_diagram(spec: InlineDiagram<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	let InlineDiagram { key, source, image, natural: (nat_w, nat_h), col_w, host } = spec;
	let tokens = &cx.look().tokens;
	let radius = tokens.radius.row;
	let sheet_bg = tokens.surface.sheet;
	let text_two = tokens.text.two;
	let max_w = (col_w - 36.).max(180.);
	// Never stretch a small diagram wider than its natural 16px-font width; shrink wide ones to fit.
	let disp_w = nat_w.min(max_w).max(1.);
	let disp_h = (disp_w * (nat_h / nat_w.max(1.))).max(1.);

	let copy_btn = copy_source_key(key, "Copy", source.clone(), false, window, cx);
	let open_host = host.clone();
	let open_src = source.clone();
	let expand_btn = Key::new(ctl(PAGE, &format!("mermaid-expand-{key}")), KeyKind::OnRaised)
		.h(px(26.))
		.px(px(8.))
		.gap(px(5.))
		.child(Icon::new(IconName::Maximize).size(px(13.)).text_color(text_two))
		.child(Words::new("Enlarge", Role::Ui, text_two).named(PAGE, &format!("mermaid-expand-lbl-{key}")))
		.on_click(move |_, window, cx| {
			let src = open_src.clone();
			let handle = window.window_handle();
			open_host.update(cx, |text, cx| text.open_diagram(src, handle, cx)).unwrap_or_default();
		});

	let click_src = source.clone();
	let figure = div()
		.id(ctl(PAGE, &format!("mermaid-open-{key}")))
		.w(px(disp_w))
		.h(px(disp_h))
		.rounded(radius)
		.bg(sheet_bg)
		.overflow_hidden()
		.cursor_pointer()
		.child(img(ImageSource::Render(image)).w(px(disp_w)).h(px(disp_h)))
		.on_click(move |_, window, cx| {
			let src = click_src.clone();
			let handle = window.window_handle();
			host.update(cx, |text, cx| text.open_diagram(src, handle, cx)).unwrap_or_default();
		})
		.test_support();

	let bar = h_flex()
		.w_full()
		.justify_end()
		.gap(px(6.))
		.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
		.child(copy_btn)
		.child(expand_btn);

	div()
		.w_full()
		.py(px(8.))
		.child(
			sheet(None, cx)
				.id(reg(&format!("reading:mermaid-{key}")))
				.w_full()
				.flex()
				.flex_col()
				.p(px(14.))
				.gap(px(8.))
				.child(bar)
				.child(div().w_full().flex().justify_center().child(figure))
				.test_support(),
		)
		.into_any_element()
}

struct ErrorViewState {
	show_source: bool,
	attempts: u32,
}

fn render_error_card(key: &str, source: &SharedString, error: SharedString, window: &mut Window, cx: &mut App) -> AnyElement {
	let state = window.use_keyed_state(format!("mermaid-err-{key}"), cx, |_, _| ErrorViewState { show_source: false, attempts: 0 });
	let show_source = state.read(cx).show_source;
	let tokens = &cx.look().tokens;
	let (hover, wrong, text_one, text_two, radius, mono, body_size, body_line) = (
		tokens.surface.page,
		tokens.status.wrong,
		tokens.text.one,
		tokens.text.two,
		tokens.radius.row,
		tokens.fonts.mono,
		tokens.type_.ui.size,
		tokens.type_.ui.line,
	);

	let toggle_state = state.clone();
	let toggle_label = if show_source { "Hide diagram source" } else { "Show diagram source" };
	let toggle_btn = keys::quiet(PAGE, &format!("mermaid-src-{key}"), toggle_label, cx).on_click(move |_, _, cx| {
		toggle_state.update(cx, |this, cx| {
			this.show_source = !this.show_source;
			cx.notify();
		});
	});

	let retry_src = source.clone();
	let retry_state = state.clone();
	let retry_btn = keys::plain(PAGE, &format!("mermaid-retry-{key}"), "Retry", cx).on_click(move |_, _, cx| {
		evict_diagram(&retry_src, cx);
		retry_state.update(cx, |this, cx| {
			this.attempts = this.attempts.saturating_add(1);
			cx.notify();
		});
	});

	let source_well = show_source.then(|| {
		div()
			.id(reg(&format!("reading:mermaid-raw-{key}")))
			.w_full()
			.p(px(12.))
			.rounded(radius)
			.bg(hover)
			.font_family(mono)
			.text_size(body_size)
			.line_height(body_line)
			.text_color(text_one)
			.child(source.clone())
			.test_support()
	});

	div()
		.w_full()
		.py(px(8.))
		.child(
			sheet(None, cx)
				.id(reg(&format!("reading:mermaid-error-{key}")))
				.w_full()
				.flex()
				.flex_col()
				.p(px(16.))
				.gap(px(8.))
				.child(Words::new("Diagram failed to render", Role::Key, wrong).named(PAGE, &format!("mermaid-err-head-{key}")))
				.child(
					div()
						.w_full()
						.font_family(mono)
						.text_size(body_size)
						.line_height(body_line)
						.text_color(text_two)
						.child(error),
				)
				.children(source_well)
				.child(h_flex().w_full().gap(px(8.)).pt(px(2.)).child(toggle_btn).child(retry_btn))
				.test_support(),
		)
		.into_any_element()
}

/// Renders the click-to-enlarge Diagram focus modal over the window via `kit::dialog::draw`.
pub(crate) fn enlarged_dialog(
	source: &SharedString,
	open: &Open,
	scroll: &ScrollHandle,
	on_close: impl Fn(&mut Window, &mut App) + 'static,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let palette = DiagramPalette::from_tokens(&cx.look().tokens);
	let state = request_diagram(source, palette, true, window, cx);
	let card_w = dialog::width(px(1080.), window, cx);
	let tokens = &cx.look().tokens;
	let dialog_pad = f32::from(tokens.dialog.padding) * 2.;
	let max_body_h = (f32::from(window.viewport_size().height) - 210.).max(220.);
	let inner_w = (f32::from(card_w) - dialog_pad - 24.).max(200.);
	let inner_h = (max_body_h - 24.).max(180.);
	let (sheet_bg, border, radius, wrong) = (tokens.surface.sheet, tokens.surface.border, tokens.radius.row, tokens.bar.wrong);

	let canvas: AnyElement = match state {
		DiagramState::Pending => div()
			.w_full()
			.rounded(radius)
			.bg(sheet_bg)
			.border_1()
			.border_color(border)
			.p(px(12.))
			.child(block(px(inner_w.min(640.)), px(220.), cx))
			.into_any_element(),
		DiagramState::Ready(diagram) => {
			let fit = (inner_w / diagram.width.max(1.)).min(inner_h / diagram.height.max(1.)).clamp(0.25, 2.0);
			let disp_w = (diagram.width * fit).max(1.);
			let disp_h = (diagram.height * fit).max(1.);
			div()
				.id(ElementId::Name("reg:scroll:mermaid-focus".into()))
				.w_full()
				.max_h(px(max_body_h))
				.overflow_y_scroll()
				.track_scroll(scroll)
				.rounded(radius)
				.bg(sheet_bg)
				.border_1()
				.border_color(border)
				.p(px(12.))
				.child(div().w_full().flex().justify_center().child(img(ImageSource::Render(diagram.image)).w(px(disp_w)).h(px(disp_h))))
				.test_support()
				.into_any_element()
		}
		DiagramState::Failed(err) => Words::new(err, Role::Body, wrong).named("mermaid-focus", "error").wraps().into_any_element(),
	};

	let copy_btn = copy_source_key("focus", "Copy source", source.clone(), true, window, cx);
	let on_close = std::rc::Rc::new(on_close);
	let close_done = on_close.clone();
	let done_btn = dialog::plain_key("mermaid-focus", "done", "Done", cx).on_click(move |_, window, cx| close_done(window, cx));
	let foot = h_flex().w_full().items_center().justify_between().gap(px(8.)).child(copy_btn).child(done_btn);
	let body = v_flex().w_full().gap(px(14.)).child(canvas).child(foot).into_any_element();
	let card = Card { name: "mermaid-focus", title: SharedString::from("Diagram"), width: card_w, body };
	dialog::draw(open, card, move |window, cx| on_close(window, cx), window, cx)
}
