import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";
import { describe, it } from "node:test";
import {
	APP_NAME,
	BUNDLE_ID,
	MIN_MACOS_VERSION,
	gpuiAssetNames,
	parseCliFlags,
	renderDebControl,
	renderDesktopEntry,
	renderEntitlementsPlist,
	renderInfoPlist,
	renderNsisScript,
	resolveNativeLib,
} from "../../scripts/gpui-package-common.mjs";
import { MAX_GLIBC, MAX_GLIBCXX, checkGlibcVersions } from "../../scripts/gpui-package-linux.mjs";
import { LESSON_CHECKS, resolveSmokeTarget, smokeVerdict } from "../../scripts/gpui-smoke.mjs";
import { assetPlan, handOverZip } from "../../scripts/release-assets.mjs";

describe("standalone GPUI packaging templates and naming", () => {
	it("matches scripts/release-assets.mjs download names across all four platforms", () => {
		const version = "0.7.0";
		for (const platform of ["mac", "mac-intel", "windows", "linux"]) {
			const expected = assetPlan(platform, version).map(({ to, updater }) => ({ name: to, updater }));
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
		assert.ok(withoutCar.includes("<string>icon.icns</string>"));
		assert.ok(!withoutCar.includes("CFBundleIconName"));

		const withCar = renderInfoPlist({ version: "0.7.0", hasAssetsCar: true });
		assert.ok(withCar.includes("<key>CFBundleIconName</key>"));
		assert.ok(withCar.includes("<string>Icon</string>"));

		const ent = renderEntitlementsPlist();
		assert.ok(ent.includes("com.apple.security.cs.allow-jit"));
		assert.ok(ent.includes("com.apple.security.cs.disable-library-validation"));
	});

	it("generates per-user NSIS script reusing hooks.nsh and supporting /P, /UPDATE, and /R", () => {
		const nsi = renderNsisScript({
			version: "0.7.0-rc.1",
			stageDir: "C:/build/stage-win",
			outExe: "C:/build/godspeed-windows-x64-setup.exe",
			iconPath: "C:/build/stage-win/icon.ico",
			hooksPath: "C:/repo/crates/shell/nsis/hooks.nsh",
		});
		assert.ok(nsi.includes('!include "C:\\repo\\crates\\shell\\nsis\\hooks.nsh"'));
		assert.ok(nsi.includes("!insertmacro NSIS_HOOK_PREINSTALL"));
		assert.ok(nsi.includes('VIProductVersion "0.7.0.0"'));
		assert.ok(nsi.includes('VIAddVersionKey "FileVersion" "0.7.0-rc.1"'));
		assert.ok(nsi.includes('ClearErrors\n  ${GetOptions} $R0 "/P" $R1'));
		assert.ok(nsi.includes('"/UPDATE"'));
		assert.ok(nsi.includes('"/R"'));
		assert.ok(nsi.includes('StrCmp $IsUpdate "1" update_wait'));
		assert.ok(nsi.includes("Function WaitForAppExit"));
		assert.ok(nsi.includes('FileOpen $R3 "$INSTDIR\\godspeed.exe" a'));
		assert.ok(nsi.includes('FileOpen $R3 "$INSTDIR\\pdfium.dll" a'));
		assert.ok(nsi.includes("IntCmp $R2 60 wait_done 0 wait_done"));
		assert.ok(nsi.includes("Sleep 250"));
		assert.ok(nsi.includes("Call WaitForAppExit"));
		assert.ok(nsi.includes("RequestExecutionLevel user"));
		assert.ok(nsi.includes("godspeed-windows-x64-setup.exe"));
	});

	it("generates Linux .desktop entry and DEBIAN/control metadata", () => {
		const desktop = renderDesktopEntry({ version: "0.7.0" });
		assert.ok(desktop.includes("Name=godspeed"));
		assert.ok(desktop.includes("Exec=godspeed %U"));
		assert.ok(desktop.includes("Categories=Education;"));

		const control = renderDebControl({ version: "0.7.0", installedSizeKb: 42_500 });
		assert.ok(control.includes("Package: godspeed"));
		assert.ok(control.includes("Version: 0.7.0"));
		assert.ok(control.includes("Architecture: amd64"));
		assert.ok(control.includes("Installed-Size: 42500"));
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

	it("parses CLI packaging flags cleanly and rejects unknown flags", () => {
		const flags = parseCliFlags(["--out", "/tmp/pkg", "--arch", "x64", "--skip-sign", "--skip-dmg", "--dry-run"]);
		assert.equal(flags.out, "/tmp/pkg");
		assert.equal(flags.arch, "x64");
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
		} finally {
			fs.rmSync(tmp, { recursive: true, force: true });
		}
	});

	it("passes a package's smoke test only when nothing but the lesson checks failed, and the run exited for that", () => {
		const pass = "self-test: pass: Home reads the data folder's spaces (0 read)";
		const lessonFailed = [pass, `self-test: FAIL: ${LESSON_CHECKS[0]}: Not logged in`, `self-test: FAIL: ${LESSON_CHECKS[1]}: no question came`].join("\n");
		assert.equal(smokeVerdict(pass, 0), null);
		assert.equal(smokeVerdict(lessonFailed, 1), null);
		assert.equal(smokeVerdict(lessonFailed, 101), "--self-test exited with code 101", "a crash fails even when only lesson checks did");
		assert.equal(smokeVerdict(pass, 1), "--self-test exited with code 1");
		const moves = "self-test: FAIL: the window draws a frame after each move between places: no answer in 30 s";
		assert.equal(smokeVerdict(`${lessonFailed}\n${moves}`, 1), `--self-test failed 1 check(s) a package can run:\n${moves}`);
		assert.match(smokeVerdict("", 1) ?? "", /without reporting any passing checks/);
	});

	it("resolves native libraries from .stage, .dev-resources, and a linked worktree's main checkout", () => {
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

			const mainDevLib = path.join(mainRepo, ".dev-resources", "libpdfium.dylib");
			fs.mkdirSync(path.dirname(mainDevLib), { recursive: true });
			fs.writeFileSync(mainDevLib, "main-dev");
			assert.equal(resolveNativeLib("libpdfium.dylib", worktree), mainDevLib);

			const wtDevLib = path.join(worktree, ".dev-resources", "libpdfium.dylib");
			fs.mkdirSync(path.dirname(wtDevLib), { recursive: true });
			fs.writeFileSync(wtDevLib, "wt-dev");
			assert.equal(resolveNativeLib("libpdfium.dylib", worktree), wtDevLib);

			const wtStageLib = path.join(worktree, ".stage", "libpdfium.dylib");
			fs.mkdirSync(path.dirname(wtStageLib), { recursive: true });
			fs.writeFileSync(wtStageLib, "wt-stage");
			assert.equal(resolveNativeLib("libpdfium.dylib", worktree), wtStageLib);
		} finally {
			fs.rmSync(tmp, { recursive: true, force: true });
		}
	});
});
