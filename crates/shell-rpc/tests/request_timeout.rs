//! Requests the shell holds without answering end after 60 s by the app clock with per-kind
//! timeout messages (its own test binary: it moves the clock).

use gs_base::clock;
use gs_shell_rpc::ShellLink;

#[tokio::test]
async fn unanswered_requests_time_out_with_per_kind_messages() {
	let (link, mut rx) = ShellLink::channel();
	let demo = gs_base::tasks::spawn("test", {
		let link = link.clone();
		async move { link.demo("", None).await }
	});
	let svg = gs_base::tasks::spawn("test", {
		let link = link.clone();
		async move { link.svg("<svg/>", 10, 10).await }
	});
	let notify = gs_base::tasks::spawn("test", {
		let link = link.clone();
		async move { link.notify("Title", "Body").await }
	});
	// Receive and hold all three requests so their reply senders stay alive without answering.
	let _held = (rx.recv().await.expect("first"), rx.recv().await.expect("second"), rx.recv().await.expect("third"));
	// Lets all three requests register their 60 s wait before the clock jumps.
	clock::sleep(50).await;
	assert!(!demo.is_finished());
	assert!(!svg.is_finished());
	assert!(!notify.is_finished());
	clock::advance(60_000);
	assert_eq!(demo.await.unwrap(), Err("demo check timed out".to_owned()));
	assert_eq!(svg.await.unwrap(), Err("svg render timed out".to_owned()));
	assert_eq!(notify.await.unwrap(), Err("notification timed out".to_owned()));
}
