//! Mock Exam widgets in Quiet: Waiting (`Writing` / `Ready` / `Grading`), Run (`Running` /
//! `Paused` with code editor, Run examples, and written answers), Results (`Graded` with feedback
//! and Go over), and the End mock confirmation dialog (`kit::dialog::ask_first`).

pub(crate) mod results;
pub(crate) mod run;
pub(crate) mod waiting;

use gpui_kit::{AnyElement, App, Entity, Window};

use crate::derive::mock::submitted_line;
use crate::kit::dialog::{AskFirst, ask_first};
use crate::pages::mock::MockPage;

/// Renders the "Ask first" confirmation dialog for ending a running mock early (or after
/// submitting the final question).
pub(crate) fn end_dialog(page: &Entity<MockPage>, teacher: &str, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	if !page.update(cx, |mock, cx| mock.prune_end_dialog(window, cx)) {
		return None;
	}
	let (n, total, not_submitted, busy, error) = {
		let mock = page.read(cx);
		let view = mock.view.ready()?;
		let total = view.mock.questions.len();
		let not_submitted = view.mock.questions.iter().filter(|q| !mock.works.get(&q.id).is_some_and(|w| w.submitted)).count();
		(view.mock.n, total, not_submitted, mock.action_busy, mock.action_error.clone())
	};
	let open = page.update(cx, |mock, _| mock.confirm_end.take())?;
	let ask = AskFirst {
		name: "mock-end",
		title: format!("End Mock {n}?").into(),
		body: format!("{} End Mock {n} now? {teacher} grades what you have written.", submitted_line(total, not_submitted)).into(),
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
