# Development guide

How to set up, run and check godspeed, and where its files live. Read first if you work on godspeed itself.

## What godspeed is

A desktop learning app, written in Rust. Its screens are drawn natively with gpui (`crates/app`), over service crates that run in the same process (`crates/`). The only model is the learner's agent (Claude Code or Codex), which godspeed runs itself: each chat and background job is a session of its own. Chats and lessons belong to **spaces**; each space has its own files, deadlines and knowledge graph.

## Other docs

| Doc | Covers |
|---|---|
| [architecture/README.md](architecture/README.md) | The systems and how they talk, and the rules that always hold. |
| [plugins/README.md](plugins/README.md) | Writing a plugin: manifest, host tools, look, trying it, getting it listed. |
| [rust-server.md](rust-server.md) | The crates, rules every Rust module follows, locks, the app's process and its environment variables. |
| [gpui-vendored.md](gpui-vendored.md) | Updating GPUI Kit, and the vendored copy of gpui. |
| [desktop-release.md](desktop-release.md) | Builds, CI and releases on all three operating systems. |
| [teaching-methodology.md](teaching-methodology.md) | The theory of teaching the agent prompts are built from. |
| [keyboard.md](keyboard.md) | Keyboard shortcuts. |
| [features.md](features.md) | Every feature, the control that reaches it and who makes it; its rows and teacher tools are checked by `tests/repo/features.test.ts`. |
| [checks.md](checks.md) | Which check stops which kind of mess, when the checks run, how a change reaches `main`, the lists of exceptions. |
| [review.md](review.md) | The brief for the agent that reviews a branch before it lands: the kinds of mess no check can see. |
| [compaction-accounting.md](compaction-accounting.md) | How long lessons get shortened, the size meter, usage counts. |
| [tool-content-recovery.md](tool-content-recovery.md) | How broken LaTeX in tool calls is repaired for display. |
| `crates/agent/prompts/README.md` | How the agent prompts are put together. |

## Setup

You need Node, a Rust toolchain (`rust-toolchain.toml` pins it) and `cargo-machete` for the checks.

1. Run `npm install`.
2. Run `node scripts/fetch-model.mjs` to download the space-search model into `models/`.
3. On Linux, run `node scripts/fetch-onnxruntime.mjs` to download ONNX Runtime's library into `.stage/`. Search loads it at run time.

## Commands

| Command | What it does |
|---|---|
| `HEAVY_IDLE_MINUTES=0 node scripts/heavy.mjs "cargo run -p gs-app"` | Builds the debug app and opens it on `data/` in this folder (`LH_DATA_DIR` names another). A debug build keeps its godspeed folder inside the data folder, so it never touches `~/godspeed`. `HEAVY_IDLE_MINUTES=0` keeps the idle limit from stopping an app that sits out of sight or waits on a long agent turn. |
| `npm run check` | The done gate: typecheck, tests, deadcode and `rust:check`. CI's `quality` job runs it on Linux at every branch push. Its Mac-only part runs on the Mac before landing ([checks.md](checks.md)). |
| `npm run check:light` | `check` without `rust:check`: typecheck, tests and deadcode. CI's `quality` job runs it, and no cargo, for a branch that changes only `docs/**` and `README.md`. |
| `npm run check:fast` | The part of `check` that takes about 15 seconds: typecheck, deadcode and the repo checks in `tests/repo`. The git hooks run it at every commit and push. |
| `npm test` | The repo checks in `tests/repo` and the script tests in `tests/desktop` (node:test through tsx). |
| `npm run typecheck` | `tsc` over `scripts/`, `tests/repo`, `tests/desktop` and the calculator's source (`tsconfig.json`). Unused variables and parameters are errors. |
| `npm run deadcode` | knip: unused files, exports, types and npm packages. |
| `npm run rust:check` | `cargo test` over the workspace, which includes the app's tests and layout gate, the patch tests of the vendored gpui and its scheduler ([The vendored gpui](gpui-vendored.md)), clippy with `-D warnings` over the same crates (once more over the libraries and binaries with `unwrap` and `expect` refused), and `cargo machete`. |
| `npm run prune` | Deletes old build copies of godspeed's own crates in every worktree's `target`. Since Rust 1.100, cargo keeps each build of a crate in its own folder and never removes old ones (about 1.4 GB per rebuild of the app). Keeps the newest copy of each kind of build (the one cargo uses), removes an older copy only when nothing in it was written for a day, and skips a worktree where cargo is running. |
| `npm run agent:health` | Reads `LH_DATA_DIR` (or the OS application data folder) read-only and prints tool errors and timeouts by tool, tool calls before first words, recorded cache writes versus reads, and background job delivery lag. |

