/**
 * test-gpui-base-patch.mjs: run the tests of the godspeed patch to GPUI Kit's base crate in
 * `vendor/gpui-base`, with GPUI Kit's own tests of the text view and the indent keys it changes.
 *
 *   node scripts/test-gpui-base-patch.mjs
 *
 * Cargo tests a crate outside the workspace only when it has no test-only dependencies, and
 * gpui-base has some. So the tests run in a copy of it that is a workspace of its own, in
 * `target/gpui-base-test`: with the workspace's `Cargo.lock` and target folder, so it builds against
 * the crates the app builds, the vendored gpui included, and without the test-only dependencies
 * that only GPUI Kit's benchmarks and outside tests use. Only changed files are rewritten so Cargo
 * preserves build mtimes across runs. A GPUI Kit test reads the README four folders above its file,
 * which the copy gets as a placeholder.
 *
 * `npm run rust:check` runs it, inside its heavy job.
 */
import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import path from "node:path";

const root = path.resolve(import.meta.dirname, "..");
const target = path.join(root, "target");
const place = path.join(target, "gpui-base-test");
const copy = path.join(place, "vendor", "gpui-base");
/** The test-only dependencies of GPUI Kit's benchmarks and its tests outside `src`. */
const LEFT_OUT = new Set([
	"[dev-dependencies.criterion]",
	"[dev-dependencies.gpui-fast]",
	"[dev-dependencies.gpui-fast-platform]",
	"[dev-dependencies.reqwest_client]",
	"[[bench]]",
	"[[test]]",
]);
const STRIP_BENCH_SUPPORT = new Set(["[dev-dependencies.gpui]", "[dev-dependencies.gpui_platform]"]);

/** Writes `dest` only when it is missing or its bytes differ, preserving mtime otherwise. */
function writeIfChanged(dest, bytes) {
	if (existsSync(dest) && readFileSync(dest).equals(bytes)) return;
	mkdirSync(path.dirname(dest), { recursive: true });
	writeFileSync(dest, bytes);
}

/** Syncs `srcDir` into `dstDir`, skipping unchanged files and removing stale entries. */
function syncDir(srcDir, dstDir, skipNames = new Set()) {
	mkdirSync(dstDir, { recursive: true });
	const srcEntries = new Map(readdirSync(srcDir, { withFileTypes: true }).map((entry) => [entry.name, entry]));
	for (const entry of readdirSync(dstDir, { withFileTypes: true })) {
		if (skipNames.has(entry.name)) continue;
		if (!srcEntries.has(entry.name)) rmSync(path.join(dstDir, entry.name), { recursive: true, force: true });
	}
	for (const [name, entry] of srcEntries) {
		if (skipNames.has(name)) continue;
		const srcPath = path.join(srcDir, name);
		const dstPath = path.join(dstDir, name);
		if (entry.isDirectory()) syncDir(srcPath, dstPath);
		else if (entry.isFile()) writeIfChanged(dstPath, readFileSync(srcPath));
	}
}

syncDir(path.join(root, "vendor", "gpui-base"), copy, new Set(["Cargo.toml", "Cargo.lock"]));
writeIfChanged(path.join(copy, "Cargo.lock"), readFileSync(path.join(root, "Cargo.lock")));
writeIfChanged(path.join(place, "README.md"), Buffer.from("A placeholder a GPUI Kit test reads.\n"));

/** Only profile sections for crates the standalone `gpui-base-test` workspace actually builds. */
const DEV_PROFILE_PACKAGES = new Set([
	"*",
	"gpui-pre",
	"gpui-pre-platform",
	"gpui-pre-apple",
	"gpui-pre-macos",
	"gpui-pre-sum-tree",
	"gpui-pre-scheduler",
	"gpui-base",
	"taffy",
	"resvg",
	"usvg",
	"tiny-skia",
	"tiny-skia-path",
	"rustybuzz",
	"ttf-parser",
	"image",
	"png",
	"gif",
	"weezl",
	"fdeflate",
	"flate2",
	"miniz_oxide",
	"crc32fast",
	"zune-jpeg",
]);

const devProfiles = readFileSync(path.join(root, "Cargo.toml"), "utf-8")
	.split(/^(?=\[)/m)
	.filter((section) => {
		const header = section.split("\n")[0].trim();
		if (header === "[profile.dev]") return true;
		const match = /^\[profile\.dev\.package\.(.+)\]$/.exec(header);
		return match !== null && DEV_PROFILE_PACKAGES.has(match[1].replace(/^"|"$/g, ""));
	})
	.join("");

const manifest = readFileSync(path.join(root, "vendor", "gpui-base", "Cargo.toml"), "utf-8")
	.split(/^(?=\[)/m)
	.filter((section) => !LEFT_OUT.has(section.split("\n")[0].trim()))
	.map((section) => {
		const header = section.split("\n")[0].trim();
		if (!STRIP_BENCH_SUPPORT.has(header)) return section;
		return section.replace(/^\s*"bench-support",?\r?\n/m, "");
	})
	.join("");
const vendored = (name) => JSON.stringify(path.join(root, "vendor", name));
writeIfChanged(
	path.join(copy, "Cargo.toml"),
	Buffer.from(
		`${manifest}\n[workspace]\n\n[patch.crates-io]\ngpui-pre = { path = ${vendored("gpui-pre")} }\ngpui-pre-scheduler = { path = ${vendored("gpui-pre-scheduler")} }\n\n${devProfiles}`,
	),
);

/** Each names the module its tests are in, or how the names of its tests begin. */
const FILTERS = [
	"text::",
	"text_boundary::",
	"text_selection::tests::a_drag_takes_a_sign_of_several_characters_whole",
	"text_selection::tests::a_drag_along_a_wrapped_row_takes_exactly_that_row",
	"text_selection::tests::a_double_click_takes_the_first_word_of_a_wrapped_row",
	"text_selection::tests::a_text_with_no_order_stands_where_it_is_painted",
	"text_selection::tests::end_bounds_are_those_of_the_texts_that_hold_an_end",
	"selectable_text::tests::a_wrapped_row_is_lit_from_its_first_letter",
	"input::indent::",
	"input::state::tests::godspeed::",
	"input::element::tests::right_to_left",
	"input::display_map::text_wrapper::tests::right_to_left::",
];
const run = spawnSync("cargo", ["test", "--manifest-path", path.join(copy, "Cargo.toml"), "--features", "test-support", "--lib", "--", ...FILTERS], {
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
// A filter that matches no test passes with none run, so each must have a passed test of its own.
const unmatched = FILTERS.filter((filter) => !new RegExp(`^test ${filter}.* ok$`, "m").test(run.stdout));
if (run.status === 0 && unmatched.length > 0) {
	console.error(`test-gpui-base-patch: no test passed for ${unmatched.join(", ")}`);
	process.exit(1);
}
process.exit(run.status ?? 1);
