/**
 * gpui-package-common.mjs — shared packaging helpers, asset naming, minisign signing, and bundle
 * templates for the standalone GPUI desktop packagers (zero Tauri dependency).
 */
import { execFileSync } from "node:child_process";
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";
import { buildClaudeHelper } from "./build-claude-helper.mjs";
import { assetPlan, handOverZip } from "./release-assets.mjs";

export const REPO_ROOT = path.resolve(import.meta.dirname, "..");
export const APP_NAME = "godspeed";
export const BUNDLE_ID = "com.bayshores.godspeed";
export const MIN_MACOS_VERSION = "14.0";

const MODEL_SENTINEL = path.join("models", "Snowflake", "snowflake-arctic-embed-xs", "onnx", "model_quantized.onnx");

/** Reads the release version from the root package.json. */
export function readVersion(root = REPO_ROOT) {
	return JSON.parse(fs.readFileSync(path.join(root, "package.json"), "utf8")).version;
}

/** Exact release download names for `platform` (single source of truth with release-assets.mjs). */
export function gpuiAssetNames(platform, version) {
	const plan = assetPlan(platform, version);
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
		binary: null,
		arch: process.arch === "arm64" ? "aarch64" : "x64",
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
		else if (arg === "--binary" && argv[i + 1]) flags.binary = path.resolve(argv[++i]);
		else if (arg === "--arch" && argv[i + 1]) flags.arch = argv[++i];
		else if (arg === "--skip-sign") flags.skipSign = true;
		else if (arg === "--skip-dmg") flags.skipDmg = true;
		else if (arg === "--skip-notarize") flags.skipNotarize = true;
		else if (arg === "--skip-deb") flags.skipDeb = true;
		else if (arg === "--skip-appimage") flags.skipAppImage = true;
		else if (arg === "--skip-glibc-check") flags.skipGlibcCheck = true;
		else if (arg === "--dry-run") flags.dryRun = true;
		else throw new Error(`unknown option: ${arg}`);
	}
	return flags;
}

/** Finds the built `godspeed-app` executable (explicit path, release target, or debug fallback). */
export function resolveBinary(explicitPath, { platform, arch, root = REPO_ROOT }) {
	const exe = platform === "windows" ? "godspeed-app.exe" : "godspeed-app";
	if (explicitPath) {
		if (!fs.existsSync(explicitPath)) throw new Error(`binary not found: ${explicitPath}`);
		return explicitPath;
	}
	const triples = {
		"mac-aarch64": "aarch64-apple-darwin",
		"mac-x64": "x86_64-apple-darwin",
		"windows-x64": "x86_64-pc-windows-msvc",
		"linux-x64": "x86_64-unknown-linux-gnu",
	};
	const triple = triples[`${platform}-${arch}`];
	const candidates = [
		...(triple ? [path.join(root, "target", triple, "release", exe)] : []),
		path.join(root, "target", "release", exe),
		path.join(root, "target", "debug", exe),
	];
	const found = candidates.find((candidate) => fs.existsSync(candidate));
	if (!found) {
		throw new Error(`godspeed-app binary not found (checked ${candidates.join(", ")}); run \`cargo build -p gs-app\` first`);
	}
	return found;
}

/** Resolves the main checkout root when `root` is a linked git worktree, or `null` otherwise. */
function resolveMainRepoRoot(root) {
	const dotGit = path.join(root, ".git");
	if (!fs.existsSync(dotGit) || !fs.statSync(dotGit).isFile()) return null;
	const match = /^gitdir:\s*(.+)$/m.exec(fs.readFileSync(dotGit, "utf8"));
	if (!match) return null;
	const gitDir = path.resolve(root, match[1].trim());
	const commonDirFile = path.join(gitDir, "commondir");
	let commonGitDir = null;
	if (fs.existsSync(commonDirFile) && fs.statSync(commonDirFile).isFile()) {
		commonGitDir = path.resolve(gitDir, fs.readFileSync(commonDirFile, "utf8").trim());
	} else if (path.basename(path.dirname(gitDir)) === "worktrees") {
		commonGitDir = path.dirname(path.dirname(gitDir));
	}
	if (!commonGitDir || path.basename(commonGitDir) !== ".git") return null;
	const mainRoot = path.dirname(commonGitDir);
	return mainRoot === root ? null : mainRoot;
}

/**
 * Finds a bundled native library by checking `.stage`, `.dev-resources`, and (for linked git
 * worktrees) the main checkout's `.dev-resources`.
 */
export function resolveNativeLib(name, root = REPO_ROOT) {
	if (!name) return null;
	const mainRepoRoot = resolveMainRepoRoot(root);
	const dirs = [
		path.join(root, ".stage"),
		path.join(root, ".dev-resources"),
		...(mainRepoRoot ? [path.join(mainRepoRoot, ".dev-resources")] : []),
	];
	for (const dir of dirs) {
		const candidate = path.join(dir, name);
		if (fs.existsSync(candidate)) return candidate;
	}
	return null;
}

/**
 * Stages bundled runtime resources (`models/`, `agent/claude-helper.mjs`, and platform native
 * libraries `pdfium` / `onnxruntime`) into `resourcesDir` (and optional separate `frameworksDir`).
 */
