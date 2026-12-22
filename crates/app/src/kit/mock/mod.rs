//! Mock Exam widgets in Quiet: Waiting (`Writing` / `Ready` / `Grading`), Run (`Running` /
//! `Paused` with code editor, Run examples, and written answers), Results (`Graded` with feedback
//! and Go over), and the End mock confirmation dialog (`kit::dialog::ask_first`), asked only
//! while a question is still empty.

pub(crate) mod results;
pub(crate) mod run;
pub(crate) mod waiting;

use gpui_kit::{AnyElement, App, Entity, Window};

use crate::derive::mock::empty_line;
use crate::kit::dialog::{AskFirst, ask_first};
use crate::pages::mock::MockPage;

/// The widest a mock's card in the page's middle draws, the same while it loads, waits and is paused.
pub(crate) const CARD_W: f32 = 540.;

/// Renders the "Ask first" confirmation dialog for ending a mock with a question still empty.
pub(crate) fn end_dialog(page: &Entity<MockPage>, teacher: &str, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	if !page.update(cx, |mock, cx| mock.prune_end_dialog(window, cx)) {
		return None;
	}
	let (n, total, empty, busy, error) = {
		let mock = page.read(cx);
		let view = mock.view.ready()?;
		let total = view.mock.questions.len();
		let empty = view.mock.questions.iter().filter(|q| !mock.is_answered(q, cx)).count();
		(view.mock.n, total, empty, mock.action_busy, mock.action_error.clone())
	};
	let open = page.update(cx, |mock, _| mock.confirm_end.take())?;
	let ask = AskFirst {
		name: "mock-end",
		title: format!("End Mock {n}?").into(),
		body: format!("{} End Mock {n} now? {teacher} grades what you have written.", empty_line(total, empty)).into(),
		action: "End mock".into(),
		danger: false,
		busy,
		error,
	};
	let cancel_page = page.clone();
	let confirm_page = page.clone();
	let drawn = ask_first(
		&open,
		ask,
		move |window, cx| cancel_page.update(cx, |mock, cx| mock.close_end_confirm(window, cx)),
		move |window, cx| confirm_page.update(cx, |mock, cx| mock.confirm_end_now(window, cx)),
		window,
		cx,
	);
	page.update(cx, |mock, _| {
		if mock.confirm_end.is_none() {
			mock.confirm_end = Some(open);
		}
	});
	Some(drawn)
}
