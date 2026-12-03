# Desktop builds and releases

How the desktop app is built, checked in CI and released, and how installs of the older apps move to it. Read before cutting a release or changing a build script or workflow.

Releases ship the gpui app (`crates/app`, binary `godspeed-app`) from 0.6.84 on. The Tauri app (`crates/shell`) and the scripts only it used (`stage-app.mjs`, `smoke-server.mjs`, `smoke-app.mjs`, `mac-dist.sh`, `npm run desktop:local` and `desktop:dist`) stay in the repository until 0.6.84 has proven itself, so a fixed Tauri release is still possible; its release workflow is `release.yml` at tag `v0.6.83`. The Tauri shell's own docs are in [tauri-shell/README.md](tauri-shell/README.md).

## Platforms

| Platform | Build runner | Downloads | In-app update |
|---|---|---|---|
| macOS 14 or newer, Apple Silicon | `macos-26` with Xcode 26 | signed and notarized DMG | from `godspeed-mac-apple-silicon.app.tar.gz` |
| macOS 14 or newer, Intel | `macos-26-intel` with Xcode 26 | signed and notarized DMG | from `godspeed-mac-intel.app.tar.gz` |
| Windows, x64 | `windows-2025` | per-user NSIS installer, not code signed | runs the new installer |
| Linux, x64 | `ubuntu-24.04` runner, `ubuntu:22.04` container | AppImage and `.deb` | replaces the AppImage, or installs the new `.deb` through `pkexec apt-get` |

- Each OS and each Mac chip builds its own app. Nothing is cross-built.
- The app's updater (`crates/app/src/updater`) reads the same feed and trusts the same key as the Tauri app, so a Tauri install updates into the gpui app and on from there.
- Windows code signing is off on purpose. SmartScreen may warn about an unknown publisher on first install.
- Linux builds run in an Ubuntu 22.04 container so the app runs on Ubuntu 22.04 and Debian 12. The Linux packager fails if `godspeed`, `libpdfium.so` or `libonnxruntime.so` needs glibc newer than 2.35 or libstdc++ newer than GLIBCXX 3.4.30.
- The app links WebKitGTK 4.1, GTK 3, ALSA and xkbcommon-x11, and opens the Vulkan loader. The `.deb` lists them under `Depends` (`DEB_DEPENDS` in `scripts/gpui-package-common.mjs`), so apt installs them. The AppImage carries WebKitGTK, GTK and their libraries itself, built with the same linuxdeploy, gtk plugin and AppRun the Tauri app's was, so it also starts on a 22.04 that has only WebKitGTK 4.0.
- The first `.deb` update from 0.6.83 is installed by the Tauri app's updater (tauri-plugin-updater 2.14.1), which runs `dpkg -i` through `pkexec`, not apt. `dpkg` installs nothing the new `Depends` adds (`libvulkan1`, `libasound2`, `libxcb1`, `libxkbcommon0`, `libxkbcommon-x11-0`). An Ubuntu desktop already has them all. On a system missing one, the update leaves the package unconfigured, and `sudo apt-get -f install` once finishes it. Later updates go through apt.
- The Linux release job sets `APPIMAGE_EXTRACT_AND_RUN=1` (containers have no FUSE).
- The container's Linux packages step keeps its downloaded packages in the cache for a week (key `debs-jammy-<year>-<week>`, saved by runs that are not a tag or a pull request), reads them from `azure.archive.ubuntu.com`, and gives a download 30 seconds and three tries: the package servers were once so slow that this one-minute step ran for up to an hour.

### The app icon

`node scripts/make-icons.mjs` draws every icon file, and what it writes is committed. It needs `rsvg-convert` (librsvg), `magick` (ImageMagick) and `iconutil` (macOS).

