//! Requests get their typed answers by id over the in-process channel.

use gs_base::clock;
use gs_shell_rpc::{DemoOutcome, DemoResult, ShellLink, SvgOutcome, ToServer, ToShell};

#[tokio::test]
async fn requests_get_their_own_answers() {
	let (link, mut rx) = ShellLink::channel();
	let demo = gs_base::tasks::spawn("test", {
		let link = link.clone();
		async move { link.demo("<p>hi</p>", None).await }
	});
	let ToShell::Demo { id: demo_id, html, probe } = rx.recv().await.expect("a demo request") else { panic!("a demo request") };
	assert_eq!((demo_id, html.as_str(), probe), (1, "<p>hi</p>", None));

	let svg = gs_base::tasks::spawn("test", {
		let link = link.clone();
		async move { link.svg("<svg/>", 9, 7).await }
	});
	let ToShell::Svg { id: svg_id, svg: drawing, width, height } = rx.recv().await.expect("an svg request") else { panic!("an svg request") };
	assert_eq!((svg_id, drawing.as_str(), width, height), (2, "<svg/>", 9, 7));

	// Answers in the other order, plus one for an id nobody waits for.
	link.receive(ToServer::SvgDone { id: 99, outcome: SvgOutcome::Png("late".into()) });
	link.receive(ToServer::SvgDone { id: svg_id, outcome: SvgOutcome::Error("no view".into()) });
	let result = DemoResult { ok: true, ..DemoResult::default() };
	link.receive(ToServer::DemoDone { id: demo_id, outcome: DemoOutcome::Result(result.clone()) });
	assert_eq!(svg.await.unwrap(), Err("no view".to_owned()));
	assert_eq!(demo.await.unwrap(), Ok(result));
}

#[tokio::test]
async fn a_notification_answers_whether_it_went_to_the_system() {
	let (link, mut rx) = ShellLink::channel();
	let shown = gs_base::tasks::spawn("test", {
		let link = link.clone();
		async move { link.notify("Quiz 2 is tomorrow", "Algebra.").await }
	});
	let ToShell::Notify { id, title, body } = rx.recv().await.expect("a notify request") else { panic!("a notify request") };
	assert_eq!((title.as_str(), body.as_str()), ("Quiz 2 is tomorrow", "Algebra."));
	link.receive(ToServer::NotifyDone { id, shown: false });
	assert_eq!(shown.await.unwrap(), Ok(false));
}

#[tokio::test]
async fn an_answer_of_the_wrong_kind_is_skipped() {
	let (link, mut rx) = ShellLink::channel();
	let demo = gs_base::tasks::spawn("test", {
		let link = link.clone();
		async move { link.demo("<p>hi</p>", None).await }
	});
	let ToShell::Demo { id, .. } = rx.recv().await.expect("a demo request") else { panic!("a demo request") };
	link.receive(ToServer::SvgDone { id, outcome: SvgOutcome::Png("png".into()) });
	clock::sleep(50).await;
	assert!(!demo.is_finished(), "the demo still waits for its own answer");
	link.receive(ToServer::DemoDone { id, outcome: DemoOutcome::Error("no view".into()) });
	assert_eq!(demo.await.unwrap(), Err("no view".to_owned()));
}
