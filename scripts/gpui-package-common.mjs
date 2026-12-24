/**
 * gpui-package-common.mjs — shared packaging helpers, asset naming, minisign signing, and bundle
 * templates for the standalone GPUI desktop packagers.
 */
import { execFileSync } from "node:child_process";
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";
import { buildClaudeHelper, buildClaudeHelperBinary, claudeHelperBinaryName } from "./build-claude-helper.mjs";
import { assetPlan, handOverZip } from "./release-assets.mjs";

export const REPO_ROOT = path.resolve(import.meta.dirname, "..");
export const APP_NAME = "godspeed";
export const BUNDLE_ID = "com.bayshores.godspeed";
export const MIN_MACOS_VERSION = "14.0";
/** Room for a tool's whole output. Node stops at 1 MB, less than `objdump -T` prints for the Claude helper. */
export const TOOL_OUTPUT_BYTES = 64 * 1024 * 1024;

const MODEL_SENTINEL = path.join("models", "Snowflake", "snowflake-arctic-embed-xs", "onnx", "model_quantized.onnx");

/** Reads the release version from the root package.json. */
export function readVersion(root = REPO_ROOT) {
	return JSON.parse(fs.readFileSync(path.join(root, "package.json"), "utf8")).version;
}

/** Exact release download names for `platform` (single source of truth with release-assets.mjs). */
export function gpuiAssetNames(platform, version) {
	const plan = assetPlan(platform);
	if (plan.length === 0) throw new Error(`unknown packaging platform: ${platform}`);
	const files = plan.map(({ to, updater }) => ({ name: to, updater }));
	return {
		files,
		handOverZip: platform === "mac" ? handOverZip(version) : null,
	};
}

/** Parses common CLI options across the Mac, Windows, and Linux packaging scripts. */
export function parseCliFlags(argv) {
	const flags = {
		out: path.join(REPO_ROOT, "dist-gpui"),
		// The packager's own files (the staged app, the installer script): never in `out`, which the
		// release uploads whole.
		work: path.join(REPO_ROOT, "target", "gpui-package"),
		binary: null,
		skipSign: false,
		skipDmg: false,
		skipNotarize: false,
		skipDeb: false,
		skipAppImage: false,
		skipGlibcCheck: false,
		dryRun: false,
	};
	for (let i = 0; i < argv.length; i += 1) {
		const arg = argv[i];
		if (arg === "--out" && argv[i + 1]) flags.out = path.resolve(argv[++i]);
		else if (arg === "--work" && argv[i + 1]) flags.work = path.resolve(argv[++i]);
		else if (arg === "--binary" && argv[i + 1]) flags.binary = path.resolve(argv[++i]);
		else if (arg === "--skip-sign") flags.skipSign = true;
		else if (arg === "--skip-dmg") flags.skipDmg = true;
		else if (arg === "--skip-notarize") flags.skipNotarize = true;
		else if (arg === "--skip-deb") flags.skipDeb = true;
		else if (arg === "--skip-appimage") flags.skipAppImage = true;
		else if (arg === "--skip-glibc-check") flags.skipGlibcCheck = true;
		else if (arg === "--dry-run") flags.dryRun = true;
		else throw new Error(`unknown option: ${arg}`);
	}
	if (isInside(flags.work, flags.out)) throw new Error(`--work (${flags.work}) must not be inside --out (${flags.out}), which holds only the downloads`);
	return flags;
}

function isInside(child, parent) {
	const rel = path.relative(parent, child);
	return rel === "" || (!rel.startsWith("..") && !path.isAbsolute(rel));
}

