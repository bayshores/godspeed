import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";
import { describe, it } from "node:test";
import { claudeHelperBinaryName } from "../../scripts/build-claude-helper.mjs";
import {
	APP_NAME,
	BUNDLE_ID,
	DEB_DEPENDS,
	MIN_MACOS_VERSION,
	WINDOWS_INSTALL,
	gpuiAssetNames,
	parseCliFlags,
	renderDebControl,
	renderDesktopEntry,
	renderEntitlementsPlist,
	renderInfoPlist,
	renderNsisScript,
	resolveNativeLib,
} from "../../scripts/gpui-package-common.mjs";
import { MAX_GLIBC, MAX_GLIBCXX, checkGlibcVersions, verifyBinarySymbols } from "../../scripts/gpui-package-linux.mjs";
import { APPLE_OUTAGE } from "../../scripts/gpui-package-mac.mjs";
import { LESSON_CHECKS, resolveSmokeTarget, selfTestVerdict } from "../../scripts/gpui-smoke.mjs";
import { assetPlan, handOverZip } from "../../scripts/release-assets.mjs";
import { MAC_MINIMUM_DARWIN } from "../../scripts/release-feeds.mjs";

/** The Windows installer's script, for an app of one file and one folder. */
function windowsInstaller(): string {
	return renderNsisScript({
		version: "0.7.0-rc.1",
		stageDir: "C:/build/stage-win",
		outExe: "C:/build/godspeed-windows-x64-setup.exe",
		iconPath: "C:/build/stage-win/icon.ico",
		hooksPath: "C:/repo/crates/app/package/nsis/hooks.nsh",
		webView2Setup: "C:/build/MicrosoftEdgeWebview2Setup.exe",
		installed: [
			{ name: "godspeed.exe", dir: false },
			{ name: "models", dir: true },
		],
	});
}

/** Fails unless `text` holds every step, each after the one before it. */
function inOrder(text: string, steps: string[]) {
	let at = -1;
	for (const step of steps) {
		const next = text.indexOf(step, at + 1);
		assert.ok(next > at, `${step} is missing or too early`);
		at = next;
	}
}

