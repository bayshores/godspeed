/**
 * gpui-smoke.mjs — smoke-test a packaged GPUI app (`godspeed.app`, `godspeed.exe`, or Linux
 * binary) using `--self-test` against a completely throwaway `LH_DATA_DIR`, `HOME`, and `TMPDIR`.
 *
 * Usage:
 *   node scripts/gpui-smoke.mjs <path-to-godspeed.app-or-binary>
 *
 * Verifies bundled runtime resources exist inside the package, runs `--self-test`, and passes when
 * every check but the lesson ones passed within 60 seconds. A release build never loads the
 * stand-in teacher (`LH_CLAUDE_HELPER`) and the script hides any real agent, so a package plays no
 * lesson; a debug build's `--self-test` with that variable runs those checks. Terminates any stray
 * child process group and deletes the temp dir.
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
 * Why a package's self-test run fails the smoke test, or null when it passes: every check passed
 * and the run exited 0, or only lesson checks failed and it exited 1 for them. Any other exit,
 * such as a crash's, fails.
 */
export function smokeVerdict(stderr, exitCode) {
	const failed = stderr.split("\n").filter((line) => line.startsWith("self-test: FAIL: "));
	const lesson = (line) => LESSON_CHECKS.some((check) => line.startsWith(`self-test: FAIL: ${check}:`));
	const others = failed.filter((line) => !lesson(line));
	if (others.length > 0) return `--self-test failed ${others.length} check(s) a package can run:\n${others.join("\n")}`;
	if (!stderr.includes("self-test: pass:")) return `--self-test exited with code ${exitCode} without reporting any passing checks`;
	if (exitCode !== (failed.length > 0 ? 1 : 0)) return `--self-test exited with code ${exitCode}`;
	return null;
}

/** A PATH with only the system's own folders, so the app finds no `claude` or `codex` to run. */
function systemPath() {
	if (process.platform !== "win32") return "/usr/bin:/bin:/usr/sbin:/sbin";
	const root = process.env.SystemRoot ?? "C:\\Windows";
	return `${root}\\System32;${root}`;
}

/** Resolves a `.app` bundle or direct executable path to `{ binary, resourcesDir }`. */
export function resolveSmokeTarget(inputPath) {
	const resolved = path.resolve(inputPath);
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

async function runSmoke(targetArg) {
	if (!targetArg) {
		throw new Error("usage: node scripts/gpui-smoke.mjs <path-to-godspeed.app-or-binary>");
	}
	const { binary, resourcesDir } = resolveSmokeTarget(targetArg);
	const expectedModel = path.join(resourcesDir, "models");
	const expectedHelper = path.join(resourcesDir, "agent", "claude-helper.mjs");
	if (!fs.existsSync(expectedModel)) throw new Error(`bundled models missing at ${expectedModel}`);
	if (!fs.existsSync(expectedHelper)) throw new Error(`bundled claude-helper.mjs missing at ${expectedHelper}`);

	const scratch = fs.mkdtempSync(path.join(os.tmpdir(), "godspeed-gpui-smoke-"));
	const homeDir = path.join(scratch, "home");
	const dataDir = path.join(scratch, "data");
	const tmpDir = path.join(scratch, "tmp");
	fs.mkdirSync(homeDir, { recursive: true });
	fs.mkdirSync(dataDir, { recursive: true });
	fs.mkdirSync(tmpDir, { recursive: true });

	// No agent on the PATH: a release build ignores the stand-in teacher, and a lesson must not
	// reach the account's own.
	const inherited = Object.fromEntries(Object.entries(process.env).filter(([key]) => key.toLowerCase() !== "path"));
	const env = {
		...inherited,
		PATH: systemPath(),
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
		const why = smokeVerdict(stderr, exitCode);
		if (why) throw new Error(why);
		console.log(`[gpui-smoke] PASS: ${binary} passed every check a package can run, with bundled resources at ${resourcesDir}`);
		console.log(`[gpui-smoke] Not run here: ${LESSON_CHECKS.length} lesson checks. A release build never loads the stand-in teacher; run a debug build's --self-test with LH_CLAUDE_HELPER=scripts/layout-helper.mjs for those.`);
	} finally {
		stopTree(child);
		fs.rmSync(scratch, { recursive: true, force: true });
	}
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
	runSmoke(process.argv[2]).catch((err) => {
		console.error(`[gpui-smoke] FAIL: ${err.message}`);
		process.exit(1);
	});
}
