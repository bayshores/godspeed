//! The self-test's browser windows: the lesson's first plugin and its demo, each opened hidden,
//! talked with, made to try the network and to leave its address, then closed. The run waits
//! `WATCH` before the first window opens, before each one closes and after it closed, so a watcher
//! can measure the app without a browser, with one, and whether each one's browser processes end.
//! A small demo of the test's own then has its form sent and its page reloaded, and three more, each
//! with an error of its own, tell it. Last, the check a demo passes before it reaches a lesson runs on
//! a demo with known faults.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::{App, AsyncApp, Entity, Subscription};
use gs_shell_rpc::DemoResult;

use super::{Run, report};
use crate::browser::headless_probe::run_demo;
use crate::browser::{DemoSession, Handshake, Page, PageEvent, PageWindow, READY_WITHIN, RELOAD_GAP};
use crate::lesson_bar::LessonBar;

const PLUGIN: &str = "a hidden browser window shows the lesson's plugin";
const DEMO: &str = "a hidden browser window shows the lesson's demo";
const DEMO_ERROR: &str = "an open demo tells the text of an uncaught error";
const DEMO_LOAD: &str = "an open demo tells first of a script that did not load";
const DEMO_QUIET: &str = "an open demo is refused storage, and tells no error of a resize put off or a request it stopped";
const DEMO_CHECK: &str = "the demo check names an uncaught error and refuses storage";
const DEMO_IMPORT: &str = "the demo check names a module script whose import fails";
/// Every check of this file, in the order they answer.
pub(super) const CHECKS: [&str; 7] = [PLUGIN, DEMO, DEMO_ERROR, DEMO_LOAD, DEMO_QUIET, DEMO_CHECK, DEMO_IMPORT];

const WATCH: Duration = Duration::from_secs(3);
const LOOK_AGAIN: Duration = Duration::from_millis(50);
/// Each step takes well under a second; a step that takes longer fails with its name.
pub(super) const STEP: Duration = Duration::from_secs(5);

/// Run in the page by the app: starts a fetch and posts what stopped it, then leaves the page. The
/// post does not wait for the fetch to end, which on an open network can take any time.
const TRY_TO_LEAVE: &str = r#"(async () => {
	const policy = new Promise((done) => addEventListener("securitypolicyviolation", (e) => done(e.effectiveDirective), { once: true }));
	fetch("https://example.invalid/").catch(() => {});
	const blockedBy = await Promise.race([policy, new Promise((done) => setTimeout(() => done("nothing"), 300))]);
	parent.postMessage({ selfTest: { blockedBy } }, "*");
	location.href = "https://example.invalid/away";
})();"#;
/// Throws from a script of the page's own.
const THROWING_DEMO: &str = r#"<!doctype html><script>addEventListener("load", () => { throw new Error("boom") })</script>"#;
/// Its script is at an address the app does not answer, so the one that uses it throws after it.
const UNLOADED_DEMO: &str = r#"<!doctype html><script src="missing.js"></script><script>lib.start()</script>"#;
/// The browser's notice that it put off a resize, and a request the page stops, before the error of
/// storage refused.
const QUIET_DEMO: &str = r#"<!doctype html><script>addEventListener("load", () => {
	dispatchEvent(new ErrorEvent("error", { message: "ResizeObserver loop completed with undelivered notifications." }));
	fetch("https://example.invalid/", { signal: AbortSignal.abort() });
	setTimeout(() => localStorage.getItem("speed"), 100);
})</script>"#;
/// The first two scripts and the last are each a fault. The third works without storage, and the
/// fourth has only what is no error.
const FAULTY_DEMO: &str = r#"<!doctype html><script>throw new Error("boom")</script>
<script>localStorage.setItem("speed", "1")</script>
<script>try { sessionStorage.setItem("speed", "1"); console.error("sessionStorage is open"); } catch {}</script>
<script>
dispatchEvent(new ErrorEvent("error", { message: "ResizeObserver loop limit exceeded" }));
fetch("https://example.invalid/", { signal: AbortSignal.abort() });
</script>
<script type="module">import "./missing.js"</script>"#;
/// Tells the app each time it loads and when its form's own listener ran.
const FORM_DEMO: &str = r#"<!doctype html><form><button>Go</button></form><script>
const say = (step) => parent.postMessage({ selfTest: step }, "*");
document.querySelector("form").addEventListener("submit", (e) => { e.preventDefault(); say("sent"); });
say("loaded");
</script>"#;
const AWAY: &str = "https://example.invalid/away";