| File | For |
|---|---|
| `crates/shell/icons/icon.icon` | The Mac icon, an Icon Composer file. |
| `crates/shell/icons/icon.icns` | The Mac icon on macOS older than 26. |
| `crates/shell/icons/icon.ico`, `icon.png` | Windows and Linux. |
| `crates/shell/icons/choices/*.icns`, `*.png` | The icons Settings offers besides the app's own: the icon file for the gpui app, the picture for the Tauri shell. See [App icon](tauri-shell/magnifier-menu-bar-and-icon.md#app-icon). |
| `public/icon.png`, `public/app-icons/*.svg` | The page's own icon, and the pictures in Settings and on the welcome screen. |

`crates/shell/icons/classic.svg` is the drawing of the Classic icon; the script reads it.

`node scripts/compile-icon.mjs` compiles `icon.icon` into `.stage/Assets.car` with `actool` from Xcode 26 or newer (needs macOS 26). `tauri.bundle.macos.conf.json` ships that file. The bundler can compile the icon itself, but its `actool` call crashes on GitHub's macOS 26 runners.

The menu bar countdown's icon, `crates/shell/icons/menu-bar-countdown.png`, is the g from `icon.icon/Assets/g.svg` drawn at 3 pixels per cell with one empty cell around it, black on clear (macOS tints it as a template image). Remake it whenever the g changes.

### Not yet checked by a person on Windows and Linux

CI builds, tests and self-tests both systems, and starts the installed packages once. Nobody has tried these by hand:

- dropping a real folder on onboarding
- the Linux menu, print and its portal
- a lone Alt, window keys and snap layouts, and the Edit menu on Windows
- the teacher sending a real message on Windows or Linux
- the symlink fallback on a Windows account without Developer Mode, and hard links across drives

## Build pipeline

The release workflow's package job runs these steps on each OS.

1. `npm ci`.
2. `node scripts/fetch-model.mjs` downloads the space-search model into `models/`.
3. `node scripts/fetch-pdfium.mjs` downloads pdfium's library into `.stage/` and checks its sha256.
4. Linux and Intel Macs: `node scripts/fetch-onnxruntime.mjs` downloads Microsoft's ONNX Runtime library (from its NuGet package) into `.stage/` the same way.
5. Mac: `node scripts/compile-icon.mjs` compiles the icon into `.stage/Assets.car`.
6. The packaging tools, each checked against its sha256: minisign 0.12 on every OS. Its Mac release binary runs only on Apple chips, so the Intel Mac builds minisign from the release's source tarball with Homebrew's libsodium. Windows uses the runner's NSIS (`makensis`) and installs it when missing. The Linux packager downloads its own AppImage tools (`APPIMAGE_TOOLS`, also pinned by sha256).
7. `cargo build --release --locked -p gs-app --target <triple>`. The Macs build with thin LTO over 16 codegen units (`CARGO_PROFILE_RELEASE_LTO`, `CARGO_PROFILE_RELEASE_CODEGEN_UNITS`): GitHub's 7 GB Mac runners cannot finish the fat, one-unit link of `Cargo.toml`'s release profile, which needs about 8 GB.
8. `node scripts/gpui-package-<mac|win|linux>.mjs --binary target/<triple>/release/godspeed-app[.exe] --out dist --work $RUNNER_TEMP/package` (`--arch x64` on the Intel Mac) makes the downloads in `dist/` under their names, with a `.sig` beside each updater file. Its own files (the staged app, the installer script) go to `--work`, never into `dist/`, which is uploaded whole. What each packager does is below.
9. `node scripts/gpui-smoke.mjs` starts the installed app once with `--self-test` on a throwaway home and data folder: on Windows after a silent install, on Linux the installed `.deb` (which also proves apt finds every dependency) and the AppImage (under `xvfb-run`, with Mesa's software Vulkan), on the Mac the stapled `.app`. A release build never loads the stand-in teacher, so its two lesson checks may fail; any other failure fails the step.
10. Mac, tag push only: the signature checks (below).
11. `node scripts/release-feeds.mjs dist --mac-staging <share>` runs once, on every package job's `dist/` together, and writes the four feeds.

The packagers:

| Packager | Does |
|---|---|
| `gpui-package-mac.mjs` | Builds `godspeed.app` (executable `godspeed`, bundle id `com.bayshores.godspeed`, `LSMinimumSystemVersion` 14.0, pdfium and on Intel ONNX Runtime in `Contents/Frameworks`). With `APPLE_SIGNING_IDENTITY` it signs the libraries and the app with the hardened runtime, checks the Electron requirement, sends the app to Apple's notary service (`xcrun notarytool submit --wait`, with `APPLE_ID`, `APPLE_PASSWORD`, `APPLE_TEAM_ID`) and staples the ticket. Only then does it make the `.app.tar.gz` (with `COPYFILE_DISABLE=1` and `--no-mac-metadata`, since both updaters unpack every entry into the bundle and a `._` file would break its signature), the hand-over zip and the DMG, and signs the DMG. Without an identity the app gets an ad-hoc signature and nothing is notarized. |
| `gpui-package-win.mjs` | Stages `godspeed.exe`, `models/`, `agent/claude-helper.mjs`, `pdfium.dll` and `icon.ico`, downloads Microsoft's WebView2 bootstrapper (its Authenticode signature must be Microsoft's) and runs `makensis` on `renderNsisScript`'s installer. |
| `gpui-package-linux.mjs` | Builds an AppDir (`usr/bin/godspeed`, `usr/lib/godspeed/`), checks the glibc floor, builds the `.deb` with `dpkg-deb`, then the AppImage with linuxdeploy and its gtk plugin, which copy in WebKitGTK and every library it needs. |

