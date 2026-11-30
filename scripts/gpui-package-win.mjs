/**
 * gpui-package-win.mjs — standalone Windows NSIS packager for `godspeed-app` (zero Tauri dependency).
 *
 * Stages `godspeed.exe`, `models/`, `agent/claude-helper.mjs`, `pdfium.dll`, and `icon.ico`,
 * generates an NSIS script reusing `crates/shell/nsis/hooks.nsh` (with `/P`, `/UPDATE`, `/R`),
 * invokes `makensis`, optionally runs `signtool` when `WINDOWS_SIGN_CERT` is set, and optionally
 * writes the minisign `.sig` for `godspeed-windows-x64-setup.exe`.
 *
 * Usage:
 *   node scripts/gpui-package-win.mjs [--out <dir>] [--binary <path>] [--skip-sign] [--dry-run]
 */
import { execFileSync } from "node:child_process";
import * as fs from "node:fs";
import * as path from "node:path";
import { pathToFileURL } from "node:url";
import {
	APP_NAME,
	REPO_ROOT,
	gpuiAssetNames,
	parseCliFlags,
	readVersion,
	renderNsisScript,
	resolveBinary,
	signMinisign,
	stageSharedResources,
} from "./gpui-package-common.mjs";

const HOOKS_NSH = path.join(REPO_ROOT, "crates", "shell", "nsis", "hooks.nsh");
const ICON_ICO = path.join(REPO_ROOT, "crates", "shell", "icons", "icon.ico");

async function main(argv) {
	const flags = parseCliFlags(argv);
	const version = readVersion();
	const names = gpuiAssetNames("windows", version);
	const setupName = names.files[0].name;
	const binary = resolveBinary(flags.binary, { platform: "windows", arch: "x64" });

	fs.mkdirSync(flags.out, { recursive: true });
	const stageDir = path.join(flags.out, "stage-win");
	fs.rmSync(stageDir, { recursive: true, force: true });
	fs.mkdirSync(stageDir, { recursive: true });

	fs.copyFileSync(binary, path.join(stageDir, `${APP_NAME}.exe`));
	fs.copyFileSync(ICON_ICO, path.join(stageDir, "icon.ico"));
	await stageSharedResources(stageDir, {
		pdfiumName: "pdfium.dll",
		requireNativeLibs: Boolean(process.env.CI),
	});

	const outExe = path.join(flags.out, setupName);
	const nsiPath = path.join(flags.out, `${APP_NAME}.nsi`);
	fs.writeFileSync(
		nsiPath,
		renderNsisScript({ version, stageDir, outExe, iconPath: path.join(stageDir, "icon.ico"), hooksPath: HOOKS_NSH }),
	);
	console.log(`[gpui-package-win] wrote ${nsiPath}`);
	if (flags.dryRun) return;

	execFileSync("makensis", [nsiPath], { stdio: "inherit" });
	if (!flags.skipSign && process.env.WINDOWS_SIGN_CERT) {
		const args = ["sign", "/f", process.env.WINDOWS_SIGN_CERT, "/fd", "SHA256", "/tr", "http://timestamp.digicert.com", "/td", "SHA256"];
		if (process.env.WINDOWS_SIGN_PASSWORD) args.push("/p", process.env.WINDOWS_SIGN_PASSWORD);
		args.push(outExe);
		execFileSync("signtool", args, { stdio: "inherit" });
	}
	if (!flags.skipSign) {
		signMinisign(outExe, version);
	}
	console.log(`[gpui-package-win] ready: ${outExe}`);
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
	main(process.argv.slice(2)).catch((err) => {
		console.error(`[gpui-package-win] ${err.message}`);
		process.exit(1);
	});
}
