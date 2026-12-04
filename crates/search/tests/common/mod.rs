//! Shared by the integration tests that run the model.

/// Linux loads ONNX Runtime at run time: the tests load the copy
/// `node scripts/fetch-onnxruntime.mjs` puts in `.stage/`, which then serves the whole test
/// process, and the embedder builds the environment on it. Macs and Windows link it in.
pub fn load_runtime() {
	#[cfg(target_os = "linux")]
	let _ = ort::init_from(format!("{}/../../.stage/libonnxruntime.so", env!("CARGO_MANIFEST_DIR"))).expect("ONNX Runtime is missing from .stage/: run node scripts/fetch-onnxruntime.mjs");
}