The checks job runs beside it on each OS, on its own runner, because its builds are debug builds:

1. Intel Macs: `cargo test -p gs-search`. No other job runs the search model on the ONNX Runtime Intel Macs load.
2. `cargo test -p gs-app` (`xvfb-run -a` on Linux). CI runs it on the Apple chip Mac only.
3. The debug app's `--self-test` on a throwaway home and data folder, with its lessons played by the stand-in teacher (`LH_CLAUDE_HELPER=scripts/layout-helper.mjs`). A stand-in `claude` answers the app's setup checks. Every failure fails the job.

Notes:

- ONNX Runtime: Apple Silicon Macs and Windows link it into the app. Linux loads it from the resources folder, the Intel Mac app from `Contents/Frameworks`. Intel Macs get 1.23.2, the last version Microsoft released for them, and `ort` asks for no newer API there (`crates/search/Cargo.toml`).
- On a Mac, `codesign --timestamp`, `notarytool` and `stapler` are tried up to three times, 60 s apart, but only when their output shows Apple's service not answering (`APPLE_OUTAGE` in `gpui-package-mac.mjs`: a missing timestamp, `NSURLErrorDomain`, `HTTP status code: 5xx`, or a ticket not found yet). Any other failure, such as a wrong identity or a rejected app, fails at once, and a rejected app prints Apple's log.
- The packagers sign each updater file with `minisign -S -t version:<v>` when `TAURI_SIGNING_PRIVATE_KEY` (the key or its file, as the Tauri bundler took it) is set, and write the signature base64-encoded as `<file>.sig`, the form the feeds carry. The password goes to minisign on its input. The package job then checks each `.sig` with `minisign -V` against the public key in `crates/app/src/updater/verify.rs`, the one every installed copy trusts.
- `gpui-smoke.mjs` copies the probe plugin into the throwaway data folder, reads the app's output through pipes and stops the app with its whole process tree. The smoke and check steps have limits of 5 to 10 minutes.

### The Windows installer

`renderNsisScript` in `scripts/gpui-package-common.mjs` writes the installer. It takes over what the Tauri app's installer made, so an update from a Tauri install replaces it with no second copy:

| | Where |
|---|---|
| Folder | `%LOCALAPPDATA%\godspeed`, or the folder in `HKCU\Software\bayshores\godspeed` (the Tauri installer let a learner pick one) |
| Uninstall entry | `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\godspeed`, uninstaller `uninstall.exe` |
| Shortcuts | `godspeed.lnk` in the Start menu and on the desktop, made on a fresh install; an update keeps the learner's |

