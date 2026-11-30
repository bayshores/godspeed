/**
 * gpui-smoke.mjs — smoke-test a packaged GPUI app (`godspeed.app`, `godspeed.exe`, or Linux
 * binary) using `--self-test` against a completely throwaway `LH_DATA_DIR`, `HOME`, and `TMPDIR`.
 *
 * Usage:
 *   node scripts/gpui-smoke.mjs <path-to-godspeed.app-or-binary>
 *
 * Verifies bundled runtime resources exist inside the package, runs `--self-test` with the
 * stand-in helper (`scripts/layout-helper.mjs`) so zero network/user data is touched, ensures
 * exit 0 within 60 seconds, terminates any stray child process group, and deletes the temp dir.
 */
import { execFileSync, spawn } from "node:child_process";
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";
import { pathToFileURL } from "node:url";
import { APP_NAME, REPO_ROOT } from "./gpui-package-common.mjs";

const TIMEOUT_MS = 60_000;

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

	const probePlugin = path.join(REPO_ROOT, "tests", "fixtures", "plugins", "probe");
	if (fs.existsSync(probePlugin)) {
		fs.cpSync(probePlugin, path.join(dataDir, "plugins", "probe"), { recursive: true });
	}

	const layoutHelper = path.join(REPO_ROOT, "scripts", "layout-helper.mjs");
	const env = {
		...process.env,
		HOME: homeDir,
		USERPROFILE: homeDir,
		TMPDIR: tmpDir,
		TEMP: tmpDir,
		TMP: tmpDir,
		LH_DATA_DIR: dataDir,
		LH_CLAUDE_HELPER: layoutHelper,
	};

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
		if (exitCode !== 0) {
			throw new Error(`--self-test exited with code ${exitCode}`);
		}
		if (!stderr.includes("self-test: pass:")) {
			throw new Error("--self-test exited 0 without reporting any passing checks");
		}
		console.log(`[gpui-smoke] PASS: ${binary} passed --self-test with bundled resources at ${resourcesDir}`);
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
