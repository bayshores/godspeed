/**
 * gpui-smoke.mjs — smoke-test a packaged GPUI app (`godspeed.app`, `godspeed.exe`, or Linux
 * binary) using `--self-test` against a completely throwaway `LH_DATA_DIR`, `HOME`, and `TMPDIR`.
 *
 * Usage:
 *   node scripts/gpui-smoke.mjs <path-to-godspeed.app-or-binary>
 *
 * Verifies bundled runtime resources exist inside the package, runs `--self-test`, and passes when
 * every check but the lesson ones passed within 60 seconds. A self-test plays a lesson only on the
 * stand-in teacher, which a release build never loads, so it reaches no agent; a debug build's
 * `--self-test` with `LH_CLAUDE_HELPER` set runs those checks. Terminates any stray child process group and deletes the
 * temp dir.
 */
import { execFileSync, spawn } from "node:child_process";
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";
import { pathToFileURL } from "node:url";
import { APP_NAME, REPO_ROOT } from "./gpui-package-common.mjs";

const TIMEOUT_MS = 60_000;

/** The self-test's checks that play a lesson, which need the stand-in teacher. */
export const LESSON_CHECKS = ["the hidden window lays out the lesson text", "the lesson opens its More menu, stats card, and picks a choice"];

/**
 * KNOWN ON LINUX: plugin and demo pages cannot open there until they get their own GTK window
 * (wry cannot draw inside gpui's Linux window). The fix deletes this list.
 */
export const KNOWN_ON_LINUX = ["a hidden browser window shows the lesson's plugin", "a hidden browser window shows the lesson's demo"];

/**
 * The one failure a run without windows may end with. GitHub's Windows runners run jobs as a
 * service, whose window station shows no windows, so gpui starts headless and the self-test stops
 * at its first window. Only a run told so (`noWindows`) excuses it; the Windows PC run of
 * docs/desktop-release.md checks the windows by hand.
 */
export const HEADLESS_STOP = "self-test: FAIL: the hidden window opens: cannot open the window: cannot open windows while headless";

/**
 * Why a self-test run fails, or null when it passes: every check passed and the run exited 0, or
 * only `allowed` checks (and the checks known to fail on `platform`) failed and it exited 1 for
 * them. Any other exit, such as a crash's, fails.
 * @param {string} stderr
 * @param {number} exitCode
 * @param {{ allowed?: string[], platform?: string, noWindows?: boolean }} [options]
 */
export function selfTestVerdict(stderr, exitCode, { allowed = [], platform = process.platform, noWindows = false } = {}) {
	const failed = stderr.split("\n").filter((line) => line.startsWith("self-test: FAIL: "));
	if (noWindows && exitCode === 1 && failed.length === 1 && failed[0].trim() === HEADLESS_STOP) return null;
	const excused = [...allowed, ...(platform === "linux" ? KNOWN_ON_LINUX : [])];
	const others = failed.filter((line) => !excused.some((check) => line.startsWith(`self-test: FAIL: ${check}:`)));
	if (others.length > 0) return `--self-test failed ${others.length} check(s):\n${others.join("\n")}`;
	if (!stderr.includes("self-test: pass:")) return `--self-test exited with code ${exitCode} without reporting any passing checks`;
	if (exitCode !== (failed.length > 0 ? 1 : 0)) return `--self-test exited with code ${exitCode}`;
	return null;
}

/**
 * Resolves a `.app` bundle or direct executable path to `{ binary, resourcesDir }`. An AppImage
 * holds its resources inside, so it has no `resourcesDir` to check from outside.
 */
export function resolveSmokeTarget(inputPath) {
	const resolved = path.resolve(inputPath);
	if (resolved.endsWith(".AppImage")) {
		if (!fs.existsSync(resolved)) throw new Error(`packaged target not found: ${resolved}`);
		return { binary: resolved, resourcesDir: null };
	}
	if (resolved.endsWith(".app") && fs.existsSync(path.join(resolved, "Contents", "MacOS", APP_NAME))) {
		return {
			binary: path.join(resolved, "Contents", "MacOS", APP_NAME),
			resourcesDir: path.join(resolved, "Contents", "Resources"),
		};
	}
	if (!fs.existsSync(resolved)) {
		throw new Error(`packaged target not found: ${resolved}`);
	}
	const dir = path.dirname(resolved);
	const resourcesDir = path.basename(dir) === "bin" ? path.join(path.dirname(dir), "lib", APP_NAME) : dir;
	return { binary: resolved, resourcesDir };
}

