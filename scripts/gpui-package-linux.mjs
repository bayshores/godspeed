/**
 * gpui-package-linux.mjs — standalone Linux AppImage + `.deb` packager for `godspeed-app`.
 *
 * Stages `usr/bin/godspeed` and `usr/lib/godspeed/{models,agent/claude-helper,libpdfium.so,
 * libonnxruntime.so}`, enforces the Ubuntu 22.04 symbol floor (`GLIBC <= 2.35`,
 * `GLIBCXX <= 3.4.30`), and builds `godspeed-linux-x64.deb` (which names its libraries in Depends)
 * and `godspeed-linux-x64.AppImage` (+ optional minisign `.sig` files).
 *
 * The AppImage carries WebKitGTK, GTK and their libraries, built the way the Tauri app's was (the
 * same linuxdeploy, gtk plugin and AppRun), so it starts on a 22.04 without WebKitGTK 4.1.
 *
 * Usage:
 *   node scripts/gpui-package-linux.mjs [--out <dir>] [--work <dir>] [--binary <path>] [--skip-sign]
 *     [--skip-appimage] [--skip-deb] [--skip-glibc-check] [--dry-run]
 */
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import * as fs from "node:fs";
import * as path from "node:path";
import { pathToFileURL } from "node:url";
import { claudeHelperBinaryName } from "./build-claude-helper.mjs";
import {
	APP_NAME,
	REPO_ROOT,
	TOOL_OUTPUT_BYTES,
	gpuiAssetNames,
	parseCliFlags,
	readVersion,
	renderDebControl,
	renderDesktopEntry,
	resolveBinary,
	signMinisign,
	stageSharedResources,
} from "./gpui-package-common.mjs";

const ICON_PNG = path.join(REPO_ROOT, "crates", "app", "package", "icons", "icon.png");

/** The tools the Tauri bundler (2.10.4) built its AppImage with, pinned by hash. */
export const APPIMAGE_TOOLS = {
	linuxdeploy: {
		url: "https://github.com/tauri-apps/binary-releases/releases/download/linuxdeploy-07333c6/linuxdeploy-x86_64.AppImage",
		sha256: "36a2d7e274d12e1050d0e9ecfe11d339ed54720b2bec464c286d53f8b07f5c62",
	},
	appRun: {
		url: "https://github.com/tauri-apps/binary-releases/releases/download/apprun-old/AppRun-x86_64",
		sha256: "f30140a43a0a59e46db21bdefdf749b9e9f2c6946e92afabbacf98b8ae73fb4f",
	},
	gtkPlugin: {
		url: "https://raw.githubusercontent.com/tauri-apps/tauri/tauri-bundler-v2.10.4/crates/tauri-bundler/src/bundle/linux/appimage/linuxdeploy-plugin-gtk.sh",
		sha256: "ef6b9a980417243bc62e0241b51dc49876032afd1bab9b4762389f961b406d9b",
	},
};

/** WebKitGTK starts these helpers by path; the gtk plugin rewrites that path to one inside the AppImage. */
const WEBKIT_HELPERS = ["WebKitNetworkProcess", "WebKitWebProcess", "injected-bundle/libwebkit2gtkinjectedbundle.so"];
const WEBKIT_DIR = "/usr/lib/x86_64-linux-gnu/webkit2gtk-4.1";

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

/**
 * Throws when one of `files` needs a newer GLIBC or GLIBCXX than Ubuntu 22.04 has.
 * @param {string[]} files
 */
export function verifyBinarySymbols(files) {
	for (const file of files) {
		if (!fs.existsSync(file)) continue;
		const out = execFileSync("objdump", ["-T", file], { encoding: "utf8", maxBuffer: TOOL_OUTPUT_BYTES });
		const checked = checkGlibcVersions(out, file);
		console.log(`[gpui-package-linux] ${path.basename(file)}: GLIBC=${checked.newestGlibc ?? "none"} GLIBCXX=${checked.newestGlibcxx ?? "none"}`);
		if (!checked.ok) throw new Error(checked.errors.join("; "));
	}
}

/** Downloads `tool` to `file` unless a copy with the pinned hash is already there. */
async function fetchPinned(tool, file) {
	const hash = (bytes) => createHash("sha256").update(bytes).digest("hex");
	if (!fs.existsSync(file) || hash(fs.readFileSync(file)) !== tool.sha256) {
		const response = await fetch(tool.url);
		if (!response.ok) throw new Error(`${tool.url} download failed: HTTP ${response.status}`);
		const bytes = Buffer.from(await response.arrayBuffer());
		if (hash(bytes) !== tool.sha256) throw new Error(`${tool.url} does not match its pinned sha256`);
		fs.writeFileSync(file, bytes);
	}
	fs.chmodSync(file, 0o755);
}

/**
 * Turns the staged `appDir` into `outAppImage` with linuxdeploy and its gtk plugin, as the Tauri
 * bundler did: the WebKit helpers go in, the old AppRun (it changes into `usr`, where the plugin's
 * rewritten WebKit paths point), and linuxdeploy copies every library the files need.
 */
