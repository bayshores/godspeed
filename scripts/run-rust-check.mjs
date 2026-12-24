/**
 * run-rust-check.mjs: run the workspace Rust tests, vendored patch tests (unless
 * `GS_SKIP_VENDOR_TESTS=1`), clippy (all targets, then lib/bins forbidding unwrap and expect),
 * and cargo machete.
 *
 *   node scripts/run-rust-check.mjs
 */
import { spawnSync } from "node:child_process";

function run(command, args, opts = {}) {
	const result = spawnSync(command, args, {
		stdio: opts.capture ? ["inherit", "pipe", "inherit"] : "inherit",
		encoding: "utf-8",
		maxBuffer: 64 * 1024 * 1024,
	});
	if (opts.capture) process.stdout.write(result.stdout ?? "");
	if (result.error || result.signal) {
		console.error(`run-rust-check: ${command} did not finish: ${result.error?.message ?? `stopped by ${result.signal}`}`);
		process.exit(1);
	}
	if ((result.status ?? 1) !== 0) process.exit(result.status ?? 1);
	return result.stdout ?? "";
}

run("cargo", ["test", "--workspace"]);

if (process.env.GS_SKIP_VENDOR_TESTS === "1") {
	console.log("run-rust-check: skipping vendored patch tests (GS_SKIP_VENDOR_TESTS=1).");
} else {
	const gpuiOut = run("cargo", ["test", "-p", "gpui-pre", "--lib", "--", "paint_transform", "shapes_as_one", "a_cut_keeps_signs_whole", "right_to_left", "reads_as_one"], { capture: true });
	if (!/test result: ok\. 31 passed/.test(gpuiOut)) {
		console.error("run-rust-check: expected 31 passed tests in gpui-pre.");
		process.exit(1);
	}
	const schedOut = run(
		"cargo",
		["test", "-p", "gpui-pre-scheduler", "--lib", "--", "--exact", "tests::test_block_with_timeout_does_not_deadlock_with_off_thread_scheduling"],
		{ capture: true },
	);
	if (!/test result: ok\. 1 passed/.test(schedOut)) {
		console.error("run-rust-check: expected 1 passed deadlock test in gpui-pre-scheduler.");
		process.exit(1);
	}
	run(process.execPath, ["scripts/test-gpui-base-patch.mjs"]);
}

run("cargo", ["clippy", "--workspace", "--all-targets", "--", "-D", "warnings"]);
run("cargo", ["clippy", "--workspace", "--lib", "--bins", "--", "-D", "warnings", "-D", "clippy::unwrap_used", "-D", "clippy::expect_used"]);
run("cargo", ["machete"]);