/// What the page did when it tried to leave.
#[derive(Default)]
struct Tried {
	blocked_by: Option<String>,
	left: Option<String>,
}

/// Opens, checks and closes the plugin, then the demos, then runs the demo check, reporting one line
/// for each of CHECKS.
pub(super) fn check(bar: Entity<LessonBar>, run: Rc<RefCell<Run>>, started: Instant, cx: &mut App) {
	cx.spawn(async move |cx| {
		cx.background_executor().timer(WATCH).await;
		let outcome = plugin(&bar, started, cx).await;
		report(&run, PLUGIN, outcome);
		let outcome = match demo(&bar, started, cx).await {
			Ok(summary) => form_and_reset(cx).await.map(|()| format!("{summary}; a demo's form and reset work")),
			failed => failed,
		};
		report(&run, DEMO, outcome);
		for (check, html, error) in [(DEMO_ERROR, THROWING_DEMO, "boom"), (DEMO_LOAD, UNLOADED_DEMO, "missing.js"), (DEMO_QUIET, QUIET_DEMO, "localStorage")] {
			let outcome = first_error(html, error, cx).await;
			report(&run, check, outcome);
		}
		let tested = run_demo(FAULTY_DEMO.to_owned(), None, cx).await;
		report(&run, DEMO_CHECK, tested.as_ref().map_err(Clone::clone).and_then(names_errors));
		report(&run, DEMO_IMPORT, tested.as_ref().map_err(Clone::clone).and_then(names_import));
	})
	.detach();
}

async fn plugin(bar: &Entity<LessonBar>, started: Instant, cx: &mut AsyncApp) -> Result<String, String> {
	let listed = until(cx, "list of plugins", STEP, |cx| bar.read(cx).plugins().cloned()).await??;
	let name = listed.first().ok_or("no lesson plugin is installed")?["manifest"]["name"].str_or_empty().to_owned();
	let session = cx.update(|cx| bar.update(cx, |bar, cx| bar.toggle_plugin(0, false, cx))).ok_or_else(|| failed_to_open(bar, cx))?;
	let opened = started.elapsed();
	// The app fails a page that has not answered within READY_WITHIN, so a slow machine gets the
	// learner's limit and a missing answer shows the app's own reason. One more step leaves time
	// for the probe report that follows the handshake.
	until(cx, "handshake and probe report", READY_WITHIN + STEP, |cx| {
		let session = session.read(cx);
		let done = session.logged().iter().any(|log| log["logger"].as_str() == Some("probe-fonts"));
		match session.handshake() {
			Handshake::Failed(why) => Some(Err(why.clone())),
			Handshake::Ready if done => Some(Ok(())),
			_ => None,
		}
	})
	.await??;
	let answered = started.elapsed();
	let probe = cx.update(|cx| session.read(cx).logged().iter().find(|log| log["logger"].as_str() == Some("probe")).map(|log| log["data"].clone())).ok_or("the probe sent no report")?;
	let tried = try_to_leave(cx.update(|cx| session.read(cx).page().clone()), cx).await?;
	// The app closes a plugin whose page tried to leave. Its button would open it again.
	until(cx, "close of the plugin that tried to leave", STEP, |cx| bar.read(cx).open_plugin().is_none().then_some(())).await?;
	let closed = started.elapsed();
	cx.background_executor().timer(WATCH).await;
	let reached = |key: &str| probe[key].str_or_empty().to_owned();
	// WebKit gives a sandboxed page an empty cookie where other engines throw; either way it reads none.
	let no_cookie = reached("cookie").starts_with("threw") || reached("cookie") == "read 0 characters";
	let sealed = reached("origin") == "null" && reached("localStorage").starts_with("threw") && no_cookie;
	let summary = format!(
		"{name}: opened at {} ms, handshake and get_context by {} ms, closed at {} ms; probe {}; fetch blocked by {}; left for {}",
		opened.as_millis(),
		answered.as_millis(),
		closed.as_millis(),
		gs_json::stringify(&probe),
		tried.blocked_by.as_deref().unwrap_or("?"),
		tried.left.as_deref().unwrap_or("?")
	);
	let held = sealed && tried.blocked_by.as_deref() == Some("connect-src") && tried.left.as_deref() == Some(AWAY);
	if held { Ok(summary) } else { Err(format!("the page reached more than a plugin may: {summary}")) }
}

