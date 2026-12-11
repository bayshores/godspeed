//! Requests get their typed answers over embedded oneshot reply channels.

use gs_base::clock;
use gs_shell_rpc::{DemoResult, ShellLink, ToShell};

#[tokio::test]
async fn requests_get_their_own_answers() {
	let (link, mut rx) = ShellLink::channel();
	let demo = gs_base::tasks::spawn("test", {
		let link = link.clone();
		async move { link.demo("<p>hi</p>", Some("1 + 1")).await }
	});
	let ToShell::Demo { html, probe, reply: demo_reply } = rx.recv().await.expect("a demo request") else { panic!("a demo request") };
	assert_eq!((html.as_str(), probe.as_deref()), ("<p>hi</p>", Some("1 + 1")));

	let svg = gs_base::tasks::spawn("test", {
		let link = link.clone();
		async move { link.svg("<svg/>", 9, 7).await }
	});
	let ToShell::Svg { svg: drawing, width, height, reply: svg_reply } = rx.recv().await.expect("an svg request") else { panic!("an svg request") };
	assert_eq!((drawing.as_str(), width, height), ("<svg/>", 9, 7));

	// Answers arrive out of order directly on each request's reply sender.
	svg_reply.send(Err("no view".into())).expect("svg waiter alive");
	let result = DemoResult { ok: true, ..DemoResult::default() };
	demo_reply.send(Ok(result.clone())).expect("demo waiter alive");
	assert_eq!(svg.await.unwrap(), Err("no view".to_owned()));
	assert_eq!(demo.await.unwrap(), Ok(result));

	let svg_ok = gs_base::tasks::spawn("test", {
		let link = link.clone();
		async move { link.svg("<svg/>", 4, 4).await }
	});
	let ToShell::Svg { reply, .. } = rx.recv().await.expect("second svg request") else { panic!("second svg request") };
	reply.send(Ok("base64png".into())).expect("svg waiter alive");
	assert_eq!(svg_ok.await.unwrap(), Ok("base64png".to_owned()));

	let demo_err = gs_base::tasks::spawn("test", {
		let link = link.clone();
		async move { link.demo("<p>bad</p>", None).await }
	});
	let ToShell::Demo { reply, .. } = rx.recv().await.expect("second demo request") else { panic!("second demo request") };
	reply.send(Err("demo view failed".into())).expect("demo waiter alive");
	assert_eq!(demo_err.await.unwrap(), Err("demo view failed".to_owned()));
}

#[tokio::test]
async fn a_notification_answers_whether_it_went_to_the_system() {
	let (link, mut rx) = ShellLink::channel();
	let shown = gs_base::tasks::spawn("test", {
		let link = link.clone();
		async move { link.notify("Quiz 2 is tomorrow", "Algebra.").await }
	});
	let ToShell::Notify { title, body, reply } = rx.recv().await.expect("a notify request") else { panic!("a notify request") };
	assert_eq!((title.as_str(), body.as_str()), ("Quiz 2 is tomorrow", "Algebra."));
	reply.send(false).expect("notify waiter alive");
	assert_eq!(shown.await.unwrap(), Ok(false));

	let shown_yes = gs_base::tasks::spawn("test", {
		let link = link.clone();
		async move { link.notify("Midterm", "Geometry.").await }
	});
	let ToShell::Notify { reply, .. } = rx.recv().await.expect("second notify request") else { panic!("second notify request") };
	reply.send(true).expect("notify waiter alive");
	assert_eq!(shown_yes.await.unwrap(), Ok(true));
}

#[tokio::test]
async fn dropped_requests_fail_immediately_instead_of_timing_out() {
	let (link, mut rx) = ShellLink::channel();

	let demo = gs_base::tasks::spawn("test", {
		let link = link.clone();
		async move { link.demo("<p>hi</p>", None).await }
	});
	let msg = rx.recv().await.expect("a demo request");
	drop(msg);
	let demo_res = clock::within(500, demo).await.expect("dropped demo failed immediately").unwrap();
	assert_eq!(demo_res, Err("desktop shell closed without answering".to_owned()));

	let svg = gs_base::tasks::spawn("test", {
		let link = link.clone();
		async move { link.svg("<svg/>", 8, 8).await }
	});
	let msg = rx.recv().await.expect("an svg request");
	drop(msg);
	let svg_res = clock::within(500, svg).await.expect("dropped svg failed immediately").unwrap();
	assert_eq!(svg_res, Err("desktop shell closed without answering".to_owned()));

	let notify = gs_base::tasks::spawn("test", {
		let link = link.clone();
		async move { link.notify("Reminder", "Body").await }
	});
	let msg = rx.recv().await.expect("a notify request");
	drop(msg);
	let notify_res = clock::within(500, notify).await.expect("dropped notify failed immediately").unwrap();
	assert_eq!(notify_res, Err("desktop shell closed without answering".to_owned()));

	// Dropping the shell receiver fails subsequent requests immediately too.
	drop(rx);
	assert_eq!(clock::within(500, link.demo("<p/>", None)).await, Some(Err("desktop shell closed without answering".to_owned())));
	assert_eq!(clock::within(500, link.svg("<svg/>", 4, 4)).await, Some(Err("desktop shell closed without answering".to_owned())));
	assert_eq!(clock::within(500, link.notify("T", "B")).await, Some(Err("desktop shell closed without answering".to_owned())));
}