/** Finds the built `godspeed-app` executable (explicit path, release target, or debug fallback). */
export function resolveBinary(explicitPath, { platform, root = REPO_ROOT }) {
	const exe = platform === "windows" ? "godspeed-app.exe" : "godspeed-app";
	if (explicitPath) {
		if (!fs.existsSync(explicitPath)) throw new Error(`binary not found: ${explicitPath}`);
		return explicitPath;
	}
	const triples = {
		mac: "aarch64-apple-darwin",
		windows: "x86_64-pc-windows-msvc",
		linux: "x86_64-unknown-linux-gnu",
	};
	const candidates = [
		path.join(root, "target", triples[platform], "release", exe),
		path.join(root, "target", "release", exe),
		path.join(root, "target", "debug", exe),
	];
	const found = candidates.find((candidate) => fs.existsSync(candidate));
	if (!found) {
		throw new Error(`godspeed-app binary not found (checked ${candidates.join(", ")}); run \`cargo build -p gs-app\` first`);
	}
	return found;
}

/** The main checkout's root when `root` is a linked git worktree, or `null` otherwise. */
function resolveMainRepoRoot(root) {
	let commonDir;
	try {
		// Asked about `root` itself, not a repository a git hook's GIT_DIR names.
		const env = Object.fromEntries(Object.entries(process.env).filter(([key]) => !key.startsWith("GIT_")));
		commonDir = execFileSync("git", ["rev-parse", "--path-format=absolute", "--git-common-dir"], { cwd: root, env, encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] }).trim();
	} catch {
		// Not a git checkout (an unpacked source copy): there is no main checkout to look in.
		return null;
	}
	const mainRoot = fs.realpathSync(path.dirname(commonDir));
	return mainRoot === fs.realpathSync(root) ? null : mainRoot;
}

/**
 * Finds a bundled native library in `.stage`, then (for a linked git worktree) in the main
 * checkout's `.stage`.
 */
export function resolveNativeLib(name, root = REPO_ROOT) {
	if (!name) return null;
	const mainRepoRoot = resolveMainRepoRoot(root);
	const dirs = [path.join(root, ".stage"), ...(mainRepoRoot ? [path.join(mainRepoRoot, ".stage")] : [])];
	for (const dir of dirs) {
		const candidate = path.join(dir, name);
		if (fs.existsSync(candidate)) return candidate;
	}
	return null;
}

/**
 * Stages bundled runtime resources (`models/`, standalone `agent/claude-helper` executable, and
 * platform native libraries `pdfium` / `onnxruntime`) into `resourcesDir` (and optional separate
 * `frameworksDir`).
 */
export async function stageSharedResources(
	resourcesDir,
	{ root = REPO_ROOT, platform = process.platform, pdfiumName, onnxName = null, frameworksDir = resourcesDir, requireNativeLibs = false, dryRun = false },
) {
	fs.mkdirSync(resourcesDir, { recursive: true });
	const modelSrc = path.join(root, "models");
	if (!fs.existsSync(path.join(root, MODEL_SENTINEL))) {
		throw new Error(`search model missing (${MODEL_SENTINEL}); run \`node scripts/fetch-model.mjs\` first`);
	}
	// Dereference so worktree symlinks (`models -> <main>/models`) copy real files into the bundle.
	fs.cpSync(modelSrc, path.join(resourcesDir, "models"), { recursive: true, dereference: true });

	if (dryRun) {
		const helperOut = path.join(resourcesDir, "agent", "claude-helper.mjs");
		fs.mkdirSync(path.dirname(helperOut), { recursive: true });
		await buildClaudeHelper(helperOut);
	} else {
		const helperOut = path.join(resourcesDir, "agent", claudeHelperBinaryName(platform));
		fs.mkdirSync(path.dirname(helperOut), { recursive: true });
		await buildClaudeHelperBinary(helperOut);
	}

	const copyLib = (name, required) => {
		if (!name) return false;
		const src = resolveNativeLib(name, root);
		if (!src) {
			if (required) throw new Error(`${name} is missing from .stage; run the matching scripts/fetch-*.mjs first`);
			console.log(`[gpui-package] note: ${name} not present in .stage; skipping`);
			return false;
		}
		fs.mkdirSync(frameworksDir, { recursive: true });
		fs.copyFileSync(src, path.join(frameworksDir, name));
		return true;
	};
	return {
		hasPdfium: copyLib(pdfiumName, requireNativeLibs),
		hasOnnx: copyLib(onnxName, requireNativeLibs && Boolean(onnxName)),
	};
}

