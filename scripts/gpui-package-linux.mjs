/**
 * gpui-package-linux.mjs — standalone Linux AppImage + `.deb` packager for `godspeed-app` (zero
 * Tauri dependency).
 *
 * Stages an AppDir (`usr/bin/godspeed`, `usr/lib/godspeed/{models,agent/claude-helper.mjs,
 * libpdfium.so,libonnxruntime.so}`, `.desktop`, icon, `AppRun`), enforces the Ubuntu 22.04 symbol
 * floor (`GLIBC <= 2.35`, `GLIBCXX <= 3.4.30`), and builds `godspeed-linux-x64.AppImage` and
 * `godspeed-linux-x64.deb` (+ optional minisign `.sig` files).
 *
 * Usage:
 *   node scripts/gpui-package-linux.mjs [--out <dir>] [--work <dir>] [--binary <path>] [--skip-sign]
 *     [--skip-appimage] [--skip-deb] [--skip-glibc-check] [--dry-run]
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
	renderDebControl,
	renderDesktopEntry,
	resolveBinary,
	signMinisign,
	stageSharedResources,
} from "./gpui-package-common.mjs";

const ICON_PNG = path.join(REPO_ROOT, "crates", "shell", "icons", "icon.png");

export const MAX_GLIBC = "2.35";
export const MAX_GLIBCXX = "3.4.30";

/** Compares two dotted numeric version strings (`"2.35"` vs `"2.38"`). */
function compareNumericVersion(a, b) {
	const left = a.split(".").map(Number);
	const right = b.split(".").map(Number);
	const len = Math.max(left.length, right.length);
	for (let i = 0; i < len; i += 1) {
		const diff = (left[i] ?? 0) - (right[i] ?? 0);
		if (diff !== 0) return diff;
	}
	return 0;
}

/**
 * Checks `objdump -T` output against the Ubuntu 22.04 / Debian 12 symbol limits (`GLIBC <= 2.35`,
 * `GLIBCXX <= 3.4.30`). Returns `{ ok, newestGlibc, newestGlibcxx, errors }`.
 */
export function checkGlibcVersions(objdumpOutput, label = "binary") {
	const newestFor = (prefix) => {
		const matches = [...objdumpOutput.matchAll(new RegExp(`\\b${prefix}_([0-9]+(?:\\.[0-9]+)*)`, "g"))].map((m) => m[1]);
		if (matches.length === 0) return null;
		return matches.sort(compareNumericVersion).at(-1);
	};
	const newestGlibc = newestFor("GLIBC");
	const newestGlibcxx = newestFor("GLIBCXX");
	const errors = [];
	if (newestGlibc && compareNumericVersion(newestGlibc, MAX_GLIBC) > 0) {
		errors.push(`${label} needs GLIBC ${newestGlibc}, above ${MAX_GLIBC}`);
	}
	if (newestGlibcxx && compareNumericVersion(newestGlibcxx, MAX_GLIBCXX) > 0) {
		errors.push(`${label} needs GLIBCXX ${newestGlibcxx}, above ${MAX_GLIBCXX}`);
	}
	return { ok: errors.length === 0, newestGlibc, newestGlibcxx, errors };
}

function directorySizeKb(dir) {
	let bytes = 0;
	for (const entry of fs.readdirSync(dir, { recursive: true, withFileTypes: true })) {
		if (entry.isFile()) {
			bytes += fs.statSync(path.join(entry.parentPath, entry.name)).size;
		}
	}
	return Math.ceil(bytes / 1024);
}

function verifyBinarySymbols(files) {
	for (const file of files) {
		if (!fs.existsSync(file)) continue;
		const out = execFileSync("objdump", ["-T", file], { encoding: "utf8" });
		const checked = checkGlibcVersions(out, file);
		console.log(`[gpui-package-linux] ${path.basename(file)}: GLIBC=${checked.newestGlibc ?? "none"} GLIBCXX=${checked.newestGlibcxx ?? "none"}`);
		if (!checked.ok) throw new Error(checked.errors.join("; "));
	}
}