async function buildAppImage(appDir, outAppImage, toolsDir) {
	fs.mkdirSync(toolsDir, { recursive: true });
	const linuxdeploy = path.join(toolsDir, "linuxdeploy-x86_64.AppImage");
	const appRun = path.join(toolsDir, "AppRun-x86_64");
	await fetchPinned(APPIMAGE_TOOLS.linuxdeploy, linuxdeploy);
	await fetchPinned(APPIMAGE_TOOLS.appRun, appRun);
	await fetchPinned(APPIMAGE_TOOLS.gtkPlugin, path.join(toolsDir, "linuxdeploy-plugin-gtk.sh"));
	// A copy with the AppImage magic bytes blanked, as Tauri did, so it runs in a container without binfmt.
	const runnable = path.join(toolsDir, "linuxdeploy");
	fs.copyFileSync(linuxdeploy, runnable);
	const handle = fs.openSync(runnable, "r+");
	fs.writeSync(handle, Buffer.alloc(3), 0, 3, 8);
	fs.closeSync(handle);
	fs.chmodSync(runnable, 0o755);

	for (const helper of WEBKIT_HELPERS) {
		const source = path.join(WEBKIT_DIR, helper);
		if (!fs.existsSync(source)) throw new Error(`${source} is missing; install libwebkit2gtk-4.1-dev`);
		const target = path.join(appDir, source.slice(1));
		fs.mkdirSync(path.dirname(target), { recursive: true });
		fs.copyFileSync(source, target);
	}
	fs.copyFileSync(appRun, path.join(appDir, "AppRun"));
	fs.copyFileSync(ICON_PNG, path.join(appDir, `${APP_NAME}.png`));
	fs.symlinkSync(`${APP_NAME}.png`, path.join(appDir, ".DirIcon"));
	fs.symlinkSync(`usr/share/applications/${APP_NAME}.desktop`, path.join(appDir, `${APP_NAME}.desktop`));

	fs.rmSync(outAppImage, { force: true });
	execFileSync(runnable, ["--appimage-extract-and-run", "--verbosity", "1", "--appdir", appDir, "--plugin", "gtk", "--output", "appimage"], {
		stdio: "inherit",
		env: { ...process.env, OUTPUT: outAppImage, ARCH: "x86_64", APPIMAGE_EXTRACT_AND_RUN: "1", PATH: `${toolsDir}:${process.env.PATH}` },
	});
	if (!fs.existsSync(outAppImage)) throw new Error(`linuxdeploy did not write ${outAppImage}`);
}

async function main(argv) {
	const flags = parseCliFlags(argv);
	const version = readVersion();
	const names = gpuiAssetNames("linux", version);
	const appImageName = names.files.find((f) => f.name.endsWith(".AppImage"))?.name;
	const debName = names.files.find((f) => f.name.endsWith(".deb"))?.name;
	const binary = resolveBinary(flags.binary, { platform: "linux" });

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
		platform: "linux",
		pdfiumName: "libpdfium.so",
		onnxName: "libonnxruntime.so",
		requireNativeLibs: Boolean(process.env.CI),
		dryRun: flags.dryRun,
	});

	const applications = path.join(appDir, "usr", "share", "applications");
	const icons = path.join(appDir, "usr", "share", "icons", "hicolor", "256x256", "apps");
	fs.mkdirSync(applications, { recursive: true });
	fs.mkdirSync(icons, { recursive: true });
	fs.writeFileSync(path.join(applications, `${APP_NAME}.desktop`), renderDesktopEntry());
	fs.copyFileSync(ICON_PNG, path.join(icons, `${APP_NAME}.png`));

	if (!flags.skipGlibcCheck && !flags.dryRun) {
		verifyBinarySymbols([
			installedBin,
			path.join(usrLib, "agent", claudeHelperBinaryName("linux")),
			path.join(usrLib, "libpdfium.so"),
			path.join(usrLib, "libonnxruntime.so"),
		]);
	}

	if (!flags.skipDeb && !flags.dryRun && debName) {
		const debRoot = path.join(flags.work, "deb-stage");
		fs.rmSync(debRoot, { recursive: true, force: true });
		fs.mkdirSync(path.join(debRoot, "DEBIAN"), { recursive: true });
		// Before linuxdeploy adds the AppImage's own libraries to the AppDir.
		fs.cpSync(path.join(appDir, "usr"), path.join(debRoot, "usr"), { recursive: true });
		const control = renderDebControl({ version, installedSizeKb: directorySizeKb(path.join(debRoot, "usr")) });
		fs.writeFileSync(path.join(debRoot, "DEBIAN", "control"), control);
		const outDeb = path.join(flags.out, debName);
		fs.rmSync(outDeb, { force: true });
		execFileSync("dpkg-deb", ["--build", "--root-owner-group", debRoot, outDeb], { stdio: "inherit" });
		fs.rmSync(debRoot, { recursive: true, force: true });
		if (!flags.skipSign) signMinisign(outDeb, version);
		console.log(`[gpui-package-linux] wrote ${outDeb}`);
	}

	if (!flags.skipAppImage && !flags.dryRun && appImageName) {
		const outAppImage = path.join(flags.out, appImageName);
		await buildAppImage(appDir, outAppImage, path.join(flags.work, "appimage-tools"));
		if (!flags.skipSign) signMinisign(outAppImage, version);
		console.log(`[gpui-package-linux] wrote ${outAppImage}`);
	}

	console.log(`[gpui-package-linux] ready: ${appDir}`);
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
	main(process.argv.slice(2)).catch((err) => {
		console.error(`[gpui-package-linux] ${err.message}`);
		process.exit(1);
	});
}