/**
 * Signs `artifactPath` with minisign when `TAURI_SIGNING_PRIVATE_KEY` is set, writing `<artifactPath>.sig` base64-encoded for `latest.json` and `crates/app/src/updater`.
 */
export function signMinisign(artifactPath, version) {
	const rawKey = process.env.TAURI_SIGNING_PRIVATE_KEY;
	if (!rawKey) {
		console.log(`[gpui-package] skipping minisign signature for ${path.basename(artifactPath)} (no signing key set)`);
		return null;
	}
	let keyFile = rawKey;
	let tempKeyDir = null;
	if (!fs.existsSync(rawKey)) {
		tempKeyDir = fs.mkdtempSync(path.join(os.tmpdir(), "godspeed-minisign-"));
		keyFile = path.join(tempKeyDir, "secret.key");
		const decoded = rawKey.includes("untrusted comment:") ? rawKey : Buffer.from(rawKey, "base64").toString("utf8");
		fs.writeFileSync(keyFile, decoded, { mode: 0o600 });
	}
	const rawSigPath = `${artifactPath}.minisig`;
	const outSigPath = `${artifactPath}.sig`;
	const password = process.env.TAURI_SIGNING_PRIVATE_KEY_PASSWORD ?? "";
	try {
		execFileSync("minisign", ["-S", "-s", keyFile, "-m", artifactPath, "-x", rawSigPath, "-t", `version:${version}`], {
			input: `${password}\n`,
			stdio: ["pipe", "inherit", "inherit"],
		});
		const minisigText = fs.readFileSync(rawSigPath, "utf8");
		fs.writeFileSync(outSigPath, `${Buffer.from(minisigText, "utf8").toString("base64")}\n`);
		return outSigPath;
	} finally {
		fs.rmSync(rawSigPath, { force: true });
		if (tempKeyDir) fs.rmSync(tempKeyDir, { recursive: true, force: true });
	}
}

/** Escapes XML special characters for plist text nodes. */
function xmlEscape(text) {
	return String(text).replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll(">", "&gt;");
}

/** Generates `Contents/Info.plist` for macOS `godspeed.app`. */
export function renderInfoPlist({ version, hasAssetsCar = false }) {
	const iconName = hasAssetsCar ? `\t<key>CFBundleIconName</key>\n\t<string>Icon</string>\n` : "";
	return `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleName</key>
	<string>${APP_NAME}</string>
	<key>CFBundleDisplayName</key>
	<string>${APP_NAME}</string>
	<key>CFBundleIdentifier</key>
	<string>${BUNDLE_ID}</string>
	<key>CFBundleVersion</key>
	<string>${xmlEscape(version)}</string>
	<key>CFBundleShortVersionString</key>
	<string>${xmlEscape(version)}</string>
	<key>CFBundleExecutable</key>
	<string>${APP_NAME}</string>
	<key>CFBundlePackageType</key>
	<string>APPL</string>
	<key>CFBundleIconFile</key>
	<string>icon.icns</string>
${iconName}\t<key>LSApplicationCategoryType</key>
	<string>public.app-category.education</string>
	<key>LSMinimumSystemVersion</key>
	<string>${MIN_MACOS_VERSION}</string>
	<key>NSHighResolutionCapable</key>
	<true/>
	<key>NSSupportsAutomaticGraphicsSwitching</key>
	<true/>
</dict>
</plist>
`;
}

/** Generates minimal hardened-runtime entitlements for macOS signing. */
export function renderEntitlementsPlist() {
	return `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>com.apple.security.cs.allow-jit</key>
	<true/>
	<key>com.apple.security.cs.allow-unsigned-executable-memory</key>
	<true/>
	<key>com.apple.security.cs.disable-library-validation</key>
	<true/>
</dict>
</plist>
`;
}

