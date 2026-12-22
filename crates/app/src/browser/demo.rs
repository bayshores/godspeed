//! A teacher's demo in a browser window: the demo builder's HTML with the bridge the lesson's card
//! adds, which tells the app the page's height and every uncaught error.

use std::sync::Arc;

use gpui_kit::{App, AppContext as _, Context, Entity, EventEmitter, Subscription};

use super::page_window::{PageEvent, PageWindow};
use super::scheme::Page;

/// The card's bridge, unchanged: the page's height as it changes, and uncaught errors.
const BRIDGE: &str = r#"<script>(function(){
var send=function(m){try{parent.postMessage(m,"*")}catch(e){}};
var post=function(){
var b=document.body;
if(!b){send({type:"demo-resize",height:document.documentElement.scrollHeight});return}
var h=Math.max(b.scrollHeight,b.getBoundingClientRect().height);
var cs=getComputedStyle(b);
h+=(parseFloat(cs.marginTop)||0)+(parseFloat(cs.marginBottom)||0);
send({type:"demo-resize",height:Math.ceil(h)})
};
if(typeof ResizeObserver!=="undefined"){new ResizeObserver(post).observe(document.documentElement)}
window.addEventListener("resize",post);
window.addEventListener("load",post);
window.addEventListener("error",function(e){send({type:"demo-error",message:e.message||String(e)})});
setTimeout(post,50);
setTimeout(post,400);
})();</script>"#;

/// The demo's HTML with the bridge after all of it, where a browser still runs it as part of the
/// body. Put before a `</body>` it could land inside a script that only holds that text, and end it.
fn with_bridge(html: &str) -> String {
	format!("{html}{BRIDGE}")
}

/// Maximum uncaught demo errors retained per session.
const MAX_ERRORS: usize = 256;

/// Events surfaced from an open `DemoSession` window.
pub(crate) enum DemoEvent {
	Error(String),
	Closed,
}

/// An open demo and what its page said: its height and its uncaught errors. Its window refuses
/// any other address it tries to go to.
pub(crate) struct DemoSession {
	page: Entity<PageWindow>,
	height: Option<f64>,
	errors: Vec<String>,
	last_error: Option<String>,
	_page: Subscription,
}

impl EventEmitter<DemoEvent> for DemoSession {}

impl DemoSession {
	/// Opens `html` titled `title` in a browser window, shown or hidden.
	pub(crate) fn open(title: &str, html: &str, show: bool, cx: &mut App) -> Result<Entity<Self>, String> {
		let page = Page::Demo { title: title.to_owned(), html: Arc::from(with_bridge(html)) };
		let shown = PageWindow::open(page, show, cx)?;
		Ok(cx.new(|cx| Self { height: None, errors: Vec::new(), last_error: None, _page: cx.subscribe(&shown, Self::heard), page: shown }))
	}

	fn heard(&mut self, _: Entity<PageWindow>, event: &PageEvent, cx: &mut Context<Self>) {
		match event {
			PageEvent::Message(message) => match message["type"].as_str() {
				Some("demo-resize") => self.height = message["height"].as_f64().filter(|height| height.is_finite() && *height > 0.),
				Some("demo-error") => {
					let text = message["message"].as_str().map(str::trim).filter(|s| !s.is_empty()).unwrap_or("unknown error").to_owned();
					if record_demo_error(&mut self.errors, &mut self.last_error, text.clone()) {
						cx.emit(DemoEvent::Error(text));
					} else {
						return;
					}
				}
				_ => {}
			},
			PageEvent::Closed => cx.emit(DemoEvent::Closed),
			PageEvent::Left(_) => {}
		}
		cx.notify();
	}

	/// The page's height once it has told it.
	pub(crate) fn height(&self) -> Option<f64> {
		self.height
	}

	/// The page's uncaught errors.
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
	fn the_bridge_leaves_the_demo_whole_and_comes_after_it() {
		for demo in [
			"<p>x</p></BODY></html>",
			"<p>x</p>",
			r#"<body><script>f.srcdoc="<body></body>";go()</script></body>"#,
			r#"<body><script>f.srcdoc="<body></body>";go()</script>"#,
		] {
			assert_eq!(with_bridge(demo).strip_prefix(demo), Some(BRIDGE), "{demo}");
		}
	}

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