async function main(argv) {
	const flags = parseCliFlags(argv);
	const version = readVersion();
	const names = gpuiAssetNames("linux", version);
	const appImageName = names.files.find((f) => f.name.endsWith(".AppImage"))?.name;
	const debName = names.files.find((f) => f.name.endsWith(".deb"))?.name;
	const binary = resolveBinary(flags.binary, { platform: "linux", arch: "x64" });

	fs.mkdirSync(flags.out, { recursive: true });
	fs.mkdirSync(flags.work, { recursive: true });
	const appDir = path.join(flags.work, `${APP_NAME}.AppDir`);
	const usrBin = path.join(appDir, "usr", "bin");
	const usrLib = path.join(appDir, "usr", "lib", APP_NAME);
	fs.rmSync(appDir, { recursive: true, force: true });
	fs.mkdirSync(usrBin, { recursive: true });
	fs.mkdirSync(usrLib, { recursive: true });

	const installedBin = path.join(usrBin, APP_NAME);
	fs.copyFileSync(binary, installedBin);
	fs.chmodSync(installedBin, 0o755);

	await stageSharedResources(usrLib, {
		pdfiumName: "libpdfium.so",
		onnxName: "libonnxruntime.so",
		requireNativeLibs: Boolean(process.env.CI),
	});

	const desktopText = renderDesktopEntry({ version });
	fs.writeFileSync(path.join(appDir, `${APP_NAME}.desktop`), desktopText);
	fs.copyFileSync(ICON_PNG, path.join(appDir, `${APP_NAME}.png`));
	const appRun = path.join(appDir, "AppRun");
	fs.writeFileSync(appRun, `#!/bin/sh\nHERE="$(dirname "$(readlink -f "$0")")"\nexport APPDIR="$HERE"\nexec "$HERE/usr/bin/${APP_NAME}" "$@"\n`);
	fs.chmodSync(appRun, 0o755);

	if (!flags.skipGlibcCheck && !flags.dryRun) {
		verifyBinarySymbols([installedBin, path.join(usrLib, "libpdfium.so"), path.join(usrLib, "libonnxruntime.so")]);
	}

	if (!flags.skipAppImage && !flags.dryRun && appImageName) {
		const outAppImage = path.join(flags.out, appImageName);
		fs.rmSync(outAppImage, { force: true });
		execFileSync("appimagetool", [appDir, outAppImage], {
			stdio: "inherit",
			env: { ...process.env, APPIMAGE_EXTRACT_AND_RUN: "1", ARCH: "x86_64" },
		});
		if (!flags.skipSign) signMinisign(outAppImage, version);
		console.log(`[gpui-package-linux] wrote ${outAppImage}`);
	}

	if (!flags.skipDeb && !flags.dryRun && debName) {
		const debRoot = path.join(flags.work, "deb-stage");
		fs.rmSync(debRoot, { recursive: true, force: true });
		fs.mkdirSync(path.join(debRoot, "DEBIAN"), { recursive: true });
		fs.mkdirSync(path.join(debRoot, "usr", "share", "applications"), { recursive: true });
		fs.mkdirSync(path.join(debRoot, "usr", "share", "icons", "hicolor", "256x256", "apps"), { recursive: true });
		fs.cpSync(path.join(appDir, "usr"), path.join(debRoot, "usr"), { recursive: true });
		fs.writeFileSync(path.join(debRoot, "usr", "share", "applications", `${APP_NAME}.desktop`), desktopText);
		fs.copyFileSync(ICON_PNG, path.join(debRoot, "usr", "share", "icons", "hicolor", "256x256", "apps", `${APP_NAME}.png`));
		const control = renderDebControl({ version, installedSizeKb: directorySizeKb(path.join(debRoot, "usr")) });
		fs.writeFileSync(path.join(debRoot, "DEBIAN", "control"), control);
		const outDeb = path.join(flags.out, debName);
		fs.rmSync(outDeb, { force: true });
		execFileSync("dpkg-deb", ["--build", "--root-owner-group", debRoot, outDeb], { stdio: "inherit" });
		fs.rmSync(debRoot, { recursive: true, force: true });
		if (!flags.skipSign) signMinisign(outDeb, version);
		console.log(`[gpui-package-linux] wrote ${outDeb}`);
	}

	console.log(`[gpui-package-linux] ready: ${appDir}`);
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
	main(process.argv.slice(2)).catch((err) => {
		console.error(`[gpui-package-linux] ${err.message}`);
		process.exit(1);
	});
}