/** Where the Tauri app's installer (0.6.83 and before) put godspeed, so an update replaces it in place. */
export const WINDOWS_INSTALL = {
	dir: `$LOCALAPPDATA\\${APP_NAME}`,
	/** Its default value holds the folder, which the Tauri installer let a learner change. */
	dirKey: `Software\\bayshores\\${APP_NAME}`,
	uninstallKey: `Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\${APP_NAME}`,
	/** Names the app, with its icon, on the reminders it shows (`APP_ID` in crates/app/src/os/notify.rs). */
	appIdKey: `Software\\Classes\\AppUserModelId\\${BUNDLE_ID}`,
	uninstaller: "uninstall.exe",
	shortcuts: [`$SMPROGRAMS\\${APP_NAME}.lnk`, `$DESKTOP\\${APP_NAME}.lnk`],
	/** Where an install unpacks the new files, and keeps the old ones until every new one is in place. */
	newFiles: `$INSTDIR\\.${APP_NAME}-new`,
	oldFiles: `$INSTDIR\\.${APP_NAME}-old`,
	/** What the Tauri app installed beside godspeed.exe and this app no longer uses. */
	tauriLeftovers: { files: ["godspeed-server.exe"], dirs: ["ui", "pdfjs-dist"] },
};

const WEBVIEW2_GUID = "{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";

/**
 * The per-user NSIS installer. It reuses `crates/app/package/nsis/hooks.nsh` (which removes an Electron
 * install) and takes the flags the Tauri updater and this app's updater pass: `/P` (passive),
 * `/UPDATE` (keep shortcuts, skip WebView2) and `/R` (start the app when done). `installed` lists
 * the staged top-level files and folders, which are all an install replaces and the uninstaller
 * removes. An install that fails leaves the old app whole, and starts it when `/R` was given.
 */