- It takes `/P` (passive), `/UPDATE` and `/R` (start the app when done), the flags the Tauri updater and this app's updater pass, and waits up to 15 s each for `godspeed.exe`, the Tauri server and `pdfium.dll` to be let go, since an updater starts it and then quits.
- In a folder that holds `godspeed-server.exe` (only a Tauri install does), it deletes that file and the `ui` and `pdfjs-dist` folders before copying.
- A fresh install runs the embedded WebView2 bootstrapper when no WebView2 is installed (plugin and demo pages need it); a failure there is noted and the install goes on.
- `crates/shell/nsis/hooks.nsh` removes an Electron install first, as the Tauri installer did.
- The uninstaller removes only the files and folders the installer staged, then the folder if it is empty, since the folder may be one the learner picked.

### Download names

`assetPlan` in `scripts/release-assets.mjs` names the downloads; the packagers read it, so the README and the website's links stay the same.

| Download | Made by |
|---|---|
| `godspeed-mac-apple-silicon.dmg` | `gpui-package-mac.mjs` |
| `godspeed-mac-apple-silicon.app.tar.gz` | `gpui-package-mac.mjs`, a tar of the stapled `godspeed.app` |
| `godspeed-mac-intel.dmg` | `gpui-package-mac.mjs --arch x64` |
| `godspeed-mac-intel.app.tar.gz` | `gpui-package-mac.mjs --arch x64` |
| `godspeed-windows-x64-setup.exe` | `gpui-package-win.mjs` |
| `godspeed-linux-x64.AppImage` | `gpui-package-linux.mjs` |
| `godspeed-linux-x64.deb` | `gpui-package-linux.mjs` |
| `godspeed-<v>-arm64-mac.zip` | `gpui-package-mac.mjs`, `ditto -c -k --sequesterRsrc --keepParent` of the stapled `godspeed.app` |

The zip keeps symlinks, signatures and the notarization ticket.

### Local builds

- Mac: `cargo build --release -p gs-app`, then `node scripts/gpui-package-mac.mjs --skip-notarize` for an app with an ad-hoc signature (or the Developer ID one when `APPLE_SIGNING_IDENTITY` is set) in `target/gpui-package/godspeed.app`. Without `--skip-notarize`, an identity and the three notary variables make the notarized downloads.
- Windows or Linux: steps 1 to 4, then steps 7 and 8. Windows needs NSIS, both need minisign only to sign updates.
- Only the agent pane that moves `main` installs a build or quits the installed godspeed. A test or QA run starts its own copy of the app, since a test run in another pane once quit the app in the middle of a QA run.

## CI

`.github/workflows/ci.yml` runs on a push to any branch and on pull requests. `quality` runs every time, because `main` takes a commit only after it passed ([checks.md](checks.md)), except on a push to `main` of a commit it already passed on. `desktop` and `window` run on `main`, on pull requests and in a run started by hand (`gh workflow run ci.yml -R bayshores/godspeed --ref <branch>`), and not for a change to only `docs/**` and `README.md`.

