//! The `write_code` question panel in Your turn: task details, a GPUI code editor with syntax
//! highlighting (no Vim mode switch), and post-submit code display. Untouched starter code is
//! never saved to the lesson draft.

use gpui_kit::component::input::{Editor, EditorState, InputEvent};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Context, Entity, EventEmitter, Focusable as _, SharedString, Subscription, TestSupportExt as _, Window, div, px};

use crate::derive::lesson::Verdict;
use crate::kit::field::typing_glass;
use crate::kit::{ctl, glass, reg};
use crate::kit::tool_words::tool_words;
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::pages::lesson::{Answer, Asking, LessonPage};

const EDITOR_HEIGHT: f32 = 232.;

/// Events emitted by `CodeEditorBox` when the learner edits code.
pub(crate) enum CodeEvent {
	Changed,
}

/// Reusable code editor entity owned by `LessonPage` for `write_code` questions.
pub(crate) struct CodeEditorBox {
	state: Entity<EditorState>,
	call_id: Option<SharedString>,
	language: SharedString,
	starter: SharedString,
	/// Applied inside `Render::render`, where a `Window` is available.
	pending_load: Option<(SharedString, String)>,
	loading: bool,
	_change: Subscription,
}

impl EventEmitter<CodeEvent> for CodeEditorBox {}

impl CodeEditorBox {
	pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
		let state = cx.new(|cx| EditorState::new(window, cx).language("c").folding(false).scroll_beyond_last_line(Some(0)));
		let _change = cx.subscribe(&state, |this, _, event: &InputEvent, cx| {
			if matches!(event, InputEvent::Change) && !this.loading {
				cx.emit(CodeEvent::Changed);
			}
		});
		Self {
			state,
			call_id: None,
			language: SharedString::from("c"),
			starter: SharedString::default(),
			pending_load: None,
			loading: false,
			_change,
		}
	}

	/// Loads a `write_code` question's language, starter, and initial code (draft or starter).
	pub(crate) fn load(&mut self, call_id: SharedString, language: SharedString, starter: SharedString, initial_code: String, cx: &mut Context<Self>) {
		if self.call_id.as_ref() == Some(&call_id) {
			return;
		}
		self.call_id = Some(call_id);
		self.language = language.clone();
		self.starter = starter;
		self.pending_load = Some((language, initial_code));
		cx.notify();
	}

	/// Clears the loaded code editor when leaving a lesson or switching away from a code question.
	pub(crate) fn clear(&mut self, cx: &mut Context<Self>) {
		self.call_id = None;
		self.starter = SharedString::default();
		self.pending_load = Some((SharedString::from("c"), String::new()));
		cx.notify();
	}

	/// The current code buffer text, including any pending initial load before the first draw.
	pub(crate) fn code(&self, cx: &App) -> String {
		match &self.pending_load {
			Some((_, text)) => text.clone(),
			None => self.state.read(cx).value().to_string(),
		}
	}

	/// True when the editor holds non-whitespace code ready to submit.
	pub(crate) fn has_code(&self, cx: &App) -> bool {
		!self.code(cx).trim().is_empty()
	}

	/// Code to persist in the lesson draft, or `None` when empty or still identical to starter code.
	pub(crate) fn draft_code(&self, cx: &App) -> Option<String> {
		draft_code_for(&self.code(cx), self.starter.as_ref())
	}

	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn state(&self) -> &Entity<EditorState> {
		&self.state
	}
}

impl Render for CodeEditorBox {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		if let Some((language, text)) = self.pending_load.take() {
			self.loading = true;
			self.state.update(cx, |state, cx| {
				state.set_highlighter(language, cx);
				state.set_value(text, window, cx);
			});
			self.loading = false;
		}
		let focused = self.state.read(cx).focus_handle(cx).is_focused(window);
		let ground = typing_glass(ctl("lesson", "code-editor"), focused, cx.look().tokens.field.radius, window, cx);
		let tokens = &cx.look().tokens;
		let lang_badge = language_display(self.language.as_ref());
		v_flex()
			.id(reg("lesson:code-editor"))
			.w_full()
			.relative()
			.child(glass::backdrop(ground))
			.child(
				h_flex()
					.w_full()
					.px(px(12.))
					.py(px(6.))
					.border_b_2()
					.border_color(tokens.surface.edge)
					.child(Words::new(lang_badge, Role::Count, tokens.text.two).named("lesson", "code-language")),
			)
			.child(
				div()
					.id(ctl("lesson", "code-editor"))
					.w_full()
					.min_h(px(EDITOR_HEIGHT))
					.p(px(4.))
					.child(
						Editor::new(&self.state)
							.aria_label("Your code")
							.h(px(EDITOR_HEIGHT))
							.appearance(false)
							.bordered(false)
							.font_family(tokens.fonts.mono)
							.text_size(tokens.type_.count.size),
					)
					.test_support(),
			)
			.test_support()
	}
}

/// Draws the `write_code` question body inside Your turn.
pub(crate) fn draw(page: &Entity<LessonPage>, asking: &Asking, _busy: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let quiet = cx.look().tokens.text.two;
	let details = asking.question.details().map(|details| tool_words("lesson", "code-details", details, (Role::Body, quiet), window, cx));
	let tokens = &cx.look().tokens;
	let body: AnyElement = match &asking.sent {
		None => page.read(cx).code_editor().clone().into_any_element(),
		Some((Answer::DontKnow, _)) => Words::new(Verdict::DidntKnow.word(), Role::Body, tokens.text.two).named("lesson", "code-sent").into_any_element(),
		Some((Answer::Code(code), _)) => v_flex()
			.id(reg("lesson:code-sent"))
			.w_full()
			.p(px(12.))
			.rounded(tokens.radius.field)
			.bg(tokens.surface.well)
			.child(div().w_full().font_family(tokens.fonts.mono).text_size(tokens.type_.small.size).text_color(tokens.text.one).child(code.clone()))
			.test_support()
			.into_any_element(),
		Some(_) => div().into_any_element(),
	};
	v_flex().id(reg("lesson:code-question")).w_full().gap(px(10.)).children(details).child(body).test_support().into_any_element()
}

/// Pure helper: omits untouched starter code or blank code from saved drafts.
pub(crate) fn draft_code_for(code: &str, starter: &str) -> Option<String> {
	if code == starter || code.trim().is_empty() { None } else { Some(code.to_owned()) }
}

/// Human-readable label for a normalized `write_code` language tag.
pub(crate) fn language_display(lang: &str) -> SharedString {
	let label = match lang {
		"c" => "C",
		"cpp" => "C++",
		"python" | "py" => "Python",
		"rust" | "rs" => "Rust",
		"javascript" | "js" => "JavaScript",
		"typescript" | "ts" => "TypeScript",
		"java" => "Java",
		"go" => "Go",
		"" => "Code",
		other => return SharedString::from(other.to_owned()),
	};
	SharedString::from(label)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn untouched_starter_and_blank_code_are_not_saved_as_drafts() {
		assert_eq!(draft_code_for("int main() {}", "int main() {}"), None);
		assert_eq!(draft_code_for("   \n\t ", ""), None);
		assert_eq!(draft_code_for("int main() { return 0; }", "int main() {}"), Some("int main() { return 0; }".to_owned()));
	}

	#[test]
	fn language_display_formats_common_languages() {
		assert_eq!(language_display("c").as_ref(), "C");
		assert_eq!(language_display("cpp").as_ref(), "C++");
		assert_eq!(language_display("python").as_ref(), "Python");
		assert_eq!(language_display("ocaml").as_ref(), "ocaml");
	}
}
