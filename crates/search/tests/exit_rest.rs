//! The rest before an exit, on the real model: alone in its test process, since the rest holds for
//! the life of a process. Needs models/ at the repo root (node scripts/fetch-model.mjs).

mod common;

use std::future::{Future, poll_fn};
use std::path::PathBuf;
use std::pin::Pin;
use std::task::Poll;
use std::time::Duration;

use gs_search::embed::{DIMS, Embedder, rest_before_exit};

/// One look at `work`: its answer, if it is there already.
async fn answer_now<T>(work: &mut Pin<Box<impl Future<Output = T>>>) -> Option<T> {
	poll_fn(|cx| {
		Poll::Ready(match work.as_mut().poll(cx) {
			Poll::Ready(answer) => Some(answer),
			Poll::Pending => None,
		})
	})
	.await
}

#[tokio::test]
async fn the_rest_waits_for_the_batch_in_flight_and_stops_every_later_one() {
	let models = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../models"));
	assert!(models.join("Snowflake").exists(), "models/ is missing: run node scripts/fetch-model.mjs");
	common::load_runtime();
	let loaded = Embedder::new(models.clone());
	assert_eq!(loaded.embed_batch(vec!["a".to_owned()]).await.unwrap().len(), DIMS, "the model runs before the rest");
	let stopped = Err("The search worker stopped (code 1)".to_owned());

	// Long enough that the rest meets it inside ONNX Runtime, and far shorter than the rest waits.
	let long = vec!["a page of words ".repeat(200); 4];
	let rows = long.len();
	let mut in_flight = Box::pin(loaded.embed_batch(long));
	assert!(answer_now(&mut in_flight).await.is_none(), "the long batch is sent and takes a while");
	std::thread::sleep(Duration::from_millis(200));
	rest_before_exit();
	match answer_now(&mut in_flight).await {
		// A slow machine may not have started the batch yet: then it is stopped like a later one.
		Some(answer) => assert!(answer == stopped || answer.as_ref().is_ok_and(|vectors| vectors.len() == rows * DIMS), "{answer:?}"),
		None => assert_eq!(in_flight.await, stopped, "the rest returned while a batch was still inside ONNX Runtime"),
	}

	rest_before_exit();
	assert_eq!(loaded.embed_batch(vec!["b".to_owned()]).await, stopped, "a loaded model stays out of ONNX Runtime");
	assert_eq!(loaded.embed_batch(vec!["c".to_owned()]).await, stopped, "and its thread stays to answer the next batch too");
	assert_eq!(Embedder::new(models).embed_batch(vec!["d".to_owned()]).await, stopped, "a model never loaded is not loaded now");
}