A change is done when `npm run check` passes in CI. It reaches `main` by the steps in [checks.md](checks.md).

## Heavy jobs on the Mac

Several agent panes share one Mac, and two heavy jobs at once have crashed it. `npm run check` and `npm run rust:check` take the lock themselves. Run every other cargo build or test through `node scripts/heavy.mjs "<command>"`. Heavy jobs then run one at a time across all panes and worktrees, in the order they asked.

| Rule | Why |
|---|---|
| While working, run only the tests of what you changed. | CI runs the full `npm run check` on every branch push, so a full run on the Mac only makes the other panes wait. |
| A waiting job prints the job it waits for: its command, folder and minutes. `readlink /tmp/godspeed-heavy.lock` shows the holder too. | So a pane sees what it waits for. |
| A lock is cleared once its holder and every process of its job's own group have ended. One taken by hand (`mkdir /tmp/godspeed-heavy.lock`) never is. | A crashed job blocks no one, and a cargo left running by a killed holder still counts. |
| A heavy job runs in a session of its own, with no terminal: it cannot ask for a password, and Ctrl-Z stops only the waiting script. A stopped waiter loses its turn. | Its whole job must stop together and outlive a killed holder. |
| A job is stuck when none of its processes starts or ends for 10 minutes while they use less than 5% of one core, or for 20 minutes whatever they use. `heavy.mjs` samples each of its processes into `$TMPDIR/heavy-stuck/<time>/`, stops the job, frees the lock and exits with 124. A job stopped this way counts as not run: run it again. When the job's shell had already ended by itself and only a process it left running is stuck, that process is stopped the same way, and the job keeps its own exit code. `HEAVY_IDLE_MINUTES=<minutes>` raises the limit for one job (the busy one is always twice the idle one), and `0` turns both off. What the job runs in another process group, as `timeout` does with its command, is counted and stopped with it while the job's own group runs. The limit holds only while `heavy.mjs` itself runs: if `heavy.mjs` alone is killed (`kill -9` on its process id), its job keeps the lock, unwatched, until the job ends. | A deadlocked test once sat at 0% CPU holding the lock until someone noticed, and every other pane waited. A test that looked every 10 milliseconds for a message that never came used 0.6% and sat for almost two hours. The slowest healthy test program takes about 8 minutes. |
| A job that can rightly wait a long time with next to no CPU of its own starts with `HEAVY_IDLE_MINUTES=0`, or with a limit longer than its longest wait. Examples: the app opened with `cargo run`, which draws nothing while its window is covered, minimized or on another Space; a QA run waiting on a real agent's turn; a cargo that waits on another cargo's file lock. | The limits cannot tell such a wait from a deadlock, and a job it stops counts as not run. |
| With less than 20 GB free, a job first runs `prune-builds.mjs` (`npm run prune`). | The disk filled once and killed a check. |
| Outside CI, `heavy.mjs` runs each job at lower CPU priority (`nice -n 10`) and defaults `CARGO_BUILD_JOBS` and `RUST_TEST_THREADS` to `6` unless already set. | Heavy builds and GPU tests otherwise take every core at normal priority and make other apps on the Mac sluggish. |
| Test pictures of `gs-app` are in `$TMPDIR/gs-app-pictures/<checkout>` when `GS_LAYOUT_PICTURES` is set. | Opt-in so local runs do not write gigabytes of PNGs; each worktree has its own folder, so pictures from two branches never mix. |
| To judge one look on every screen, run its test alone: `GS_LAYOUT_PICTURES=1 cargo test -p gs-app looks_sweep::look_fog_lightest_least_darkest` (the looks are listed in `crates/app/src/layout_check/looks.rs`). With `GS_LAYOUT_PICTURES` set, it writes `look-<look>-<screen>-1440.png` for four screens (the space page, an open chat, the Graph with a fact card, Settings Appearance), and one for every screen with a fault, listed or not, with `look-<look>-progress-<key>-<hovered or pressed>-1440.png` for a key that fails hovered or pressed. | The whole sweep is 12 looks; one is enough while changing a color. The layout rules run only in the first look, `look_fog_start_blue`. |