export function renderNsisScript({ version, stageDir, outExe, iconPath, hooksPath, webView2Setup, installed }) {
	const winPath = (p) => String(p).replaceAll("/", "\\");
	const numericVersion = String(version).split("-")[0];
	const w = WINDOWS_INSTALL;
	const exe = `$INSTDIR\\${APP_NAME}.exe`;
	const uninstallLines = installed
		.map(({ name, dir }) => (dir ? `  RMDir /r "$INSTDIR\\${name}"` : `  Delete "$INSTDIR\\${name}"`))
		.join("\n");
	/** Calls `fn` for each staged file and folder, named in $R4. */
	const forEachInstalled = (fn) => installed.map(({ name }) => `  StrCpy $R4 "${name}"\n  Call ${fn}`).join("\n");
	/** Asks to close an open app and goes back to `check_app`, or stops. A silent run stops at once. */
	const askToClose = `  MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "${APP_NAME} is still open. Close it, then press Retry." /SD IDCANCEL IDRETRY check_app
  Abort`;
	return `!include "MUI2.nsh"
!include "FileFunc.nsh"
!include "${winPath(hooksPath)}"

Name "${APP_NAME}"
OutFile "${winPath(outExe)}"
InstallDir "${w.dir}"
InstallDirRegKey HKCU "${w.dirKey}" ""
RequestExecutionLevel user
Unicode true
; Not /SOLID: such an installer first unpacks into a temp file, so it needs the room twice.
SetCompressor lzma

VIProductVersion "${numericVersion}.0"
VIAddVersionKey "ProductName" "${APP_NAME}"
VIAddVersionKey "CompanyName" "Bayshores"
VIAddVersionKey "FileDescription" "${APP_NAME} desktop learning workspace"
VIAddVersionKey "FileVersion" "${version}"
VIAddVersionKey "ProductVersion" "${version}"

!define MUI_ICON "${winPath(iconPath)}"
!define MUI_UNICON "${winPath(iconPath)}"
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Var IsUpdate
Var ShouldRelaunch
Var Swapping

Function .onInit
  StrCpy $IsUpdate "0"
  StrCpy $ShouldRelaunch "0"
  StrCpy $Swapping "0"
  \${GetParameters} $R0
  ClearErrors
  \${GetOptions} $R0 "/P" $R1
  IfErrors +2 0
    SetSilent silent
  ClearErrors
  \${GetOptions} $R0 "/UPDATE" $R1
  IfErrors +2 0
    StrCpy $IsUpdate "1"
  ClearErrors
  \${GetOptions} $R0 "/R" $R1
  IfErrors +2 0
    StrCpy $ShouldRelaunch "1"
FunctionEnd

; Waits up to 15 s for the file in $R4, which the closing app may still hold: an updater starts
; this installer, then quits. Sets the error flag when the file is still held.
Function WaitForFile
  StrCpy $R2 0
wait_loop:
  ClearErrors
  IfFileExists "$R4" 0 wait_done
  FileOpen $R3 "$R4" a
  IfErrors wait_retry
  FileClose $R3
  Goto wait_done
wait_retry:
  IntOp $R2 $R2 + 1
  IntCmp $R2 60 wait_held 0 wait_held
  Sleep 250
  Goto wait_loop
wait_held:
  SetErrors
wait_done:
FunctionEnd

; Stops when ${APP_NAME} stays open: Windows lets a running program be renamed, so the swap would
; not stop, and the old app would run on with new parts.
Function WaitForAppExit
check_app:
  StrCpy $R4 "${exe}"
  Call WaitForFile
  IfErrors 0 app_closed
${askToClose}
app_closed:
${[w.tauriLeftovers.files[0], "pdfium.dll", `agent\\${claudeHelperBinaryName("windows")}`].map((file) => `  StrCpy $R4 "$INSTDIR\\${file}"\n  Call WaitForFile`).join("\n")}
FunctionEnd

; Renames $R5 to $R6, and tries for 15 s, since a virus scanner may still read a new file. Sets the
; error flag when it did not work.
Function MoveFile
  StrCpy $R2 0
move_loop:
  ClearErrors
  Rename "$R5" "$R6"
  IfErrors 0 move_done
  IntOp $R2 $R2 + 1
  IntCmp $R2 60 move_failed 0 move_failed
  Sleep 250
  Goto move_loop
move_failed:
  SetErrors
move_done:
FunctionEnd

; Puts the new $R4 in its place and keeps the old one, or stops.
Function SwapIn
  IfFileExists "$INSTDIR\\$R4" 0 old_kept
  StrCpy $R5 "$INSTDIR\\$R4"
  StrCpy $R6 "${w.oldFiles}\\$R4"
  Call MoveFile
  IfErrors swap_failed
old_kept:
  StrCpy $R5 "${w.newFiles}\\$R4"
  StrCpy $R6 "$INSTDIR\\$R4"
  Call MoveFile
  IfErrors 0 swap_done
swap_failed:
  ; At once, since the failed page may stay open, with the app half replaced.
  Call PutAllBack
  Abort
swap_done:
FunctionEnd

; Undoes SwapIn for $R4, however far it came.
Function PutBack
  IfFileExists "${w.newFiles}\\$R4" new_out
  StrCpy $R5 "$INSTDIR\\$R4"
  StrCpy $R6 "${w.newFiles}\\$R4"
  Call MoveFile
new_out:
  IfFileExists "${w.oldFiles}\\$R4" 0 old_back
  StrCpy $R5 "${w.oldFiles}\\$R4"
  StrCpy $R6 "$INSTDIR\\$R4"
  Call MoveFile
old_back:
FunctionEnd

; Undoes the swap of every file and folder. A second time changes only what could not go back before.
Function PutAllBack
${forEachInstalled("PutBack")}
FunctionEnd

; Stops when the learner has a file or folder of their own named $R4, which the swap would delete.
Function KeepOwnFile
  IfFileExists "$INSTDIR\\$R4" 0 name_free
  MessageBox MB_OK|MB_ICONEXCLAMATION "$INSTDIR already holds $R4, which ${APP_NAME} did not put there. Move it to another folder, then start this installer again." /SD IDOK
  Abort
name_free:
FunctionEnd

; Every install that stops ends here: a full disk, a file still held, an open app.
Function .onInstFailed
  ; Out of the folder of new files, which could not be deleted from inside.
  SetOutPath "$INSTDIR"
  StrCmp $Swapping "1" 0 all_back
  Call PutAllBack
all_back:
  RMDir /r "${w.newFiles}"
  ; Only when empty: an old file that could not go back is still in it.
  RMDir "${w.oldFiles}"
  StrCmp $ShouldRelaunch "1" 0 +2
    Exec '"${exe}"'
FunctionEnd

; WebView2 shows plugin and demo pages. The Tauri app needed it too, so an update skips this.
Function InstallWebView2
  ReadRegStr $4 HKLM "SOFTWARE\\WOW6432Node\\Microsoft\\EdgeUpdate\\Clients\\${WEBVIEW2_GUID}" "pv"
  StrCmp $4 "" 0 webview2_done
  ReadRegStr $4 HKLM "SOFTWARE\\Microsoft\\EdgeUpdate\\Clients\\${WEBVIEW2_GUID}" "pv"
  StrCmp $4 "" 0 webview2_done
  ReadRegStr $4 HKCU "SOFTWARE\\Microsoft\\EdgeUpdate\\Clients\\${WEBVIEW2_GUID}" "pv"
  StrCmp $4 "" 0 webview2_done
  InitPluginsDir
  File "/oname=$PLUGINSDIR\\MicrosoftEdgeWebview2Setup.exe" "${winPath(webView2Setup)}"
  DetailPrint "Installing WebView2"
  ExecWait '"$PLUGINSDIR\\MicrosoftEdgeWebview2Setup.exe" /silent /install' $1
  ; Without it godspeed still works, minus plugin and demo pages, so a failure does not stop the install.
  StrCmp $1 "0" webview2_done
  DetailPrint "WebView2 did not install (code $1); plugin and demo pages will not open."
webview2_done:
FunctionEnd

Section "Install"
  Call WaitForAppExit
  StrCmp $IsUpdate "1" unpack
  !insertmacro NSIS_HOOK_PREINSTALL
unpack:
  ; Files under the names the swap uses are ${APP_NAME}'s own only where it was installed, or where an
  ; install was cut off.
  IfFileExists "${exe}" names_checked
  IfFileExists "$INSTDIR\\${w.uninstaller}" names_checked
  IfFileExists "${w.newFiles}" names_checked
${forEachInstalled("KeepOwnFile")}
names_checked:
  ; Every new file is on the disk before an installed one is touched. The swap only renames, which
  ; needs no room.
  RMDir /r "${w.newFiles}"
  SetOutPath "${w.newFiles}"
  SetOverwrite on
  ClearErrors
  File /r "${winPath(stageDir)}\\*"
  IfErrors 0 +2
    Abort
  SetOutPath "$INSTDIR"
  ; Again, since ${APP_NAME} may have been opened while the files were unpacked.
  Call WaitForAppExit
  ClearErrors
  RMDir /r "${w.oldFiles}"
  CreateDirectory "${w.oldFiles}"
  IfErrors 0 +2
    Abort
  StrCpy $Swapping "1"
${forEachInstalled("SwapIn")}
  StrCpy $Swapping "0"
  RMDir /r "${w.oldFiles}"
  RMDir /r "${w.newFiles}"
  ; Only a folder that holds the Tauri app's server is a Tauri install, so nothing else is removed.
  IfFileExists "$INSTDIR\\${w.tauriLeftovers.files[0]}" 0 no_tauri_leftovers
${w.tauriLeftovers.files.map((name) => `    Delete "$INSTDIR\\${name}"`).join("\n")}
${w.tauriLeftovers.dirs.map((name) => `    RMDir /r "$INSTDIR\\${name}"`).join("\n")}
no_tauri_leftovers:
  WriteUninstaller "$INSTDIR\\${w.uninstaller}"
  WriteRegStr HKCU "${w.dirKey}" "" "$INSTDIR"
  WriteRegStr HKCU "${w.uninstallKey}" "DisplayName" "${APP_NAME}"
  WriteRegStr HKCU "${w.uninstallKey}" "DisplayIcon" '"${exe}"'
  WriteRegStr HKCU "${w.uninstallKey}" "DisplayVersion" "${version}"
  WriteRegStr HKCU "${w.uninstallKey}" "Publisher" "bayshores"
  WriteRegStr HKCU "${w.uninstallKey}" "InstallLocation" '"$INSTDIR"'
  WriteRegStr HKCU "${w.uninstallKey}" "UninstallString" '"$INSTDIR\\${w.uninstaller}"'
  WriteRegDWORD HKCU "${w.uninstallKey}" "NoModify" 1
  WriteRegDWORD HKCU "${w.uninstallKey}" "NoRepair" 1
  WriteRegStr HKCU "${w.appIdKey}" "DisplayName" "${APP_NAME}"
  WriteRegStr HKCU "${w.appIdKey}" "IconUri" "$INSTDIR\\icon.ico"
  ; An update keeps the learner's shortcuts, which already open ${APP_NAME}.exe in this folder.
  StrCmp $IsUpdate "1" shortcuts_done
${w.shortcuts.map((lnk) => `  CreateShortCut "${lnk}" "${exe}"`).join("\n")}
  Call InstallWebView2
shortcuts_done:
  StrCmp $ShouldRelaunch "1" 0 +2
    Exec '"${exe}"'
SectionEnd

; An open ${APP_NAME} keeps its files, and removing the rest would leave half an app with no entry to
; remove it by. Mode \`a\` makes a missing file, so that is asked first.
Function un.onInit
check_app:
  IfFileExists "${exe}" 0 app_closed
  ClearErrors
  FileOpen $R3 "${exe}" a
  IfErrors app_open
  FileClose $R3
  Goto app_closed
app_open:
${askToClose}
app_closed:
FunctionEnd

; Removes only what this installer put there, since the folder may be one the learner picked.
Section "Uninstall"
${w.shortcuts.map((lnk) => `  Delete "${lnk}"`).join("\n")}
${uninstallLines}
  RMDir /r "${w.newFiles}"
  RMDir /r "${w.oldFiles}"
  Delete "$INSTDIR\\${w.uninstaller}"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${w.uninstallKey}"
  DeleteRegKey HKCU "${w.appIdKey}"
  DeleteRegKey HKCU "${w.dirKey}"
  DeleteRegKey /ifempty HKCU "Software\\bayshores"
SectionEnd
`;
}