async fn demo(bar: &Entity<LessonBar>, started: Instant, cx: &mut AsyncApp) -> Result<String, String> {
	let opening = cx.update(|cx| {
		let session = bar.update(cx, |bar, cx| bar.toggle_demo(false, cx))?;
		let page = session.read(cx).page().clone();
		Some((session, steps_of(&page, cx)))
	});
	let (session, (said, _listening)) = opening.ok_or_else(|| failed_to_open(bar, cx))?;
	let opened = started.elapsed();
	until(cx, "load of the lesson's demo", STEP, |_| said.borrow().iter().any(|step| step == "loaded").then_some(())).await?;
	let answered = started.elapsed();
	let tried = try_to_leave(cx.update(|cx| session.read(cx).page().clone()), cx).await?;
	cx.background_executor().timer(WATCH).await;
	let errors = cx.update(|cx| session.read(cx).errors().to_vec());
	cx.update(|cx| bar.update(cx, |bar, cx| bar.toggle_demo(false, cx)));
	let closed = started.elapsed();
	cx.background_executor().timer(WATCH).await;
	let summary = format!(
		"opened at {} ms, loaded by {} ms, closed at {} ms; fetch blocked by {}, as in the lesson's card; left for {}",
		opened.as_millis(),
		answered.as_millis(),
		closed.as_millis(),
		tried.blocked_by.as_deref().unwrap_or("?"),
		tried.left.as_deref().unwrap_or("?")
	);
	let held = errors.is_empty() && tried.blocked_by.as_deref() == Some("nothing") && tried.left.as_deref() == Some(AWAY);
	// With the plugin and the demo closed, no GTK window is left and GTK's events stopped running.
	#[cfg(target_os = "linux")]
	let (summary, held) = {
		let (windows, pumping) = crate::browser::gtk_left();
		(format!("{summary}; GTK windows left {windows}, GTK events running {pumping}"), held && windows == 0 && !pumping)
	};
	if held { Ok(summary) } else { Err(format!("{summary}; errors {errors:?}")) }
}

/// The steps that `page` tells from here on, for as long as the subscription is kept.
fn steps_of(page: &Entity<PageWindow>, cx: &mut App) -> (Rc<RefCell<Vec<String>>>, Subscription) {
	let said = Rc::new(RefCell::new(Vec::new()));
	let heard = said.clone();
	let listening = cx.subscribe(page, move |_, event: &PageEvent, _| {
		if let PageEvent::Message(message) = event
			&& let Some(step) = message["selfTest"].as_str()
		{
			heard.borrow_mut().push(step.to_owned());
		}
	});
	(said, listening)
}

/// Opens `FORM_DEMO`, presses its button and reloads it, as a learner's Enter and Reset do.
async fn form_and_reset(cx: &mut AsyncApp) -> Result<(), String> {
	let (page, (said, _listening)) = cx.update(|cx| {
		let page = PageWindow::open(Page::Demo { title: "Form".to_owned(), html: Arc::from(FORM_DEMO) }, false, cx)?;
		let steps = steps_of(&page, cx);
		Ok::<_, String>((page, steps))
	})?;
	let outcome = send_and_reload(&page, &said, cx).await;
	cx.update(|cx| PageWindow::close(&page, cx));
	outcome
}

