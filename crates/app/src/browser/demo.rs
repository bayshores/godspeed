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

/// The demo's HTML with the bridge before its closing body tag, or at its end.
fn with_bridge(html: &str) -> String {
	match html.to_ascii_lowercase().find("</body>") {
		Some(at) => format!("{}{BRIDGE}{}", &html[..at], &html[at..]),
		None => format!("{html}{BRIDGE}"),
	}
}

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
	_page: Subscription,
}

impl EventEmitter<DemoEvent> for DemoSession {}

impl DemoSession {
	/// Opens `html` titled `title` in a browser window, shown or hidden.
	pub(crate) fn open(title: &str, html: &str, show: bool, cx: &mut App) -> Result<Entity<Self>, String> {
		let page = Page::Demo { title: title.to_owned(), html: Arc::from(with_bridge(html)) };
		let shown = PageWindow::open(page, show, cx)?;
		Ok(cx.new(|cx| Self { height: None, errors: Vec::new(), _page: cx.subscribe(&shown, Self::heard), page: shown }))
	}

	fn heard(&mut self, _: Entity<PageWindow>, event: &PageEvent, cx: &mut Context<Self>) {
		match event {
			PageEvent::Message(message) => match message["type"].as_str() {
				Some("demo-resize") => self.height = message["height"].as_f64().filter(|height| height.is_finite() && *height > 0.),
				Some("demo-error") => {
					let text = message["message"].as_str().map(str::trim).filter(|s| !s.is_empty()).unwrap_or("unknown error").to_owned();
					self.errors.push(text.clone());
					cx.emit(DemoEvent::Error(text));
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

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_bridge_goes_before_the_closing_body_tag_or_at_the_end() {
		assert_eq!(with_bridge("<p>x</p></BODY></html>"), format!("<p>x</p>{BRIDGE}</BODY></html>"));
		assert_eq!(with_bridge("<p>x</p>"), format!("<p>x</p>{BRIDGE}"));
	}
}