/**
 * Generates the FreeDesktop `.desktop` entry for Linux AppImage and `.deb`. It has no `Version`:
 * that key names the desktop entry spec's version, and appimagetool refuses an app version there.
 */
export function renderDesktopEntry() {
	return `[Desktop Entry]
Type=Application
Name=${APP_NAME}
Comment=Desktop learning workspace
Exec=${APP_NAME} %U
Icon=${APP_NAME}
Terminal=false
Categories=Education;
StartupWMClass=${APP_NAME}
`;
}

/**
 * What the `.deb` needs from the system, by Ubuntu 22.04's package names (24.04's `t64` packages
 * provide them): the libraries the binary links (`objdump -p | grep NEEDED`), and the Vulkan loader
 * gpui opens at run time.
 */
export const DEB_DEPENDS = [
	"libc6 (>= 2.35)",
	"libgcc-s1",
	"libglib2.0-0",
	"libgtk-3-0",
	"libwebkit2gtk-4.1-0",
	"libjavascriptcoregtk-4.1-0",
	"libsoup-3.0-0",
	"libasound2",
	"libxcb1",
	"libxkbcommon0",
	"libxkbcommon-x11-0",
	"libvulkan1",
];

/** Generates the Debian `DEBIAN/control` file for `godspeed-linux-x64.deb`. */
export function renderDebControl({ version, installedSizeKb }) {
	return `Package: ${APP_NAME}
Version: ${version}
Architecture: amd64
Section: education
Priority: optional
Maintainer: Bayshores <hello@learnatgodspeed.com>
Installed-Size: ${Math.max(1, Math.round(installedSizeKb))}
Depends: ${DEB_DEPENDS.join(", ")}
Recommends: mesa-vulkan-drivers
Description: godspeed desktop learning workspace
 Native GPUI desktop learning workspace with embedded services.
`;
}