Release builds run on the target OS, not as cross-builds from macOS. See [desktop-release.md](desktop-release.md) for Windows and Linux packages and the release flow.

To import notes while testing, use the app: a space's linked folder or the sidebar's Add files, the Graph's Add files (Unsorted only), or a chat's `import_notes` tool. All extraction runs on the picked agent.

## Environment

- No model keys. The agent runs on the learner's own plan; Settings → Teacher picks the agent and its setup card signs it in, while the space page's Ask box sets the default model and reasoning effort and each chat picks its own.
- The one optional key is the learner's own Tavily key, entered in Settings → Teacher, under Web search, and kept in `data/search-key` (mode 0600, never in `settings.json`). With it the research job gets a `web_search` tool; without it the agent may use its own web search.
- Extraction batch size is fixed at 4096 tokens (`graph.extractionChunkTokens` in `factory_settings`). It is not a setting; a value in an old `settings.json` is ignored.
- The app's environment variables are in [rust-server.md](rust-server.md).

## Layout

| Folder | Holds |
|---|---|
| `crates/` | All Rust. `crates/app` is the app; the crate list is in [rust-server.md](rust-server.md). |
| `tests/` | The repo checks, the script tests, fixtures and the skill's Python tests. Rust tests sit in each crate. |
| `scripts/` | Download, build, package and release scripts. |
| `integrations/skills/godspeed/` | The godspeed skill. |
| `docs/` | These docs. Design files in `docs/design/`. |
| `data/` | Runtime state, ignored by git. |

### crates/app

| Path | Holds |
|---|---|
| `src/main.rs`, `src/start.rs` | The entry, and how the app starts: shown, hidden for `--self-test` and `--measure`, or as the terminal command (`chat`). |
| `src/route.rs` | The app's addresses and the places they lead to. |
| `src/frame/` | The window's root: the frame around the page of the place you are at. |
| `src/pages/` | Page state, with no look in it. |
| `src/kit/` | The widgets: behaviour, words and state. |
| `src/look/` | The look: tokens, fonts and moves. |
| `src/records/`, `src/derive/` | Typed views of the services' records, and the pure logic that works out what a page shows from them. |
| `src/bridge.rs` | The one way between the services and the screens. |
| `src/reading/`, `src/writing/`, `src/math/` | The teacher's text, the lesson's writing box with its calculator, and LaTeX drawing. |
| `src/browser/` | Plugin and demo pages, which run in the system's web view. |
| `src/terminal/` | The terminal command: a chat shown in the learner's terminal ([8.3](architecture/08.3-the-terminal-command.md)). |
| `src/os/`, `src/updater/`, `src/sound/` | Menus and other OS integrations, the updater, sounds. |
| `src/layout_check/`, `src/self_test/` | The layout check the tests run, and the self-test a built app runs. |
| `assets/`, `fonts/` | The sounds and icon pictures, and the font files, built into the app. |
| `package/` | What the packaging scripts ship or read: icons, the Windows installer hook, the Electron hand-over's feed templates. |

### tests

