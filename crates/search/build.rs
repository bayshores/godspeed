//! On Apple silicon ort links ONNX Runtime in, and its CoreML code checks the macOS version with a
//! function from clang's runtime. The standard library defines that function too, but a release
//! build's LTO drops it (pykeio/ort#681), so the link takes clang's runtime itself.

fn main() -> Result<(), String> {
	let target = |key: &str| std::env::var(key).unwrap_or_default();
	if target("CARGO_CFG_TARGET_OS") != "macos" || target("CARGO_CFG_TARGET_ARCH") != "aarch64" {
		return Ok(());
	}
	println!("cargo:rerun-if-env-changed=CC");
	let cc = std::env::var("CC").unwrap_or_else(|_| "clang".to_owned());
	let out = std::process::Command::new(&cc).arg("--print-resource-dir").output().map_err(|err| format!("{cc} --print-resource-dir: {err}"))?;
	if !out.status.success() {
		return Err(format!("{cc} --print-resource-dir failed: {}", String::from_utf8_lossy(&out.stderr)));
	}
	let dir = String::from_utf8(out.stdout).map_err(|err| format!("{cc} --print-resource-dir: {err}"))?;
	println!("cargo:rustc-link-search=native={}/lib/darwin", dir.trim());
	println!("cargo:rustc-link-lib=clang_rt.osx");
	Ok(())
}