describe("standalone GPUI packaging templates and naming", () => {
	it("names the standalone packaged Claude helper binary per platform", () => {
		assert.equal(claudeHelperBinaryName("darwin"), "claude-helper");
		assert.equal(claudeHelperBinaryName("mac"), "claude-helper");
		assert.equal(claudeHelperBinaryName("linux"), "claude-helper");
		assert.equal(claudeHelperBinaryName("win32"), "claude-helper.exe");
		assert.equal(claudeHelperBinaryName("windows"), "claude-helper.exe");
	});

	it("matches scripts/release-assets.mjs download names across all three platforms", () => {
		const version = "0.7.0";
		for (const platform of ["mac", "windows", "linux"]) {
			const expected = assetPlan(platform).map(({ to, updater }) => ({ name: to, updater }));
			const actual = gpuiAssetNames(platform, version);
			assert.deepEqual(actual.files, expected, platform);
			assert.equal(actual.handOverZip, platform === "mac" ? handOverZip(version) : null, platform);
		}
	});

	it("generates macOS Info.plist with bundle id, minimumSystemVersion, and optional Assets.car icon name", () => {
		const withoutCar = renderInfoPlist({ version: "0.7.0", hasAssetsCar: false });
		assert.ok(withoutCar.includes(`<string>${BUNDLE_ID}</string>`));
		assert.ok(withoutCar.includes(`<string>${APP_NAME}</string>`));
		assert.ok(withoutCar.includes(`<string>${MIN_MACOS_VERSION}</string>`));
		// The Electron feed says the same minimum in Darwin's numbers: macOS N is Darwin N + 9.
		assert.equal(Number.parseInt(MAC_MINIMUM_DARWIN), Number.parseInt(MIN_MACOS_VERSION) + 9);
		assert.ok(withoutCar.includes("<string>icon.icns</string>"));
		assert.ok(!withoutCar.includes("CFBundleIconName"));

		const withCar = renderInfoPlist({ version: "0.7.0", hasAssetsCar: true });
		assert.ok(withCar.includes("<key>CFBundleIconName</key>"));
		assert.ok(withCar.includes("<string>Icon</string>"));

		const ent = renderEntitlementsPlist();
		assert.ok(ent.includes("com.apple.security.cs.allow-jit"));
		assert.ok(ent.includes("com.apple.security.cs.disable-library-validation"));
	});

	it("generates a per-user NSIS installer that takes over the Tauri app's folder, uninstall entry and shortcuts", () => {
		const nsi = windowsInstaller();
		assert.ok(nsi.includes('!include "C:\\repo\\crates\\app\\package\\nsis\\hooks.nsh"'));
		assert.ok(nsi.includes("!insertmacro NSIS_HOOK_PREINSTALL"));
		assert.ok(nsi.includes('VIProductVersion "0.7.0.0"'));
		assert.ok(nsi.includes('VIAddVersionKey "FileVersion" "0.7.0-rc.1"'));
		for (const flag of ["/P", "/UPDATE", "/R"]) assert.ok(nsi.includes(`\${GetOptions} $R0 "${flag}" $R1`), flag);
		assert.ok(nsi.includes("RequestExecutionLevel user"));

		// Tauri 0.6.83's installer: $LOCALAPPDATA\godspeed, uninstall key "godspeed", uninstall.exe,
		// the folder in HKCU\Software\bayshores\godspeed, and two shortcuts.
		assert.equal(WINDOWS_INSTALL.dir, "$LOCALAPPDATA\\godspeed");
		assert.ok(nsi.includes('InstallDir "$LOCALAPPDATA\\godspeed"'));
		assert.ok(nsi.includes('InstallDirRegKey HKCU "Software\\bayshores\\godspeed" ""'));
		assert.ok(nsi.includes('WriteRegStr HKCU "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\godspeed" "UninstallString" \'"$INSTDIR\\uninstall.exe"\''));
		assert.ok(nsi.includes('WriteUninstaller "$INSTDIR\\uninstall.exe"'));
		assert.ok(nsi.includes('CreateShortCut "$SMPROGRAMS\\godspeed.lnk" "$INSTDIR\\godspeed.exe"'));
		assert.ok(nsi.includes('CreateShortCut "$DESKTOP\\godspeed.lnk" "$INSTDIR\\godspeed.exe"'));
		assert.ok(!nsi.includes(`Uninstall\\${BUNDLE_ID}`), "no uninstall entry under the bundle id beside Tauri's");

		// Windows shows no reminder from an app id it does not know, so an update registers it too.
		const appId = 'HKCU "Software\\Classes\\AppUserModelId\\com.bayshores.godspeed"';
		for (const value of ['"DisplayName" "godspeed"', '"IconUri" "$INSTDIR\\icon.ico"']) {
			const at = nsi.indexOf(`WriteRegStr ${appId} ${value}`);
			assert.ok(at > 0 && at < nsi.indexOf('StrCmp $IsUpdate "1" shortcuts_done'), value);
		}

		// An update keeps shortcuts and skips WebView2; the Tauri leftovers go only from a Tauri folder.
		assert.ok(nsi.indexOf('StrCmp $IsUpdate "1" shortcuts_done') < nsi.indexOf("CreateShortCut"));
		assert.ok(nsi.indexOf("Call InstallWebView2") < nsi.indexOf("shortcuts_done:"));
		assert.ok(nsi.includes('File "/oname=$PLUGINSDIR\\MicrosoftEdgeWebview2Setup.exe" "C:\\build\\MicrosoftEdgeWebview2Setup.exe"'));
		const leftovers = nsi.slice(nsi.indexOf('IfFileExists "$INSTDIR\\godspeed-server.exe" 0 no_tauri_leftovers'), nsi.indexOf("no_tauri_leftovers:"));
		for (const dir of ["ui", "pdfjs-dist"]) assert.ok(leftovers.includes(`RMDir /r "$INSTDIR\\${dir}"`), dir);

		// The installer waits for the closing app's files, the Tauri server among them.
		assert.ok(nsi.includes("Call WaitForAppExit"));
		for (const file of ["godspeed.exe", "godspeed-server.exe", "pdfium.dll", "agent\\claude-helper.exe"]) assert.ok(nsi.includes(`StrCpy $R4 "$INSTDIR\\${file}"`), file);

		// The uninstaller removes only what was staged, never the whole folder.
		const uninstall = nsi.slice(nsi.indexOf('Section "Uninstall"'));
		assert.ok(uninstall.includes('Delete "$INSTDIR\\godspeed.exe"'));
		assert.ok(uninstall.includes('RMDir /r "$INSTDIR\\models"'));
		assert.ok(uninstall.includes('RMDir "$INSTDIR"'));
		assert.ok(!uninstall.includes('RMDir /r "$INSTDIR"'));
		assert.ok(uninstall.includes(`DeleteRegKey ${appId}`));

		// It asks to close an open app before it removes anything, and a silent one stops.
		const asks = nsi.slice(nsi.indexOf("Function un.onInit"), nsi.indexOf('Section "Uninstall"'));
		assert.match(asks, /IfFileExists "\$INSTDIR\\godspeed\.exe" 0 app_closed[\s\S]*FileOpen \$R3 "\$INSTDIR\\godspeed\.exe" a\n/);
		assert.match(asks, /IfErrors app_open[\s\S]*\/SD IDCANCEL IDRETRY check_app\n  Abort\n/);
	});

	it("replaces an installed Windows app only once every new file is unpacked, and puts the old one back when a step fails", () => {
		const nsi = windowsInstaller();
		const block = (start: string, end: string) => nsi.slice(nsi.indexOf(start), nsi.indexOf(end, nsi.indexOf(start)));
		const swap = (step: string) => ["godspeed.exe", "models"].map((name) => `StrCpy $R4 "${name}"\n  Call ${step}`);

		// The Tauri app's leftovers and the new version number come after the swap too.
		const install = block('Section "Install"', "SectionEnd");
		inOrder(install, [
			"Call WaitForAppExit",
			// A folder without godspeed in it may hold the learner's own files under the same names.
			'IfFileExists "$INSTDIR\\godspeed.exe" names_checked\n',
			'IfFileExists "$INSTDIR\\uninstall.exe" names_checked\n',
			'IfFileExists "$INSTDIR\\.godspeed-new" names_checked\n',
			...swap("KeepOwnFile"),
			"names_checked:\n",
			'SetOutPath "$INSTDIR\\.godspeed-new"\n',
			"ClearErrors",
			'File /r "C:\\build\\stage-win\\*"\n  IfErrors 0 +2\n    Abort\n',
			'SetOutPath "$INSTDIR"\n',
			// The learner may have opened the app while the files were unpacked.
			"Call WaitForAppExit",
			'StrCpy $Swapping "1"',
			...swap("SwapIn"),
			'StrCpy $Swapping "0"',
			'RMDir /r "$INSTDIR\\.godspeed-old"',
			'IfFileExists "$INSTDIR\\godspeed-server.exe" 0 no_tauri_leftovers',
			"WriteUninstaller",
			'"DisplayVersion"',
		]);
		assert.equal(install.split("File /r").length, 2, "nothing is unpacked over the installed files");
		assert.ok(!nsi.includes("SetCompressor /SOLID"), "a solid installer unpacks everything twice");

		// An app that stays open stops the install, since Windows would let its file be renamed.
		inOrder(block("Function WaitForAppExit", "FunctionEnd"), ['StrCpy $R4 "$INSTDIR\\godspeed.exe"\n  Call WaitForFile\n  IfErrors 0 app_closed\n', "/SD IDCANCEL IDRETRY check_app\n  Abort\n", "app_closed:"]);
		inOrder(block("Function WaitForFile", "FunctionEnd"), ["IntCmp $R2 60 wait_held 0 wait_held", "wait_held:\n  SetErrors\nwait_done:"]);
		inOrder(block("Function SwapIn", "FunctionEnd"), ['StrCpy $R6 "$INSTDIR\\.godspeed-old\\$R4"\n  Call MoveFile\n  IfErrors swap_failed\n', 'StrCpy $R6 "$INSTDIR\\$R4"\n  Call MoveFile\n  IfErrors 0 swap_done\nswap_failed:\n', "Call PutAllBack\n  Abort\n"]);
		inOrder(block("Function PutAllBack", "FunctionEnd"), swap("PutBack"));
		inOrder(block("Function KeepOwnFile", "FunctionEnd"), ['IfFileExists "$INSTDIR\\$R4" 0 name_free\n', "/SD IDOK\n  Abort\nname_free:"]);

		// Files of an earlier install left in the old folder are never put back: only a swap under way is undone.
		inOrder(block("Function .onInstFailed", "FunctionEnd"), [
			'SetOutPath "$INSTDIR"\n',
			'StrCmp $Swapping "1" 0 all_back\n',
			"Call PutAllBack\n",
			'all_back:\n  RMDir /r "$INSTDIR\\.godspeed-new"\n',
			'RMDir "$INSTDIR\\.godspeed-old"\n',
			'StrCmp $ShouldRelaunch "1" 0 +2\n    Exec \'"$INSTDIR\\godspeed.exe"\'\n',
		]);
		const uninstall = nsi.slice(nsi.indexOf('Section "Uninstall"'));
		for (const folder of [".godspeed-new", ".godspeed-old"]) assert.ok(uninstall.includes(`RMDir /r "$INSTDIR\\${folder}"`), folder);
	});

	it("lets no packager write its own files into the downloads folder", () => {
		assert.equal(parseCliFlags(["--out", "/tmp/dist", "--work", "/tmp/work"]).work, "/tmp/work");
		assert.throws(() => parseCliFlags(["--out", "/tmp/dist", "--work", "/tmp/dist/work"]), /must not be inside --out/);
		assert.throws(() => parseCliFlags(["--out", "/tmp/dist", "--work", "/tmp/dist"]), /must not be inside --out/);
	});

	it("tries Apple's tools again only when Apple's service did not answer", () => {
		for (const outage of ["A timestamp was expected but was not found", "Error: HTTP status code: 503", "NSURLErrorDomain Code=-1001", 'CloudKit query failed due to "Record not found"']) {
			assert.match(outage, APPLE_OUTAGE, outage);
		}
		for (const real of ["errSecInternalComponent", "The signature of the binary is invalid", "HTTP status code: 401"]) {
			assert.doesNotMatch(real, APPLE_OUTAGE, real);
		}
	});

	it("generates Linux .desktop entry and DEBIAN/control metadata", () => {
		const desktop = renderDesktopEntry();
		assert.ok(desktop.includes("Name=godspeed"));
		assert.ok(!desktop.includes("Version="), "appimagetool refuses an app version in the spec's Version key");
		assert.ok(desktop.includes("Exec=godspeed %U"));
		assert.ok(desktop.includes("Categories=Education;"));

		const control = renderDebControl({ version: "0.7.0", installedSizeKb: 42_500 });
		assert.ok(control.includes("Package: godspeed"));
		assert.ok(control.includes("Version: 0.7.0"));
		assert.ok(control.includes("Architecture: amd64"));
		assert.ok(control.includes("Installed-Size: 42500"));
		assert.ok(control.includes(`Depends: ${DEB_DEPENDS.join(", ")}`));
		for (const lib of ["libwebkit2gtk-4.1-0", "libgtk-3-0", "libasound2", "libxkbcommon-x11-0", "libvulkan1"]) {
			assert.ok(DEB_DEPENDS.includes(lib), lib);
		}
	});

	it("enforces Ubuntu 22.04 GLIBC and GLIBCXX symbol ceilings", () => {
		const ok = checkGlibcVersions(
			`0000000000000000 DF *UND* 0000000000000000 (GLIBC_${MAX_GLIBC}) pthread_create\n0000000000000000 DF *UND* 0000000000000000 (GLIBCXX_${MAX_GLIBCXX}) _ZSt`,
			"godspeed",
		);
		assert.equal(ok.ok, true);
		assert.equal(ok.newestGlibc, MAX_GLIBC);
		assert.equal(ok.newestGlibcxx, MAX_GLIBCXX);

		const bad = checkGlibcVersions(
			"0000000000000000 DF *UND* 0000000000000000 (GLIBC_2.38) __isoc23_strtol\n0000000000000000 DF *UND* 0000000000000000 (GLIBCXX_3.4.32) _ZSt",
			"godspeed",
		);
		assert.equal(bad.ok, false);
		assert.equal(bad.errors.length, 2);
	});

	it("reads a program's symbols past Node's 1 MB output limit", { skip: process.platform === "win32" }, () => {
		const dir = fs.mkdtempSync(path.join(os.tmpdir(), "godspeed-objdump-"));
		const line = `0000000000000000 DF *UND* 0000000000000000 (GLIBC_${MAX_GLIBC}) pthread_create`;
		const standIn = path.join(dir, "objdump");
		fs.writeFileSync(standIn, `#!/bin/sh\nyes '${line}' | head -c 2500000\n`, { mode: 0o755 });
		const searched = process.env.PATH;
		process.env.PATH = `${dir}${path.delimiter}${searched}`;
		try {
			verifyBinarySymbols([standIn]);
		} finally {
			process.env.PATH = searched;
			fs.rmSync(dir, { recursive: true, force: true });
		}
	});

	it("parses CLI packaging flags cleanly and rejects unknown flags", () => {
		const flags = parseCliFlags(["--out", "/tmp/pkg", "--skip-sign", "--skip-dmg", "--dry-run"]);
		assert.equal(flags.out, "/tmp/pkg");
		assert.equal(flags.skipSign, true);
		assert.equal(flags.skipDmg, true);
		assert.equal(flags.dryRun, true);
		assert.throws(() => parseCliFlags(["--bogus"]), /unknown option/);
	});

	it("resolves .app bundle and direct binary smoke targets", () => {
		const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "godspeed-smoke-target-"));
		try {
			const app = path.join(tmp, "godspeed.app");
			fs.mkdirSync(path.join(app, "Contents", "MacOS"), { recursive: true });
			fs.writeFileSync(path.join(app, "Contents", "MacOS", "godspeed"), "");
			const mac = resolveSmokeTarget(app);
			assert.equal(mac.binary, path.join(app, "Contents", "MacOS", "godspeed"));
			assert.equal(mac.resourcesDir, path.join(app, "Contents", "Resources"));

			const linuxBin = path.join(tmp, "usr", "bin", "godspeed");
			fs.mkdirSync(path.dirname(linuxBin), { recursive: true });
			fs.writeFileSync(linuxBin, "");
			const linux = resolveSmokeTarget(linuxBin);
			assert.equal(linux.binary, linuxBin);
			assert.equal(linux.resourcesDir, path.join(tmp, "usr", "lib", "godspeed"));

			const appImage = path.join(tmp, "godspeed-linux-x64.AppImage");
			fs.writeFileSync(appImage, "");
			assert.deepEqual(resolveSmokeTarget(appImage), { binary: appImage, resourcesDir: null });
		} finally {
			fs.rmSync(tmp, { recursive: true, force: true });
		}
	});

	it("passes a self-test only when nothing but the excused checks failed, and the run exited for that", () => {
		const pass = "self-test: pass: the window reads the data folder's spaces (0 read)";
		const lessonFailed = [pass, `self-test: FAIL: ${LESSON_CHECKS[0]}: Not logged in`, `self-test: FAIL: ${LESSON_CHECKS[1]}: no question came`].join("\n");
		const smoke = (stderr: string, code: number) => selfTestVerdict(stderr, code, { allowed: LESSON_CHECKS });
		assert.equal(smoke(pass, 0), null);
		assert.equal(smoke(lessonFailed, 1), null);
		assert.equal(smoke(lessonFailed, 101), "--self-test exited with code 101", "a crash fails even when only lesson checks did");
		assert.equal(smoke(pass, 1), "--self-test exited with code 1");
		const moves = "self-test: FAIL: the window draws a frame after each move between places: no answer in 30 s";
		assert.equal(smoke(`${lessonFailed}\n${moves}`, 1), `--self-test failed 1 check(s):\n${moves}`);
		assert.match(smoke("", 1) ?? "", /without reporting any passing checks/);
		assert.match(selfTestVerdict(lessonFailed, 1) ?? "", /failed 2 check/, "the full self-test excuses no lesson check");
	});

	it("keeps the update address, the update key, the app's name and its id on what every released install uses", () => {
		// What 0.6.83 and earlier installs were built with: they look for updates here, check them
		// with this key, and the installers replace the app by this name and id.
		const verify = fs.readFileSync(path.resolve(import.meta.dirname, "../../crates/app/src/updater/verify.rs"), "utf-8");
		assert.ok(verify.includes('DEFAULT_ENDPOINT: &str = "https://github.com/bayshores/godspeed/releases/latest/download/latest.json"'));
		assert.ok(verify.includes('"dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IENFMjlGNDg1OERGQUJENzMKUldSenZmcU5oZlFwemk0cTZVSzBJaWZWOG0yYTdiUTZLNWxzNy8wWDlwYlUwQ2E4SGRNS29MbVYK"'));
		assert.deepEqual([APP_NAME, BUNDLE_ID, MIN_MACOS_VERSION], ["godspeed", "com.bayshores.godspeed", "14.0"]);
	});

	it("resolves native libraries from .stage, then a linked worktree's main checkout", () => {
		const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "godspeed-native-lib-"));
		try {
			const mainRepo = path.join(fs.realpathSync(tmp), "main");
			const worktree = path.join(fs.realpathSync(tmp), "wt");
			fs.mkdirSync(mainRepo);
			// A git hook sets GIT_DIR and friends, which would point these commands at this repo.
			const env = Object.fromEntries(Object.entries(process.env).filter(([key]) => !key.startsWith("GIT_")));
			const git = (...args: string[]) => execFileSync("git", ["-c", "user.name=t", "-c", "user.email=t@t", ...args], { cwd: mainRepo, env, stdio: "ignore" });
			git("init", "-q");
			git("commit", "-q", "--allow-empty", "-m", "start");
			git("worktree", "add", "-q", worktree);

			assert.equal(resolveNativeLib("libpdfium.dylib", worktree), null);

			const mainLib = path.join(mainRepo, ".stage", "libpdfium.dylib");
			fs.mkdirSync(path.dirname(mainLib), { recursive: true });
			fs.writeFileSync(mainLib, "main");
			assert.equal(resolveNativeLib("libpdfium.dylib", worktree), mainLib);

			const ownLib = path.join(worktree, ".stage", "libpdfium.dylib");
			fs.mkdirSync(path.dirname(ownLib), { recursive: true });
			fs.writeFileSync(ownLib, "own");
			assert.equal(resolveNativeLib("libpdfium.dylib", worktree), ownLib);
		} finally {
			fs.rmSync(tmp, { recursive: true, force: true });
		}
	});
});