| Path | Holds |
|---|---|
| `tests/desktop/` | The release, packaging and build-folder scripts, and the Claude helper. |
| `tests/repo/` | Checks of the repo itself ([checks.md](checks.md)), with their lists of exceptions in `exceptions/`. |
| `tests/fixtures/` | Fixtures. `golden-data/` is a real data folder, never edited by hand. `released-chats/` holds chats and a space as release 0.6.87 saved them; its README says how to make it again. |
| `tests/skills/` | The skill's Python tests. |

### scripts

| Script | Does |
|---|---|
| `fetch-model.mjs` | Downloads the space-search embedding model into `models/`. |
| `fetch-pdfium.mjs` | Downloads pdfium's library for this OS into `.stage/`. |
| `fetch-onnxruntime.mjs` | Downloads ONNX Runtime's library into `.stage/` (Linux). |
| `fetch-library.mjs` | Shared download and checksum code for the two above. |
| `download.mjs` | Downloads one file for the scripts above, and tries again up to five times, for about two minutes, after a network error or a 429 or 5xx answer. |
| `make-icons.mjs` | Makes every other app icon file from `icon.icon`. Run it after changing the icon in Icon Composer and commit what it writes. See [The app icon](desktop-release.md#the-app-icon). |
| `compile-icon.mjs` | Compiles the Mac app icon into `.stage/Assets.car`. |
| `build-calc-bundle.mjs` | Builds the writing box's calculator script (`crates/app/src/writing/calc_bundle.ts` with the Compute Engine) into `calc_bundle.js.gz`, which the app embeds. Run it after changing the source or the engine's version and commit what it writes. |
| `install-hooks.mjs` | Points git at the hooks in `.githooks`, for every worktree. `npm install` runs it. |
| `prune-builds.mjs` | `npm run prune`, above. |
| `agent-health.mjs` | `npm run agent:health`, above. |
| `heavy.mjs` | Runs a heavy job only when no other runs on the Mac. See [Heavy jobs on the Mac](#heavy-jobs-on-the-mac). |
| `test-gpui-base-patch.mjs` | Runs the tests of the godspeed patch to GPUI Kit's base crate in `vendor/gpui-base`, in a copy cargo can test. `npm run rust:check` runs it. See [Updating GPUI Kit](gpui-vendored.md#updating-gpui-kit). |
| `warm-worktree.mjs` | Gives a new worktree an APFS clone of a warm `target/debug` (from a worktree with the same `Cargo.lock` if there is one, else the one whose `godspeed-app` was built last, never one cargo is building in), without what it would rebuild anyway (godspeed's own packages) and without any built program. Its first build then takes about 4 minutes instead of about 20. The `post-checkout` hook runs it during `git worktree add`, which takes up to a minute longer and prints what it copied. Mac only. |
| `worktree-builds.mjs` | The worktree list and the build folders cargo is using, for the two above. |
| `gpui-package-mac.mjs`, `gpui-package-win.mjs`, `gpui-package-linux.mjs`, `gpui-package-common.mjs` | Package the app into the downloads a release publishes. See [Build pipeline](desktop-release.md#build-pipeline). |
| `gpui-smoke.mjs` | Starts an installed app once with its self-test, to prove it runs. |
| `build-claude-helper.mjs` | Bundles the Claude helper (`crates/runtime/src/claude/claude-helper.mjs`) with the Agent SDK into one ESM file or a standalone Node SEA executable; the packagers run it. |
| `release-assets.mjs` | The download names (`assetPlan`), which the packagers read. |
| `release-feeds.mjs` | Writes the update feeds a release publishes. |
| `verify-release.ts` | The last check in the release workflow. |
| `layout-helper.mjs`, `layout-lessons.mjs`, `layout-jobs.mjs` | The stand-in Claude helper that plays made-up lessons, chats and jobs through godspeed's tools, the lessons it plays, and its fixed answers to godspeed's jobs. A debug build starts it when `LH_CLAUDE_HELPER` names it, as the app's self-test does. |

## Where to read about what

Each is described in [architecture/README.md](architecture/README.md), in the section named:

| Topic | Section |
|---|---|
| How godspeed runs the agent, its status and its setup card | 8.1 |
| Question tools, side questions, attachments, the plan tree | 5 |
| Background jobs and the wake pipeline | 5.4 and 5.1 |
| Compaction | 5, details in [compaction-accounting.md](compaction-accounting.md) |
| The knowledge graph and extraction | 6 |
| Spaces, linked folders, deadlines, source marks, problem lists | 6.1 and 6.4 to 6.6 |
| Interviews and mocks | 6.2 |
| Study sessions | 7 |

## Testing

| Command | Runs |
|---|---|
| `npm test` | `tests/repo` and `tests/desktop`. |
| `cargo test --workspace` (part of `npm run rust:check`) | Rust unit tests in each module and each crate's `tests/` folder. |
| `python3 -B -m unittest discover -s tests/skills -v` | The skill's Python tests. |

All tests are deterministic: no LLM, no network. Lessons and jobs run on a stand-in agent that plays a script per test (`gs_runtime::fake::FakeAgent`); web calls are stubbed.

- Golden cases: `crates/<crate>/tests/golden/*.json` hold recorded outputs; a Rust test beside each replays them (see `crates/base/tests/golden.rs`).
- Fixtures: an on-disk format change updates `tests/fixtures/golden-data/` in the same commit. Its README says how.

## Data

Everything under `data/` is plain JSON or JSONL, never tracked by git. Read these files freely; `search-key` is a secret, so don't share it. `LH_DATA_DIR` names another folder; an installed app keeps it in the OS application data folder.

| Path | Holds |
|---|---|
| `chats/` | Lesson records, one JSON file each, and an older build's Talk chat, kept as it was. `chats/<id>/` holds a lesson's attached PDFs. |
| `graph/` | The "No space" graph: `nodes.jsonl`, `chains.jsonl`, `sessions.jsonl`, `coverage.jsonl`, `topics.jsonl`, `sources.json`, `format.json`. |
| `spaces/<id>/` | `space.json`, `files/` (with `texts/` and `transcripts/`), `graph/`, `search/`, `cheat-sheets/` (an older godspeed's cheat sheets, each moved once into a file of its space and kept), `mocks/` (one file per mock). |
| `search/` | Search index for "No space" facts. |
| `jobs/` | One file per background job. |
| `prompts/` | System prompts the learner edited. |
| `models/` | The downloaded speech model. |
| `settings.json` | The settings record. Version 4 added `look` (the window's background and its darkness) and read it once from `appearance.background`, which stays as stored for an older app until the next save of Appearance. |
| `search-key` | Optional Tavily key (mode 0600). |
| `agent-notes.json` | Notes agents saved with `remember`. |
| `agent-rules.json` | Which teaching rules an agent saved. |
| `agent-actions.json` | The activity log. |
| `agent-folder.json` | The godspeed folder, and whether its notice was seen. |
| `reminders.json` | The day the last deadline reminder went out. |
| `godspeed-folder/` | A debug build's godspeed folder, so a dev run never touches `~/godspeed`. |

### Record versions

| Record | Current version | Where |
|---|---|---|
| Chat | 3 | `CURRENT_CHAT_VERSION`, `crates/core/src/contracts/chat.rs` |
| Space | 13 | `CURRENT_SPACE_VERSION`, `crates/core/src/contracts/space.rs` |
| Settings | 4 | `CURRENT_SETTINGS_VERSION`, `crates/core/src/records/settings.rs` |
| Graph family (`graph/format.json`) | 1 | `CURRENT_GRAPH_FORMAT_VERSION`, `crates/core/src/contracts/graph.rs` |

- Every write stamps the current version. A chat with no version reads as version 1.
- Older records are upgraded when read. For example, a record from before the rename to "space" may say `classId`, or live in `class.json` or a `classes/` folder, and a space closed before the rename to "close" says `archived: true`.
- A chat, space or graph stamped newer than the running build is refused on read, because a store never rewrites what it does not understand.
- The graph family's `format.json` is written with its first write.
