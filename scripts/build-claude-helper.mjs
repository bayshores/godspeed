/**
 * build-claude-helper.mjs — bundle godspeed's Claude helper into one ESM file or a standalone
 * executable (Node Single Executable Application) so packaged installs need no system Node.js.
 *
 * crates/runtime/src/claude/claude-helper.mjs, with the Agent SDK and the MCP SDK it imports,
 * becomes one ESM bundle. The SDK's own Claude Code (its per-platform package) is not part of it:
 * the SDK looks that package up by a name it builds at run time, which a bundler cannot follow,
 * and only when no `claude` is given, while the helper always gives the learner's own.
 *
 * Run directly, it writes .stage/agent/claude-helper.mjs. The packaging scripts
 * (gpui-package-common.mjs) call `buildClaudeHelperBinary` to ship a standalone executable
 * (`agent/claude-helper` on macOS/Linux, `agent/claude-helper.exe` on Windows).
 */
import { execFileSync } from "node:child_process";
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";
import { pathToFileURL } from "node:url";
import * as esbuild from "esbuild";

const ROOT = path.resolve(import.meta.dirname, "..");
const SOURCE = path.join(ROOT, "crates", "runtime", "src", "claude", "claude-helper.mjs");
/** The oldest Node the Agent SDK runs on when running the standalone `.mjs` bundle. */
const NODE_TARGET = "node18";
/** Target for the Node 26 SEA standalone executable bundle. */
const SEA_TARGET = "node22";

/**
 * Executable file name of the packaged standalone Claude helper for `platform`.
 * @param {string} [platform]
 */
export function claudeHelperBinaryName(platform = process.platform) {
	return platform === "win32" || platform === "windows" ? "claude-helper.exe" : "claude-helper";
}

/** Writes the bundled ESM helper script to `outfile`. */
export async function buildClaudeHelper(outfile, { target = NODE_TARGET } = {}) {
	fs.mkdirSync(path.dirname(outfile), { recursive: true });
	await esbuild.build({
		entryPoints: [SOURCE],
		outfile,
		bundle: true,
		platform: "node",
		format: "esm",
		target,
		legalComments: "eof",
		logLevel: "warning",
	});
	const size = fs.statSync(outfile).size;
	console.log(`[build-claude-helper] wrote ${path.relative(ROOT, outfile)} (${Math.round(size / 1024)} KB)`);
}

/**
 * Bundles `claude-helper.mjs` into a standalone executable using Node's `--build-sea` ESM support,
 * so packaged godspeed installs run Claude Code without requiring Node.js on the learner's machine.
 */
export async function buildClaudeHelperBinary(outfile) {
	const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "godspeed-claude-sea-"));
	try {
		const bundlePath = path.join(tmpDir, "claude-helper.mjs");
		await buildClaudeHelper(bundlePath, { target: SEA_TARGET });
		const resolvedOut = path.resolve(outfile);
		fs.mkdirSync(path.dirname(resolvedOut), { recursive: true });
		const seaConfig = path.join(tmpDir, "sea-config.json");
		fs.writeFileSync(
			seaConfig,
			JSON.stringify(
				{
					main: bundlePath,
					mainFormat: "module",
					output: resolvedOut,
					disableExperimentalSEAWarning: true,
					useCodeCache: false,
				},
				null,
				2,
			),
		);
		execFileSync(process.execPath, ["--build-sea", seaConfig], { stdio: "inherit" });
		if (process.platform === "darwin") {
			execFileSync("codesign", ["--force", "--sign", "-", resolvedOut], { stdio: "inherit" });
		}
		if (process.platform !== "win32") {
			fs.chmodSync(resolvedOut, 0o755);
		}
		const sizeMb = (fs.statSync(resolvedOut).size / (1024 * 1024)).toFixed(1);
		console.log(`[build-claude-helper] wrote standalone binary ${path.relative(ROOT, resolvedOut)} (${sizeMb} MB)`);
	} finally {
		fs.rmSync(tmpDir, { recursive: true, force: true });
	}
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) {
	await buildClaudeHelper(path.join(ROOT, ".stage", "agent", "claude-helper.mjs"));
}