function stopTree(child) {
	if (child.exitCode !== null) return;
	if (process.platform === "win32") {
		try {
			execFileSync("taskkill", ["/pid", String(child.pid), "/T", "/F"], { stdio: "ignore" });
		} catch {
			// Process already exited.
		}
	} else if (child.pid !== undefined) {
		try {
			process.kill(-child.pid, "SIGKILL");
		} catch {
			// Process group already exited.
		}
	}
}

async function runSmoke(targetArg, noWindows) {
	if (!targetArg) {
		throw new Error("usage: node scripts/gpui-smoke.mjs <path-to-godspeed.app-or-binary> [--no-windows]");
	}
	const { binary, resourcesDir } = resolveSmokeTarget(targetArg);
	if (resourcesDir) {
		const expectedModel = path.join(resourcesDir, "models");
		const expectedHelper = path.join(resourcesDir, "agent", "claude-helper.mjs");
		if (!fs.existsSync(expectedModel)) throw new Error(`bundled models missing at ${expectedModel}`);
		if (!fs.existsSync(expectedHelper)) throw new Error(`bundled claude-helper.mjs missing at ${expectedHelper}`);
	}

	const scratch = fs.mkdtempSync(path.join(os.tmpdir(), "godspeed-gpui-smoke-"));
	const homeDir = path.join(scratch, "home");
	const dataDir = path.join(scratch, "data");
	const tmpDir = path.join(scratch, "tmp");
	fs.mkdirSync(homeDir, { recursive: true });
	fs.mkdirSync(dataDir, { recursive: true });
	fs.mkdirSync(tmpDir, { recursive: true });

	const env = {
		...process.env,
		HOME: homeDir,
		USERPROFILE: homeDir,
		TMPDIR: tmpDir,
		TEMP: tmpDir,
		TMP: tmpDir,
		LH_DATA_DIR: dataDir,
	};
	// The plugin and demo checks open the probe plugin's page.
	fs.cpSync(path.join(REPO_ROOT, "tests", "fixtures", "plugins", "probe"), path.join(dataDir, "plugins", "probe"), { recursive: true });

	const windows = process.platform === "win32";
	const child = spawn(binary, ["--self-test"], {
		cwd: tmpDir,
		env,
		stdio: ["ignore", "pipe", "pipe"],
		detached: !windows,
	});

	let stderr = "";
	child.stdout.on("data", (chunk) => process.stdout.write(chunk));
	child.stderr.on("data", (chunk) => {
		process.stderr.write(chunk);
		stderr += chunk.toString("utf8");
	});

	try {
		const exitCode = await new Promise((resolve, reject) => {
			const timer = setTimeout(() => {
				stopTree(child);
				reject(new Error(`--self-test timed out after ${TIMEOUT_MS / 1000}s`));
			}, TIMEOUT_MS);
			child.on("error", (err) => {
				clearTimeout(timer);
				reject(err);
			});
			child.on("exit", (code, signal) => {
				clearTimeout(timer);
				if (signal) reject(new Error(`--self-test killed by signal ${signal}`));
				else resolve(code ?? 1);
			});
		});
		const why = selfTestVerdict(stderr, exitCode, { allowed: LESSON_CHECKS, noWindows });
		if (why) throw new Error(why);
		console.log(`[gpui-smoke] PASS: ${binary} passed every check a package can run, with bundled resources at ${resourcesDir ?? "the paths inside the AppImage"}`);
		console.log(`[gpui-smoke] Not run here: ${LESSON_CHECKS.length} lesson checks. A release build never loads the stand-in teacher; run a debug build's --self-test with LH_CLAUDE_HELPER=scripts/layout-helper.mjs for those.`);
	} finally {
		stopTree(child);
		fs.rmSync(scratch, { recursive: true, force: true });
	}
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
	runSmoke(process.argv[2], process.argv[3] === "--no-windows").catch((err) => {
		console.error(`[gpui-smoke] FAIL: ${err.message}`);
		process.exit(1);
	});
}
