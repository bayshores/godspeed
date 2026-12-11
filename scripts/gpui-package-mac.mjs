/**
 * gpui-package-mac.mjs — standalone macOS packager for `godspeed-app`.
 *
 * Assembles `<work>/godspeed.app` and signs it: with `APPLE_SIGNING_IDENTITY`, a Developer ID
 * signature that Apple then notarizes and the ticket stapled to the app; without, an ad-hoc one.
 * Only then does it make the downloads in `<out>`: the updater `.app.tar.gz` (+ minisign `.sig`),
 * the Apple Silicon Electron hand-over `.zip` and the `.dmg`, which gets the same Developer ID
 * signature. Download names come from `scripts/release-assets.mjs`.
 *
 * Notarizing reads `APPLE_ID`, `APPLE_PASSWORD` (an app-specific password) and `APPLE_TEAM_ID`.
 * Apple's timestamp and notary services sometimes do not answer; only those failures are tried
 * again, up to three times, 60 s apart.
 *
 * Usage:
 *   node scripts/gpui-package-mac.mjs [--out <dir>] [--work <dir>] [--binary <path>]
 *     [--skip-sign] [--skip-dmg] [--skip-notarize]
 */
import { execFileSync, spawnSync } from "node:child_process";
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";
import { pathToFileURL } from "node:url";
import {
	APP_NAME,
	REPO_ROOT,
	TOOL_OUTPUT_BYTES,
	gpuiAssetNames,
	parseCliFlags,
	readVersion,
	renderEntitlementsPlist,
	renderInfoPlist,
	resolveBinary,
	signMinisign,
	stageSharedResources,
} from "./gpui-package-common.mjs";

const REQUIREMENT_FILE = path.join(REPO_ROOT, "crates", "app", "package", "release", "electron-requirement.txt");

/** What Apple's timestamp and notary services print when they do not answer, the only failures tried again. */
export const APPLE_OUTAGE = /A timestamp was expected but was not found|The timestamp service is not available|NSURLErrorDomain|HTTP status code: 5\d\d|Record not found/;
const APPLE_TRIES = 3;

/**
 * Runs an Apple tool (`codesign --timestamp`, `notarytool`, `stapler`), printing its output, and
 * runs it again when it failed only because Apple's service did not answer. Answers its stdout.
 */
function runApple(command, args) {
	for (let attempt = 1; ; attempt += 1) {
		const run = spawnSync(command, args, { encoding: "utf8", maxBuffer: TOOL_OUTPUT_BYTES });
		process.stdout.write(run.stdout ?? "");
		process.stderr.write(run.stderr ?? "");
		if (run.status === 0) return run.stdout;
		const output = `${run.stdout ?? ""}\n${run.stderr ?? ""}${run.error ? `\n${run.error.message}` : ""}`;
		const label = `${path.basename(command)} ${args[0]}`;
		if (!APPLE_OUTAGE.test(output)) throw new Error(`${label} failed (exit ${run.status}); not an Apple network failure, so it is not tried again`);
		if (attempt === APPLE_TRIES) throw new Error(`${label}: Apple's service did not answer in ${APPLE_TRIES} tries: ${output.match(APPLE_OUTAGE)?.[0]}`);
		console.log(`::warning::${label}: Apple's service did not answer (try ${attempt} of ${APPLE_TRIES}); trying again in 60 s.`);
		Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 60_000);
	}
}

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
				runApple("codesign", ["--force", "--options", "runtime", "--timestamp", "--sign", identity, path.join(frameworks, entry)]);
			}
		}
		const helperBin = path.join(appDir, "Contents", "Resources", "agent", "claude-helper");
		if (fs.existsSync(helperBin)) {
			// Node's embedded V8 JIT needs the same hardened-runtime entitlements as the main app.
			runApple("codesign", ["--force", "--options", "runtime", "--timestamp", "--entitlements", entFile, "--sign", identity, helperBin]);
		}
		runApple("codesign", ["--force", "--options", "runtime", "--timestamp", "--entitlements", entFile, "--sign", identity, appDir]);
		const req = `=${fs.readFileSync(REQUIREMENT_FILE, "utf8").trim()}`;
		execFileSync("codesign", ["--verify", "--deep", "--strict", "--all-architectures", "-R", req, appDir], { stdio: "inherit" });
		console.log(`[gpui-package-mac] signed and verified with ${identity}`);
	} finally {
		fs.rmSync(entDir, { recursive: true, force: true });
	}
}

