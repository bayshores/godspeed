//! A teacher's demo in a browser window: the demo builder's HTML, and the errors its page tells of.

use std::sync::Arc;

use gpui_kit::{App, AppContext as _, Context, Entity, EventEmitter, Subscription};

use super::page_window::{PageEvent, PageWindow};
use super::scheme::Page;

/// Maximum uncaught demo errors retained per session.
const MAX_ERRORS: usize = 256;

/// Events surfaced from an open `DemoSession` window.
pub(crate) enum DemoEvent {
	Error(String),
	Closed,
}

/// An open demo and the first error of each load of its page. Its window refuses any other address
/// it tries to go to.
pub(crate) struct DemoSession {
	page: Entity<PageWindow>,
	errors: Vec<String>,
	last_error: Option<String>,
	_page: Subscription,
}

impl EventEmitter<DemoEvent> for DemoSession {}

impl DemoSession {
	/// Opens `html` titled `title` in a browser window, shown or hidden.
	pub(crate) fn open(title: &str, html: &str, show: bool, cx: &mut App) -> Result<Entity<Self>, String> {
		let page = Page::Demo { title: title.to_owned(), html: Arc::from(html) };
		let shown = PageWindow::open(page, show, cx)?;
		Ok(cx.new(|cx| Self { errors: Vec::new(), last_error: None, _page: cx.subscribe(&shown, Self::heard), page: shown }))
	}

	fn heard(&mut self, _: Entity<PageWindow>, event: &PageEvent, cx: &mut Context<Self>) {
		match event {
			PageEvent::Message(message) if message["type"].as_str() == Some("demo-error") => {
				let text = message["message"].as_str().map(str::trim).filter(|s| !s.is_empty()).unwrap_or("unknown error").to_owned();
				if record_demo_error(&mut self.errors, &mut self.last_error, text.clone()) {
					cx.emit(DemoEvent::Error(text));
				}
			}
			PageEvent::Closed => cx.emit(DemoEvent::Closed),
			PageEvent::Message(_) | PageEvent::Left(_) => {}
		}
	}

	/// The first error of each load of the page.
	pub(crate) fn errors(&self) -> &[String] {
		&self.errors
	}

	/// The page's window.
	pub(crate) fn page(&self) -> &Entity<PageWindow> {
		&self.page
	}
}

/// Records one demo error up to `MAX_ERRORS` and deduplicates repeated identical emissions.
fn record_demo_error(errors: &mut Vec<String>, last_error: &mut Option<String>, text: String) -> bool {
	if last_error.as_deref() == Some(text.as_str()) {
		return false;
	}
	*last_error = Some(text.clone());
	if errors.len() < MAX_ERRORS {
		errors.push(text);
	}
	true
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn demo_errors_are_capped_and_consecutive_duplicates_are_deduplicated() {
		let mut errors = Vec::new();
		let mut last = None;
		assert!(record_demo_error(&mut errors, &mut last, "boom".to_owned()));
		assert!(!record_demo_error(&mut errors, &mut last, "boom".to_owned()));
		assert_eq!(errors.len(), 1);
		for i in 0..300 {
			assert!(record_demo_error(&mut errors, &mut last, format!("err-{i}")));
		}
		assert_eq!(errors.len(), MAX_ERRORS);
	}
}

