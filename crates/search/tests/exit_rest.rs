//! The rest before an exit, on the real model: alone in its test process, since the rest holds for
//! the life of a process. Needs models/ at the repo root (node scripts/fetch-model.mjs).

mod common;

use std::path::PathBuf;

use gs_search::embed::{DIMS, Embedder, rest_before_exit};

#[tokio::test]
async fn after_the_rest_a_batch_is_answered_as_by_a_stopped_worker() {
	let models = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../models"));
	assert!(models.join("Snowflake").exists(), "models/ is missing: run node scripts/fetch-model.mjs");
	common::load_runtime();
	let loaded = Embedder::new(models.clone());
	assert_eq!(loaded.embed_batch(vec!["a".to_owned()]).await.unwrap().len(), DIMS, "the model runs before the rest");

	rest_before_exit();
	rest_before_exit();
	let stopped = Err("The search worker stopped (code 1)".to_owned());
	assert_eq!(loaded.embed_batch(vec!["b".to_owned()]).await, stopped, "a loaded model stays out of ONNX Runtime");
	assert_eq!(loaded.embed_batch(vec!["c".to_owned()]).await, stopped, "and so does the thread started for the next batch");
	assert_eq!(Embedder::new(models).embed_batch(vec!["d".to_owned()]).await, stopped, "a model never loaded is not loaded now");
}