export async function stageSharedResources(
	resourcesDir,
	{ root = REPO_ROOT, pdfiumName, onnxName = null, frameworksDir = resourcesDir, requireNativeLibs = false },
) {
	fs.mkdirSync(resourcesDir, { recursive: true });
	const modelSrc = path.join(root, "models");
	if (!fs.existsSync(path.join(root, MODEL_SENTINEL))) {
		throw new Error(`search model missing (${MODEL_SENTINEL}); run \`node scripts/fetch-model.mjs\` first`);
	}
	// Dereference so worktree symlinks (`models -> <main>/models`) copy real files into the bundle.
	fs.cpSync(modelSrc, path.join(resourcesDir, "models"), { recursive: true, dereference: true });

	const helperOut = path.join(resourcesDir, "agent", "claude-helper.mjs");
	fs.mkdirSync(path.dirname(helperOut), { recursive: true });
	await buildClaudeHelper(helperOut);

	const copyLib = (name, required) => {
		if (!name) return false;
		const src = resolveNativeLib(name, root);
		if (!src) {
			if (required) throw new Error(`.stage/${name} is missing; run the matching scripts/fetch-*.mjs first`);
			console.log(`[gpui-package] note: ${name} not present in .stage or .dev-resources; skipping`);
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
 * Signs `artifactPath` with minisign when `MINISIGN_SECRET_KEY` or `TAURI_SIGNING_PRIVATE_KEY` is
 * set, writing `<artifactPath>.sig` base64-encoded for `latest.json` and `crates/app/src/updater`.
 */
export function signMinisign(artifactPath, version) {
	const rawKey = process.env.MINISIGN_SECRET_KEY || process.env.TAURI_SIGNING_PRIVATE_KEY;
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
	const password = process.env.MINISIGN_SECRET_KEY_PASSWORD ?? process.env.TAURI_SIGNING_PRIVATE_KEY_PASSWORD ?? "";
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

/**
 * Generates the per-user NSIS installer script reusing `crates/shell/nsis/hooks.nsh` and
 * supporting passive `/P`, `/UPDATE`, and `/R` (relaunch after update) flags.
 */
export function renderNsisScript({ version, stageDir, outExe, iconPath, hooksPath }) {
	const winPath = (p) => String(p).replaceAll("/", "\\");
	const numericVersion = String(version).split("-")[0];
	return `!include "MUI2.nsh"
!include "FileFunc.nsh"
!include "${winPath(hooksPath)}"

Name "${APP_NAME}"
OutFile "${winPath(outExe)}"
InstallDir "$LOCALAPPDATA\\Programs\\${APP_NAME}"
RequestExecutionLevel user
Unicode true
SetCompressor /SOLID lzma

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

Function .onInit
  StrCpy $IsUpdate "0"
  StrCpy $ShouldRelaunch "0"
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

Function WaitForAppExit
  StrCpy $R2 0
wait_loop:
  IfFileExists "$INSTDIR\\${APP_NAME}.exe" 0 wait_done
  ClearErrors
  FileOpen $R3 "$INSTDIR\\${APP_NAME}.exe" a
  IfErrors wait_retry
  FileClose $R3
  IfFileExists "$INSTDIR\\pdfium.dll" 0 wait_done
  ClearErrors
  FileOpen $R3 "$INSTDIR\\pdfium.dll" a
  IfErrors wait_retry
  FileClose $R3
  Goto wait_done
wait_retry:
  IntOp $R2 $R2 + 1
  IntCmp $R2 60 wait_done 0 wait_done
  Sleep 250
  Goto wait_loop
wait_done:
FunctionEnd

Section "Install"
  StrCmp $IsUpdate "1" update_wait
  !insertmacro NSIS_HOOK_PREINSTALL
  Goto copy_files
update_wait:
  Call WaitForAppExit
copy_files:
  SetOutPath "$INSTDIR"
  SetOverwrite on
  File /r "${winPath(stageDir)}\\*"
  CreateDirectory "$SMPROGRAMS\\${APP_NAME}"
  CreateShortCut "$SMPROGRAMS\\${APP_NAME}\\${APP_NAME}.lnk" "$INSTDIR\\${APP_NAME}.exe" "" "$INSTDIR\\icon.ico"
  WriteUninstaller "$INSTDIR\\Uninstall ${APP_NAME}.exe"
  WriteRegStr HKCU "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\${BUNDLE_ID}" "DisplayName" "${APP_NAME}"
  WriteRegStr HKCU "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\${BUNDLE_ID}" "DisplayVersion" "${version}"
  WriteRegStr HKCU "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\${BUNDLE_ID}" "Publisher" "Bayshores"
  WriteRegStr HKCU "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\${BUNDLE_ID}" "UninstallString" '"$INSTDIR\\Uninstall ${APP_NAME}.exe"'
  StrCmp $ShouldRelaunch "1" 0 +2
    Exec '"$INSTDIR\\${APP_NAME}.exe"'
SectionEnd

Section "Uninstall"
  Delete "$SMPROGRAMS\\${APP_NAME}\\${APP_NAME}.lnk"
  RMDir "$SMPROGRAMS\\${APP_NAME}"
  Delete "$INSTDIR\\Uninstall ${APP_NAME}.exe"
  RMDir /r "$INSTDIR"
  DeleteRegKey HKCU "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\${BUNDLE_ID}"
SectionEnd
`;
}

/** Generates the FreeDesktop `.desktop` entry for Linux AppImage and `.deb`. */
export function renderDesktopEntry({ version }) {
	return `[Desktop Entry]
Type=Application
Name=${APP_NAME}
Comment=Desktop learning workspace
Version=${version}
Exec=${APP_NAME} %U
Icon=${APP_NAME}
Terminal=false
Categories=Education;
StartupWMClass=${APP_NAME}
`;
}

/** Generates the Debian `DEBIAN/control` file for `godspeed-linux-x64.deb`. */
export function renderDebControl({ version, installedSizeKb }) {
	return `Package: ${APP_NAME}
Version: ${version}
Architecture: amd64
Section: education
Priority: optional
Maintainer: Bayshores <hello@learnatgodspeed.com>
Installed-Size: ${Math.max(1, Math.round(installedSizeKb))}
Description: godspeed desktop learning workspace
 Native GPUI desktop learning workspace with embedded services.
`;
}
