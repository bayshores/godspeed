//! The rest before an exit, on the real model: alone in its test process, since the rest holds for
//! the life of a process. Needs models/ at the repo root (node scripts/fetch-model.mjs).

mod common;

use std::future::{Future, poll_fn};
use std::path::PathBuf;
use std::pin::Pin;
use std::task::Poll;
use std::time::{Duration, Instant};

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

	// Sized on this machine to run for about a second and a half: long enough that the rest meets
	// it inside ONNX Runtime, and far shorter than the rest waits.
	let page = "a page of words ".repeat(200);
	let timed = Instant::now();
	loaded.embed_batch(vec![page.clone()]).await.unwrap();
	let rows = usize::try_from(1500 / timed.elapsed().as_millis().max(1)).unwrap_or(1).clamp(1, 32);
	let mut in_flight = Box::pin(loaded.embed_batch(vec![page; rows]));
	assert!(answer_now(&mut in_flight).await.is_none(), "the long batch is sent and takes a while");
	std::thread::sleep(Duration::from_millis(50));
	let resting = Instant::now();
	rest_before_exit();
	let waited = resting.elapsed();
	match answer_now(&mut in_flight).await {
		Some(Ok(vectors)) => {
			assert_eq!(vectors.len(), rows * DIMS);
			assert!(waited >= Duration::from_millis(100), "the batch of {rows} ended {waited:?} into the rest, too soon to show that the rest waits for it");
		}
		// A machine too busy to start the batch in time: it is stopped like a later one.
		Some(answer) => assert_eq!(answer, stopped),
		None => assert_eq!(in_flight.await, stopped, "the rest returned after {waited:?} with the batch of {rows} still inside ONNX Runtime (it gives up after 5 s)"),
	}

	rest_before_exit();
	assert_eq!(loaded.embed_batch(vec!["b".to_owned()]).await, stopped, "a loaded model stays out of ONNX Runtime");
	assert_eq!(loaded.embed_batch(vec!["c".to_owned()]).await, stopped, "and its thread stays to answer the next batch too");
	assert_eq!(Embedder::new(models).embed_batch(vec!["d".to_owned()]).await, stopped, "a model never loaded is not loaded now");
}
