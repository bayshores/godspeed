/**
 * gpui-package-win.mjs — standalone Windows NSIS packager for `godspeed-app`.
 *
 * Stages `godspeed.exe`, `models/`, `agent/claude-helper.exe`, `pdfium.dll`, and `icon.ico` in
 * `<work>`, downloads Microsoft's WebView2 bootstrapper for machines without WebView2, generates
 * the NSIS script (`renderNsisScript`: the Tauri app's folder, uninstall entry and shortcuts),
 * invokes `makensis`, optionally runs `signtool` when `WINDOWS_SIGN_CERT` is set, and writes the
 * minisign `.sig` for `godspeed-windows-x64-setup.exe` into `<out>`.
 *
 * Usage:
 *   node scripts/gpui-package-win.mjs [--out <dir>] [--work <dir>] [--binary <path>] [--skip-sign] [--dry-run]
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

const HOOKS_NSH = path.join(REPO_ROOT, "crates", "app", "package", "nsis", "hooks.nsh");
const ICON_ICO = path.join(REPO_ROOT, "crates", "app", "package", "icons", "icon.ico");
const WEBVIEW2_BOOTSTRAPPER = "https://go.microsoft.com/fwlink/p/?LinkId=2124703";

/**
 * Downloads the WebView2 bootstrapper into `dir`. On Windows its Authenticode signature must be a
 * valid one from Microsoft, since the installer runs it.
 */
async function fetchWebView2Bootstrapper(dir) {
	const file = path.join(dir, "MicrosoftEdgeWebview2Setup.exe");
	const response = await fetch(WEBVIEW2_BOOTSTRAPPER);
	if (!response.ok) throw new Error(`WebView2 bootstrapper download failed: HTTP ${response.status}`);
	fs.writeFileSync(file, Buffer.from(await response.arrayBuffer()));
	if (process.platform === "win32") {
		const check = `$s = Get-AuthenticodeSignature -LiteralPath '${file.replaceAll("'", "''")}'; "$($s.Status)|$($s.SignerCertificate.Subject)"`;
		const answer = execFileSync("powershell", ["-NoProfile", "-Command", check], { encoding: "utf8" }).trim();
		if (!/^Valid\|.*O=Microsoft Corporation/.test(answer)) throw new Error(`the WebView2 bootstrapper's signature is not Microsoft's: ${answer}`);
	}
	return file;
}

async function main(argv) {
	const flags = parseCliFlags(argv);
	const version = readVersion();
	const names = gpuiAssetNames("windows", version);
	const setupName = names.files[0].name;
	const binary = resolveBinary(flags.binary, { platform: "windows" });

	fs.mkdirSync(flags.out, { recursive: true });
	fs.mkdirSync(flags.work, { recursive: true });
	const stageDir = path.join(flags.work, "stage-win");
	fs.rmSync(stageDir, { recursive: true, force: true });
	fs.mkdirSync(stageDir, { recursive: true });

	fs.copyFileSync(binary, path.join(stageDir, `${APP_NAME}.exe`));
	fs.copyFileSync(ICON_ICO, path.join(stageDir, "icon.ico"));
	await stageSharedResources(stageDir, {
		platform: "windows",
		pdfiumName: "pdfium.dll",
		requireNativeLibs: Boolean(process.env.CI),
		dryRun: flags.dryRun,
	});

	const outExe = path.join(flags.out, setupName);
	const nsiPath = path.join(flags.work, `${APP_NAME}.nsi`);
	const webView2Setup = flags.dryRun ? path.join(flags.work, "MicrosoftEdgeWebview2Setup.exe") : await fetchWebView2Bootstrapper(flags.work);
	const installed = fs.readdirSync(stageDir, { withFileTypes: true }).map((entry) => ({ name: entry.name, dir: entry.isDirectory() }));
	fs.writeFileSync(
		nsiPath,
		renderNsisScript({ version, stageDir, outExe, iconPath: path.join(stageDir, "icon.ico"), hooksPath: HOOKS_NSH, webView2Setup, installed }),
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