- `quality` (Ubuntu 24.04): fetches the model and ONNX Runtime, runs `npm run check` (typecheck, tests, knip, then cargo test, clippy and cargo machete) and the skill's Python tests. Its tests, typecheck and clippy leave out the deprecated React screens and Tauri shell ([checks.md](checks.md#the-old-app)).
- `desktop` (Windows, Ubuntu 22.04 container): builds the gpui app and runs clippy on it.
- `window` (macOS 15): the gpui app's tests and its layout check (`cargo test -p gs-app`).
- `release-cache`: on a push to main, starts a release rehearsal on main when the release caches are stale or missing (see [Build caches](#build-caches)).

The Ubuntu job keeps the downloaded Linux packages in the cache, because the runner's package mirror is sometimes very slow. When that cache is missing or out of date, each Ubuntu 22.04 container download gets three tries of 5 minutes, each on a new connection, so one slow connection does not hold the job until its limit. Only runs on `main` save caches; other branches and pull requests restore them.

## Release workflow

`.github/workflows/release.yml` has two modes.

### Manual run (rehearsal)

Start it from **Run workflow**. A weekly scheduled run and the CI `release-cache` job start one on main too. It builds all four apps without Apple signing (the Mac apps get an ad-hoc signature), signs the updater files with a throwaway key made in the run the way the release key was (encrypted with a password given on stdin, passed in base64 as `TAURI_SIGNING_PRIVATE_KEY`) and checks each signature with its public key, and saves `dist/` and the four feeds as workflow artifacts for 7 days. It never creates or uploads to a release, and the verify job is skipped. Input `staging_percentage` (default `10`) sets the share written into the rehearsal's `latest-mac.yml`.

### Tag push

Push tag `v<package.json version>`.

1. `quality` checks the tag matches `package.json`, then runs `npm run check`.
2. `draft` makes or reuses a **single draft release** with the alpha line, the download table and the notes from `src/shared/changelog.json`. A version with no notes, a published release or two matching releases fail it.
3. The four `package` jobs check every secret is set, then build, sign, notarize (Mac), start and check the app, and upload their downloads to the draft. The Mac jobs first import the Developer ID certificate (`MAC_CSC_LINK`) into a keychain the run makes.
4. The four `checks` jobs run the debug checks beside them: the gpui app's tests and self-test on every system.
5. `feeds` writes the four feeds from all downloads and uploads them.
6. `verify` checks the draft, read-only, after `quality`, `checks` and `feeds`.

The workflow never publishes. Uploads use `--clobber`, so a rerun replaces same-named assets.

### Build caches

A run can restore a cache saved on its own branch or tag, or on main. Only runs on main save one: a cache saved on a tag or on another branch is never restored by a release, and it would push main's out of the 10 GB. The Intel Mac and Windows `package` jobs restore the Rust cache a rehearsal on main saved, so a release compiles only the workspace crates instead of every dependency. The Apple chip Mac keeps no cache: most of its time is the app's release link, which no cache saves. Linux keeps none either: built from nothing it still finishes before the Macs. The release gates job and CI's Ubuntu job share a cache of the downloaded Linux packages.

| When the rehearsal on main runs | Why |
|---|---|
| A push to main changes `Cargo.lock`, a `Cargo.toml`, `rust-toolchain.toml` or `release.yml` | The cache key changes; CI's `release-cache` job starts it. |
| A push to main finds no Intel Mac or Windows release cache on main | GitHub deleted it, or it was never made (the first push after this setup); CI's `release-cache` job starts it, unless a rehearsal on main is running or started in the last 24 hours. All the caches need more than 10 GB, so a release cache is often pushed out; before a release, warm it as below. |
| Every Monday at 13:30 UTC | GitHub deletes caches unused for 7 days. |
| By hand, **Run workflow** on main | Whenever the cache is cold. |

The cache is cold when a release's `Swatinem/rust-cache` step says "No cache found", or when it restores an older key (the dependencies changed since the last rehearsal). The release still works; it is just slower, because every dependency compiles again, which cost the Intel Mac job about a quarter hour in the 0.6.84 runs (77 minutes cold, 62 warm). On Windows the app's own build is most of the time either way: warm, the 0.6.84 release took 84 minutes there, nearly all of it gs-app's fat LTO build in one codegen unit, and cold runs took 66 to 108. The Apple chip Mac took 28 minutes and Linux 26. To warm it, run the rehearsal on main (**Run workflow**) and wait for it to finish before pushing the tag. A cache download that stalls gives up after 5 minutes (`SEGMENT_DOWNLOAD_TIMEOUT_MINS` in `release.yml`) and the job goes on cold, instead of hanging until its time limit.

The repository has 10 GB of cache space, and its cache budget is $0. When the cache is full, GitHub deletes the caches used longest ago, so the release caches can be pushed out by CI's. Do not raise the limit without a budget: at a 20 GB limit the cache turned read-only at 10 GB and GitHub deleted nothing, so no run could save.

### Mac checks

On a tag push each Mac job checks its stapled app three ways, and the DMG's signature with `codesign --verify`. The Apple Silicon job also checks the app unzipped from the hand-over zip with `ditto -x -k`.

| Command | Proves |
|---|---|
| `codesign --verify --deep --strict --all-architectures -R "=<crates/shell/release/electron-requirement.txt>"` | The app meets the designated requirement of the published 0.5.51 Electron app, which Squirrel.Mac checks before swapping the app. |
| `spctl --assess --type execute` | Gatekeeper accepts it. |
| `xcrun stapler validate` | The notarization ticket is stapled. |

### Mac staging share

`MAC_STAGING_PERCENTAGE` near the top of `release.yml` is the share of Electron Macs `latest-mac.yml` offers the new app to. On a tag push it is `100`, which writes no field, so every Electron Mac is offered it.

### The verify job

`verify` runs only on tag pushes, after `quality` and `feeds`. It checks out the tagged revision without keeping credentials and runs `scripts/verify-release.ts`. GitHub lists drafts only to tokens with push access, so the job has `contents: write`. Every call is a GET, and only the two steps that read the API see the token.

It finds the draft whose tag is `v<version>` or the bare `<version>`. No match, two matches or an already published match fail; a bare-version match passes with a warning to rename it.

It checks `crates/shell/tauri.conf.json` still has the shape the names come from: product name, binary name, identifier, bundle targets, updater artifacts, `minimumSystemVersion` 14.0, the update endpoint, and a non-empty `pubkey`. Tauri installs check updates with that `pubkey` and endpoint, and a test in `tests/repo/gpui-package.test.ts` keeps the gpui app's updater (`DEFAULT_PUBKEY` and `DEFAULT_ENDPOINT` in `crates/app/src/updater/verify.rs`) on the same two.

It fails unless the draft holds exactly these twelve assets, each non-empty and fully uploaded:

| Asset | What it is |
|---|---|
| `godspeed-mac-apple-silicon.dmg` | Mac download, Apple Silicon |
| `godspeed-mac-intel.dmg` | Mac download, Intel |
| `godspeed-windows-x64-setup.exe` | Windows download, also the Windows update |
| `godspeed-linux-x64.AppImage` | Linux download, also its update |
| `godspeed-linux-x64.deb` | Linux download for Ubuntu and Debian, also its update |
| `godspeed-mac-apple-silicon.app.tar.gz` | Apple Silicon Mac update for Tauri installs |
| `godspeed-mac-intel.app.tar.gz` | Intel Mac update |
| `latest.json` | Tauri updater feed |
| `godspeed-<v>-arm64-mac.zip` | new Apple Silicon app for Electron installs |
| `latest-mac.yml` | Electron Mac feed, points at the zip |
| `latest.yml` | Electron Windows feed, points at 0.5.51 |
| `latest-linux.yml` | Electron Linux feed, points at 0.5.51 |

The five downloads carry no version in their names, so the README and website link to `releases/latest/download/<name>`.

It then downloads and checks the four feeds:

| Feed | Rules |
|---|---|
| `latest.json` | The version, a valid `pub_date`, exactly the keys `darwin-aarch64-app`, `darwin-x86_64-app`, `windows-x86_64-nsis`, `linux-x86_64-appimage` and `linux-x86_64-deb`. Each URL is `https://github.com/bayshores/godspeed/releases/download/v<v>/<asset>` for an asset the draft holds, and each signature is one the bundler wrote for this version. |
| `latest-mac.yml` | The version, zip first and DMG second, bare names only, sizes equal to the uploaded sizes, top-level `path` and `sha512` equal to the zip's, `minimumSystemVersion: 23.0.0`, and either no `stagingPercentage` or a whole number from 0 to 99. No other fields. |
| `latest.yml`, `latest-linux.yml` | Exactly the committed templates in `crates/shell/release/` plus `newApp: <v>`. The templates point only at `../v0.5.51/<file>`. |

### Reading a crash log

Mac release binaries ship without symbols, so a panic in `logs/main.log` lists raw addresses after a `load address` line. The panic's message, file and line stay readable. Each package job keeps the symbols for 90 days as artifact `symbols-<platform>`: a `.dSYM` on Mac, a `.pdb` on Windows. Linux binaries keep their symbols.

| Step | Command |
|---|---|
| 1. Download the artifact for that version and platform | `gh run download <run id> -n symbols-mac -R bayshores/godspeed` |
| 2. Find the symbol file | `find . -path '*DWARF*' -type f` |
| 3. Turn the addresses into names | `atos -o <that file> -l <load address> <address> <address> ...` |

## Secrets

Add these under the repository's **Settings → Secrets and variables → Actions**. The workflow gives each to the step that needs it under the name in the second column. The names are the ones the Tauri bundler read; the gpui packagers read the same ones.

| Secret | Passed as | Value |
|---|---|---|
| `MAC_CSC_LINK` | `APPLE_CERTIFICATE` (the keychain step) | the Developer ID Application `.p12` with its private key, base64 |
| `MAC_CSC_KEY_PASSWORD` | `APPLE_CERTIFICATE_PASSWORD` (the keychain step) | that `.p12`'s password |
| `APPLE_SIGNING_IDENTITY` | `APPLE_SIGNING_IDENTITY` | `Developer ID Application: <name> (TM8Y622C8X)` |
| `APPLE_ID` | `APPLE_ID` | the Apple ID that notarizes |
| `APPLE_APP_SPECIFIC_PASSWORD` | `APPLE_PASSWORD` | an app-specific password for that Apple ID |
| `APPLE_TEAM_ID` | `APPLE_TEAM_ID` | `TM8Y622C8X` |
| `TAURI_SIGNING_PRIVATE_KEY` | `TAURI_SIGNING_PRIVATE_KEY` | the update signing key (`npx tauri signer generate`) |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | its password |

- The update key's public half is `plugins.updater.pubkey` in `crates/shell/tauri.conf.json` and `DEFAULT_PUBKEY` in `crates/app/src/updater/verify.rs`.
- A tag push checks every secret is set before building. The Mac packager also refuses to sign with an identity and skip notarizing unless told `--skip-notarize`.
- GitHub's own `GITHUB_TOKEN` uploads to the draft. No other GitHub token is needed.
- Never commit a certificate, key or password.

## Release runbook

1. If the change touches `crates/app/src/updater`, `crates/app/src/older_apps.rs`, the packagers or the workflows, run the manual Desktop release workflow first.
2. Install the Windows and Linux artifacts by hand and open them. Check window buttons and dragging, the top bar at narrow widths, zoom, onboarding and the teacher's setup card, a lesson and resume, and a demo.
3. Read the `none:` rows of `docs/features.md`, then open the Home control of each row added or changed since the last release in the real app.
4. Bump `package.json` and the lockfile to the release version.
5. Add its notes to `src/shared/changelog.json`.
6. Run `npm run check`.
7. Push a matching `v...` tag.
8. Wait for all four package jobs, the feeds job and the verify job. If one fails, fix the cause and rerun the workflow on the tag. The gate rejects leftover assets.
9. The owner reads the draft, adds anything the notes still need, and publishes it.
10. Check the real update path from an installed older version.

## Electron installs

Electron godspeed ended at 0.5.51, on `main` at tag `v0.5.51`; its own code teaches Electron installs to hand over. Every release still publishes the Electron feeds below, so older Electron installs find the new app.

### How an Electron Mac moves

1. electron-updater reads the latest release's `latest-mac.yml`, checks `version` is newer, and compares `minimumSystemVersion` with `os.release()`, the Darwin version.
2. It keeps files whose name contains `arm64`, downloads the `.zip` and checks its sha512.
3. Squirrel.Mac unzips it, finds the `.app` whose bundle id matches, and checks its signature against the running app's designated requirement.
4. ShipIt swaps the bundle on quit (or on Restart now) and relaunches it.

The app passes because it keeps bundle id `com.bayshores.godspeed`, executable name `godspeed` and the Developer ID Application certificate of team `TM8Y622C8X`. `crates/shell/release/electron-requirement.txt` holds the requirement text after `designated => ` in `codesign -d -r- godspeed.app`, read from the published Electron app. Electron godspeed never ran on Intel Macs, so `mac-intel` has no zip.

`stagingPercentage` works per install: electron-updater compares a random id stored in `<userData>/.updaterId` with the percentage. No field means every Mac.

### Moving Electron Macs in steps

To hold a release back to a share of Electron Macs, rewrite its feed:

```sh
gh release download v<version> -R bayshores/godspeed -p latest-mac.yml -D feed
node scripts/release-feeds.mjs feed --mac-staging 50 --mac-only
gh release upload v<version> feed/latest-mac.yml --clobber -R bayshores/godspeed
```

`--mac-only` rewrites only the share in `latest-mac.yml`. `--mac-staging 100` drops the field (every Mac). `latest.json` has no share, because it updates only Tauri and gpui installs.

### Rollback

- Squirrel.Mac refuses a new app whose signature does not meet the old app's requirement and keeps the Electron app. Fix it and release again.
- To stop Electron Macs moving, run the commands above with `--mac-staging 0`. electron-updater then offers the new app to no Electron Mac. Fix forward.
- If a release is bad, turn its GitHub release back into a draft or mark it pre-release. `releases/latest` then points at the release before it, so no more installs update into it.
- Installs that already moved get a fixed version through the app's updater; no updater goes back to an older version.
- If the gpui app cannot start at all, people reinstall Tauri 0.6.83 from its release page. It reads the same data folder (no data file's schema changed since), and `<userData>/data-backup-<v>` holds the copy the gpui app made before it first opened the folder (`crates/app/src/older_apps.rs`). The copy keeps read-only files and links as they were. It runs before the first window, and its log says when it starts and how long it took (3.2 GB took 16 s on Windows). From 0.5.51 on, the same name holds the copy the Tauri app made before the Electron switch.

### The last Electron release (0.5.51)

0.5.51 has three notices for the hand-over.

Macs on macOS 12 and 13 stay on 0.5.51. The new `latest-mac.yml` says `minimumSystemVersion: 23.0.0` (Darwin for macOS 14), so electron-updater reports no update there. 0.5.51 tells them once per launch, after the startup update check, with an OK button: "This Mac will not get new versions of godspeed. The next version needs macOS 14 or newer. This version keeps working." `LSMinimumSystemVersion` 14.0 stops the new app opening there if someone copies it by hand.

Windows and Linux installs get a download link, because the new app cannot install over an Electron install.

- Each release publishes `latest.yml` and `latest-linux.yml` that still describe 0.5.51, plus `newApp: <new version>`.
- Each `url` there is `../v0.5.51/<name>`, which electron-updater's GitHub provider resolves into the 0.5.51 release.
- Older Electron installs update to 0.5.51 as usual. 0.5.51 then sees its own version, reads `newApp`, and shows once per launch "A new godspeed is ready." with Download (opens the latest release page) and Later.
- The templates are `crates/shell/release/legacy-latest.yml` and `legacy-latest-linux.yml`, made once from 0.5.51's own feeds.
- On Windows, the installer's NSIS hook (`crates/shell/nsis/hooks.nsh`) removes the Electron copy first ([tauri-shell/config-files.md](tauri-shell/config-files.md#nsis-hook)).

When the new app is open, 0.5.51 does not start. The Tauri app and the gpui app write their pid to `<userData>/shell.pid` while running. Before starting its server, 0.5.51 checks that pid; if it still runs, it says "A newer godspeed is already open. Quit it first." and quits without touching data. The other way round, the gpui app does not start while 0.5.51 runs on the same folder (Chromium's `SingletonSocket` answers on the Mac and Linux, its `lockfile` is held on Windows); it prints "The old godspeed is still open. Quit it, then open godspeed again." to its error output, shows no window, and quits before touching the folder.
