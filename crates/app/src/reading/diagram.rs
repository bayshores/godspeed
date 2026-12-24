//! Native Mermaid diagram plugin for `TeacherText`: intercepts ```` ```mermaid ```` fences,
//! renders themed SVGs via `merman` + `resvg`, provides a Quiet error fallback with raw source
//! toggle and Retry, and opens a click-to-enlarge focus dialog (`kit::dialog::draw`).

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use gpui_kit::assets::IconName;
use gpui_kit::component::text::{MarkdownNode, MarkdownParseContext, MarkdownPlugin, markdown_ast};
use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ClipboardItem, Entity, ImageSource, Pixels, SharedString, Task, TestSupportExt as _, WeakEntity, Window, div, img, px};

use super::code_copy::COPIED_FOR;
use super::diagram_render::{DiagramPalette, DiagramState, evict_diagram, is_fence_incomplete, request_diagram};
use super::repair::strip_quotes;
use super::spans::quotes_ahead;
use super::teacher_text::TeacherText;
use crate::kit::figure_sheet::{figure_key, figure_sheet};
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::pan_zoom::{FitPicture, FitView, fit_view};
use crate::kit::placeholder::block;
use crate::kit::sheet::inset;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::magnifier::Room;

const PLUGIN_NAME: &str = "mermaid-diagram";
const PAGE: &str = "reading";

#[derive(Clone)]
struct MermaidBlock {
	source: SharedString,
	incomplete: bool,
}

/// Whether a fenced block of language `lang` is drawn as a diagram, not as code.
pub(super) fn is_diagram(lang: &str) -> bool {
	lang.eq_ignore_ascii_case("mermaid")
}

/// The fence `raw` without the quote marks that start its later lines in a quote, and the space
/// after them. `before` is the text ahead of it.
fn unquoted_fence(raw: &str, before: &str) -> String {
	let quotes = quotes_ahead(before);
	let lines = raw.split('\n').enumerate().map(|(ix, line)| match strip_quotes(line, if ix == 0 { 0 } else { quotes }) {
		(rest, 0) => rest,
		(rest, _) => rest.strip_prefix(' ').unwrap_or(rest),
	});
	lines.collect::<Vec<_>>().join("\n")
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
		if !is_diagram(code.lang.as_deref()?) {
			return None;
		}
		let raw = unquoted_fence(cx.node_source(node).unwrap_or(&code.value), &cx.source()[..node.position()?.start.offset]);
		let block_data = MermaidBlock { source: SharedString::from(code.value.clone()), incomplete: is_fence_incomplete(&raw) };
		Some(MarkdownNode::new(PLUGIN_NAME, block_data).text(raw.clone()).markdown(raw))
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

fn copy_source_key(key_id: &str, source: SharedString, window: &mut Window, cx: &mut App) -> Key {
	let state = window.use_keyed_state(format!("mermaid-copy-{key_id}"), cx, |_, _| CopyFlash::new());
	let copied = state.read(cx).copied;
	let tokens = &cx.look().tokens;
	let (icon, label, tone) = if copied { (IconName::Check, "Copied", tokens.status.right) } else { (IconName::Copy, "Copy", tokens.text.two) };
	figure_key(PAGE, &format!("mermaid-copy-{key_id}"), icon, label, tone).on_click(move |_, _, cx| {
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
	let well = tokens.surface.well;
	let text_two = tokens.text.two;
	let max_w = (col_w - 36.).max(180.);
	// Never stretch a small diagram wider than its natural 16px-font width; shrink wide ones to fit.
	let disp_w = nat_w.min(max_w).max(1.);
	let disp_h = (disp_w * (nat_h / nat_w.max(1.))).max(1.);

	let copy_btn = copy_source_key(key, source.clone(), window, cx);
	let open_host = host.clone();
	let open_src = source.clone();
	let expand_btn = figure_key(PAGE, &format!("mermaid-expand-{key}"), IconName::Maximize, "Enlarge", text_two).on_click(move |_, window, cx| {
		let src = open_src.clone();
		let handle = window.window_handle();
		open_host.update(cx, |text, cx| text.open_diagram(src, handle, cx)).unwrap_or_default();
	});

	let click_src = source.clone();
	let figure = Key::new(ctl(PAGE, &format!("mermaid-open-{key}")), KeyKind::Row)
		.aria_label("Open diagram")
		.rounded(radius)
		.corner(radius)
		.bg(well)
		.overflow_hidden()
		.white_wash(move |tone| div().absolute().inset_0().rounded(radius).bg(tone).into_any_element())
		.child(img(ImageSource::Render(image)).w(px(disp_w)).h(px(disp_h)))
		.on_click(move |_, window, cx| {
			let src = click_src.clone();
			let handle = window.window_handle();
			host.update(cx, |text, cx| text.open_diagram(src, handle, cx)).unwrap_or_default();
		});

	let keys = vec![copy_btn.into_any_element(), expand_btn.into_any_element()];
	div().w_full().py(px(8.)).child(figure_sheet(&format!("reading:mermaid-{key}"), keys, figure, cx)).into_any_element()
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
		tokens.glass.card.fill,
		tokens.error_ink(),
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
			inset(cx)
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

/// The diagram fitted in a pan and zoom view `height` tall, for the enlarged view over the lesson.
pub(crate) fn enlarged_diagram((source, view): (&SharedString, &Entity<FitView>), height: Pixels, window: &mut Window, cx: &mut App) -> AnyElement {
	let palette = DiagramPalette::from_tokens(&cx.look().tokens);
	let (well, wrong) = {
		let tokens = &cx.look().tokens;
		(tokens.surface.well, tokens.error_ink())
	};
	match request_diagram(source, palette, true, window, cx) {
		DiagramState::Pending => div().w_full().h(height).flex().items_center().justify_center().child(block(px(640.), px(220.), cx)).into_any_element(),
		DiagramState::Ready(diagram) => {
			let spec = FitPicture { name: "mermaid-focus", size: Room { w: diagram.width, h: diagram.height }, fit_tip: "Fit diagram to view", height, fill: well, on_popup: false };
			fit_view(spec, view, img(ImageSource::Render(diagram.image)).size_full().into_any_element(), window, cx)
		}
		DiagramState::Failed(err) => Words::new(err, Role::Body, wrong).named("mermaid-focus", "error").wraps().into_any_element(),
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_fence_in_a_quote_ends_where_it_closes_and_keeps_its_rows_indents() {
		let raw = "```mermaid\n> mindmap\n>   root\n>\n>     leaf\n> ```";
		let fence = unquoted_fence(raw, "> [!IMPORTANT]\n> ");
		assert_eq!(fence, "```mermaid\nmindmap\n  root\n\n    leaf\n```");
		assert!(!is_fence_incomplete(&fence));
		let open = unquoted_fence("```mermaid\n> graph TD\n> A-->B", "> ");
		assert!(is_fence_incomplete(&open), "a fence still being written counts as closed: {open:?}");
	}

	#[test]
	fn a_fence_outside_a_quote_keeps_its_marks() {
		let raw = "```mermaid\nsequenceDiagram\n> A\n```";
		assert_eq!(unquoted_fence(raw, "> A quote.\n\n"), raw);
	}
}
