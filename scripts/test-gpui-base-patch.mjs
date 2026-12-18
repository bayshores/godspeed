/**
 * test-gpui-base-patch.mjs: run the tests of the godspeed patch to GPUI Kit's text crate in
 * `vendor/gpui-base`, with GPUI Kit's own tests of the text view the patch changes.
 *
 *   node scripts/test-gpui-base-patch.mjs
 *
 * Cargo tests a crate outside the workspace only when it has no test-only dependencies, and
 * gpui-base has some. So the tests run in a copy of it that is a workspace of its own, in
 * `target/gpui-base-test`: with the workspace's `Cargo.lock` and target folder, so it builds against
 * the crates the app builds, the vendored gpui included, and without the test-only dependencies
 * that only GPUI Kit's benchmarks and outside tests use. A GPUI Kit test reads the README four
 * folders above its file, which the copy gets as a placeholder.
 *
 * `npm run rust:check` runs it, inside its heavy job.
 */
import { spawnSync } from "node:child_process";
import { cpSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import path from "node:path";

const root = path.resolve(import.meta.dirname, "..");
const target = path.join(root, "target");
const place = path.join(target, "gpui-base-test");
const copy = path.join(place, "vendor", "gpui-base");
/** The test-only dependencies of GPUI Kit's benchmarks and its tests outside `src`. */
const LEFT_OUT = new Set(["[dev-dependencies.criterion]", "[dev-dependencies.gpui-fast]", "[dev-dependencies.gpui-fast-platform]", "[[bench]]", "[[test]]"]);

rmSync(place, { recursive: true, force: true });
mkdirSync(path.dirname(copy), { recursive: true });
cpSync(path.join(root, "vendor", "gpui-base"), copy, { recursive: true });
cpSync(path.join(root, "Cargo.lock"), path.join(copy, "Cargo.lock"));
writeFileSync(path.join(place, "README.md"), "A placeholder a GPUI Kit test reads.\n");

const manifest = readFileSync(path.join(copy, "Cargo.toml"), "utf-8")
	.split(/^(?=\[)/m)
	.filter((section) => !LEFT_OUT.has(section.split("\n")[0].trim()))
	.join("");
const vendored = (name) => JSON.stringify(path.join(root, "vendor", name));
writeFileSync(
	path.join(copy, "Cargo.toml"),
	`${manifest}\n[workspace]\n\n[patch.crates-io]\ngpui-pre = { path = ${vendored("gpui-pre")} }\ngpui-pre-scheduler = { path = ${vendored("gpui-pre-scheduler")} }\n`,
);

const run = spawnSync("cargo", ["test", "--manifest-path", path.join(copy, "Cargo.toml"), "--features", "test-support", "--lib", "--", "text::"], {
	stdio: ["inherit", "pipe", "inherit"],
	encoding: "utf-8",
	maxBuffer: 64 * 1024 * 1024,
	env: { ...process.env, CARGO_TARGET_DIR: target },
});
process.stdout.write(run.stdout ?? "");
if (run.error || run.signal) {
	console.error(`test-gpui-base-patch: cargo did not finish: ${run.error?.message ?? `stopped by ${run.signal}`}`);
	process.exit(1);
}
// A filter that matches no test passes with none run, so the patch's tests must have run.
if (run.status === 0 && !/test result: ok\. [1-9]\d* passed/.test(run.stdout)) {
	console.error("test-gpui-base-patch: no test of the patch ran; the `text::` filter matches none.");
	process.exit(1);
}
process.exit(run.status ?? 1);