async fn send_and_reload(page: &Entity<PageWindow>, said: &RefCell<Vec<String>>, cx: &mut AsyncApp) -> Result<(), String> {
	let count = |step: &str| said.borrow().iter().filter(|said| *said == step).count();
	until(cx, "load of the demo with a form", STEP, |_| (count("loaded") == 1).then_some(())).await?;
	cx.update(|cx| page.read(cx).run(r#"document.querySelector("button").click()"#));
	until(cx, "submit event in the demo's form", STEP, |_| (count("sent") == 1).then_some(())).await?;
	cx.background_executor().timer(RELOAD_GAP).await;
	cx.update(|cx| page.read(cx).run("location.reload()"));
	until(cx, "second load after the demo's reset", STEP, |_| (count("loaded") == 2).then_some(())).await
}

/// Opens `html` as a lesson does and waits for the first error it tells, which must hold `expected`.
async fn first_error(html: &str, expected: &str, cx: &mut AsyncApp) -> Result<String, String> {
	let session = cx.update(|cx| DemoSession::open("Faulty", html, false, cx))?;
	let told = until(cx, "error from the demo", STEP, |cx| session.read(cx).errors().first().cloned()).await;
	cx.update(|cx| {
		let page = session.read(cx).page().clone();
		PageWindow::close(&page, cx);
	});
	told.and_then(|told| if told.contains(expected) { Ok(told) } else { Err(format!("it told {told:?}")) })
}

/// The demo check must find both errors of `FAULTY_DEMO` with their text, and no other.
fn names_errors(result: &DemoResult) -> Result<String, String> {
	let named = matches!(result.page_errors.as_slice(), [thrown, storage] if thrown.contains("boom") && storage.contains("localStorage"));
	let found = format!("page errors {:?}, console errors {:?}", result.page_errors, result.console_errors);
	if !result.ok && named && result.console_errors.is_empty() { Ok(found) } else { Err(found) }
}

/// The demo check must find the import of `FAULTY_DEMO` that did not load, and no other file.
fn names_import(result: &DemoResult) -> Result<String, String> {
	let found = format!("failed requests {:?}", result.failed_requests);
	if matches!(result.failed_requests.as_slice(), [import] if import.contains("module script")) { Ok(found) } else { Err(found) }
}

/// Runs `TRY_TO_LEAVE` in the page and waits until it has posted and tried to leave.
async fn try_to_leave(page: Entity<PageWindow>, cx: &mut AsyncApp) -> Result<Tried, String> {
	let tried = Rc::new(RefCell::new(Tried::default()));
	let _heard: Subscription = cx.update(|cx| {
		let tried = tried.clone();
		cx.subscribe(&page, move |_, event: &PageEvent, _| {
			let mut tried = tried.borrow_mut();
			match event {
				// The page posts other messages too (the demo that it loaded), which must not wipe this one.
				PageEvent::Message(message) => {
					if let Some(blocked_by) = message["selfTest"]["blockedBy"].as_str() {
						tried.blocked_by = Some(blocked_by.to_owned());
					}
				}
				PageEvent::Left(url) => tried.left = Some(url.clone()),
				PageEvent::Closed => {}
			}
		})
	});
	cx.update(|cx| page.read(cx).run(TRY_TO_LEAVE));
	let done = until(cx, "post and leave from the page", STEP, |_| {
		let tried = tried.borrow();
		(tried.blocked_by.is_some() && tried.left.is_some()).then_some(())
	})
	.await;
	let tried = tried.take();
	// Which half never came tells a page that cannot post from a leave that was never seen.
	done.map_err(|why| format!("{why} (post {}, leave {})", tried.blocked_by.as_deref().unwrap_or("none"), tried.left.as_deref().unwrap_or("none")))?;
	Ok(tried)
}

fn failed_to_open(bar: &Entity<LessonBar>, cx: &AsyncApp) -> String {
	cx.update(|cx| bar.read(cx).failed().map_or("the window did not open", |failed| failed.why.as_str()).to_owned())
}

/// Waits until `ready` gives a value, at most `within`; `what` names it in the failure.
pub(super) async fn until<T>(cx: &mut AsyncApp, what: &str, within: Duration, mut ready: impl FnMut(&mut App) -> Option<T>) -> Result<T, String> {
	let began = Instant::now();
	loop {
		if let Some(value) = cx.update(&mut ready) {
			return Ok(value);
		}
		if began.elapsed() > within {
			return Err(format!("no {what} within {} s", within.as_secs()));
		}
		cx.background_executor().timer(LOOK_AGAIN).await;
	}
}

