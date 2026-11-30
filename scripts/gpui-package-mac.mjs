/**
 * gpui-package-mac.mjs — standalone macOS packager for `godspeed-app` (zero Tauri dependency).
 *
 * Assembles `<out>/godspeed.app`, applies Developer ID or ad-hoc codesign, builds the updater
 * `.app.tar.gz` (+ optional minisign `.sig`), the Apple Silicon Electron handover `.zip`, and
 * optionally the `.dmg` disk image, preserving exact download names from `scripts/release-assets.mjs`.
 *
 * Usage:
 *   node scripts/gpui-package-mac.mjs [--out <dir>] [--binary <path>] [--arch aarch64|x64]
 *     [--skip-sign] [--skip-dmg] [--skip-notarize]
 */
import { execFileSync } from "node:child_process";
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";
import { pathToFileURL } from "node:url";
import {
	APP_NAME,
	REPO_ROOT,
	gpuiAssetNames,
	parseCliFlags,
	readVersion,
	renderEntitlementsPlist,
	renderInfoPlist,
	resolveBinary,
	signMinisign,
	stageSharedResources,
} from "./gpui-package-common.mjs";

const REQUIREMENT_FILE = path.join(REPO_ROOT, "crates", "shell", "release", "electron-requirement.txt");

function codesignApp(appDir, { identity }) {
	const entDir = fs.mkdtempSync(path.join(os.tmpdir(), "godspeed-ent-"));
	const entFile = path.join(entDir, "entitlements.plist");
	fs.writeFileSync(entFile, renderEntitlementsPlist());
	try {
		if (!identity) {
			execFileSync("codesign", ["--force", "--deep", "--sign", "-", appDir], { stdio: "inherit" });
			console.log("[gpui-package-mac] applied ad-hoc codesign");
			return;
		}
		const frameworks = path.join(appDir, "Contents", "Frameworks");
		if (fs.existsSync(frameworks)) {
			for (const entry of fs.readdirSync(frameworks)) {
				const target = path.join(frameworks, entry);
				execFileSync("codesign", ["--force", "--options", "runtime", "--timestamp", "--sign", identity, target], { stdio: "inherit" });
			}
		}
		execFileSync(
			"codesign",
			["--force", "--options", "runtime", "--timestamp", "--entitlements", entFile, "--sign", identity, appDir],
			{ stdio: "inherit" },
		);
		const req = `=${fs.readFileSync(REQUIREMENT_FILE, "utf8").trim()}`;
		execFileSync("codesign", ["--verify", "--deep", "--strict", "--all-architectures", "-R", req, appDir], { stdio: "inherit" });
		console.log(`[gpui-package-mac] signed and verified with ${identity}`);
	} finally {
		fs.rmSync(entDir, { recursive: true, force: true });
	}
}

function buildDmg(appDir, dmgPath) {
	const staging = fs.mkdtempSync(path.join(os.tmpdir(), "godspeed-dmg-"));
	try {
		fs.cpSync(appDir, path.join(staging, `${APP_NAME}.app`), { recursive: true, verbatimSymlinks: true });
		fs.symlinkSync("/Applications", path.join(staging, "Applications"));
		fs.rmSync(dmgPath, { force: true });
		execFileSync("hdiutil", ["create", "-volname", APP_NAME, "-srcfolder", staging, "-ov", "-format", "UDZO", dmgPath], { stdio: "inherit" });
	} finally {
		fs.rmSync(staging, { recursive: true, force: true });
	}
}

async function main(argv) {
	const flags = parseCliFlags(argv);
	const version = readVersion();
	const platformKey = flags.arch === "x64" ? "mac-intel" : "mac";
	const names = gpuiAssetNames(platformKey, version);
	const dmgAsset = names.files.find((f) => f.name.endsWith(".dmg"))?.name;
	const tarAsset = names.files.find((f) => f.name.endsWith(".app.tar.gz"))?.name;
	const binary = resolveBinary(flags.binary, { platform: "mac", arch: flags.arch });

	fs.mkdirSync(flags.out, { recursive: true });
	const appDir = path.join(flags.out, `${APP_NAME}.app`);
	const contents = path.join(appDir, "Contents");
	const macosDir = path.join(contents, "MacOS");
	const resourcesDir = path.join(contents, "Resources");
	const frameworksDir = path.join(contents, "Frameworks");

	fs.rmSync(appDir, { recursive: true, force: true });
	fs.mkdirSync(macosDir, { recursive: true });
	fs.mkdirSync(resourcesDir, { recursive: true });

	const installedBin = path.join(macosDir, APP_NAME);
	fs.copyFileSync(binary, installedBin);
	fs.chmodSync(installedBin, 0o755);

	fs.copyFileSync(path.join(REPO_ROOT, "crates", "shell", "icons", "icon.icns"), path.join(resourcesDir, "icon.icns"));
	const assetsCar = path.join(REPO_ROOT, ".stage", "Assets.car");
	const hasAssetsCar = fs.existsSync(assetsCar);
	if (hasAssetsCar) {
		fs.copyFileSync(assetsCar, path.join(resourcesDir, "Assets.car"));
	}
	fs.writeFileSync(path.join(contents, "Info.plist"), renderInfoPlist({ version, hasAssetsCar }));

	await stageSharedResources(resourcesDir, {
		pdfiumName: "libpdfium.dylib",
		onnxName: flags.arch === "x64" ? "libonnxruntime.dylib" : null,
		frameworksDir,
		requireNativeLibs: Boolean(process.env.CI),
	});

	if (!flags.skipSign) {
		codesignApp(appDir, { identity: process.env.APPLE_SIGNING_IDENTITY || null });
	}

	if (tarAsset) {
		const tarPath = path.join(flags.out, tarAsset);
		fs.rmSync(tarPath, { force: true });
		execFileSync("tar", ["-czf", tarPath, "-C", flags.out, `${APP_NAME}.app`], { stdio: "inherit" });
		if (!flags.skipSign) signMinisign(tarPath, version);
		console.log(`[gpui-package-mac] wrote ${tarPath}`);
	}

	if (names.handOverZip) {
		const zipPath = path.join(flags.out, names.handOverZip);
		fs.rmSync(zipPath, { force: true });
		execFileSync("ditto", ["-c", "-k", "--sequesterRsrc", "--keepParent", appDir, zipPath], { stdio: "inherit" });
		console.log(`[gpui-package-mac] wrote ${zipPath}`);
	}

	if (!flags.skipDmg && dmgAsset) {
		const dmgPath = path.join(flags.out, dmgAsset);
		buildDmg(appDir, dmgPath);
		console.log(`[gpui-package-mac] wrote ${dmgPath}`);
	}

	console.log(`[gpui-package-mac] ready: ${appDir}`);
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
	main(process.argv.slice(2)).catch((err) => {
		console.error(`[gpui-package-mac] ${err.message}`);
		process.exit(1);
	});
}