/** The Apple ID, app-specific password and team that notarize, or an error naming what is missing. */
function notaryCredentials() {
	const names = ["APPLE_ID", "APPLE_PASSWORD", "APPLE_TEAM_ID"];
	const missing = names.filter((name) => !process.env[name]);
	if (missing.length > 0) throw new Error(`notarizing needs ${missing.join(", ")}; pass --skip-notarize for an app that only runs on this Mac`);
	return ["--apple-id", process.env.APPLE_ID, "--password", process.env.APPLE_PASSWORD, "--team-id", process.env.APPLE_TEAM_ID];
}

/** Sends the signed app to Apple's notary service, waits for its verdict, and staples the ticket. */
function notarizeAndStaple(appDir, workDir) {
	const credentials = notaryCredentials();
	const zip = path.join(workDir, `${APP_NAME}-notarize.zip`);
	fs.rmSync(zip, { force: true });
	execFileSync("ditto", ["-c", "-k", "--keepParent", appDir, zip], { stdio: "inherit" });
	try {
		const answer = JSON.parse(runApple("xcrun", ["notarytool", "submit", zip, ...credentials, "--wait", "--output-format", "json"]));
		if (answer.status !== "Accepted") {
			if (answer.id) runApple("xcrun", ["notarytool", "log", answer.id, ...credentials]);
			throw new Error(`Apple did not notarize the app: ${answer.status} (${answer.message ?? "no message"})`);
		}
		console.log(`[gpui-package-mac] notarized (submission ${answer.id})`);
	} finally {
		fs.rmSync(zip, { force: true });
	}
	runApple("xcrun", ["stapler", "staple", appDir]);
	execFileSync("xcrun", ["stapler", "validate", appDir], { stdio: "inherit" });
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

/** Whether the compiled icon `assetsCar` was made before a file of the drawing `iconDir` last changed. */
export function compiledIconIsOld(assetsCar, iconDir) {
	const compiled = fs.statSync(assetsCar).mtimeMs;
	return fs.readdirSync(iconDir, { recursive: true }).some((name) => {
		const file = fs.statSync(path.join(iconDir, name));
		// Finder's own files in the folder are no part of the drawing.
		return file.isFile() && !path.basename(name).startsWith(".") && file.mtimeMs > compiled;
	});
}

async function main(argv) {
	const flags = parseCliFlags(argv);
	const version = readVersion();
	const names = gpuiAssetNames("mac", version);
	const dmgAsset = names.files.find((f) => f.name.endsWith(".dmg"))?.name;
	const tarAsset = names.files.find((f) => f.name.endsWith(".app.tar.gz"))?.name;
	const binary = resolveBinary(flags.binary, { platform: "mac" });

	fs.mkdirSync(flags.out, { recursive: true });
	fs.mkdirSync(flags.work, { recursive: true });
	const appDir = path.join(flags.work, `${APP_NAME}.app`);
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

	fs.copyFileSync(path.join(REPO_ROOT, "crates", "app", "package", "icons", "icon.icns"), path.join(resourcesDir, "icon.icns"));
	const assetsCar = path.join(REPO_ROOT, ".stage", "Assets.car");
	const hasAssetsCar = fs.existsSync(assetsCar);
	if (hasAssetsCar && compiledIconIsOld(assetsCar, path.join(REPO_ROOT, "crates", "app", "package", "icons", "icon.icon"))) {
		throw new Error(".stage/Assets.car is older than icon.icon, so the app would get an old icon; run `node scripts/compile-icon.mjs` first");
	}
	if (hasAssetsCar) {
		fs.copyFileSync(assetsCar, path.join(resourcesDir, "Assets.car"));
	}
	fs.writeFileSync(path.join(contents, "Info.plist"), renderInfoPlist({ version, hasAssetsCar }));

	await stageSharedResources(resourcesDir, {
		platform: "mac",
		pdfiumName: "libpdfium.dylib",
		frameworksDir,
		requireNativeLibs: Boolean(process.env.CI),
		dryRun: flags.dryRun,
	});

	const identity = flags.skipSign ? null : process.env.APPLE_SIGNING_IDENTITY || null;
	if (!flags.skipSign) codesignApp(appDir, { identity });
	// Every download is made from the stapled app, so each one opens without a network check.
	if (identity && !flags.skipNotarize) notarizeAndStaple(appDir, flags.work);

	if (tarAsset) {
		const tarPath = path.join(flags.out, tarAsset);
		fs.rmSync(tarPath, { force: true });
		// No AppleDouble `._` files: both updaters unpack every entry into the bundle, which would
		// break its signature.
		execFileSync("tar", ["--no-mac-metadata", "-czf", tarPath, "-C", flags.work, `${APP_NAME}.app`], {
			stdio: "inherit",
			env: { ...process.env, COPYFILE_DISABLE: "1" },
		});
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
		if (identity) runApple("codesign", ["--force", "--timestamp", "--sign", identity, dmgPath]);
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
