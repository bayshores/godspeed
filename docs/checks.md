# Code checks

What stops messy code, when each check runs, and how a change reaches `main`. Read before landing a branch, adding a check or adding an exception.

A rule that is only written down gets broken. A kind of mistake is stopped by a check in `npm run check`, so each row below names the check, not the rule. The checks cover the gpui app, the Rust crates, the scripts and the repo itself, and leave out the old app (below).

## The old app

The deprecated React screens and the Tauri shell are the old app: `src/`, `tests/frontend`, `tests/shared`, `tests/perf`, the test files at the top of `tests/`, `vite.config.ts` and `crates/shell`. The set is written in five places, and a change to it changes all five: the `npm test` globs and `--exclude gs-shell` in `package.json`, `tsconfig.check.json`, `OLD_APP` in `tests/repo/repo-source.ts`, and the ignores in `eslint.config.mjs`, which nothing runs.

- These leave the old app out: `npm test`, the typecheck, cargo test and clippy in `rust:check`, `comment-names` and `copies`.
- These still read its files, so a change there can still fail them. knip must read the React code, or the packages and helpers only React uses would count as unused. cargo machete reads every crate's manifest. `file-size`, `system-launch`, `ignored-writes` and `rust-pub-used` read all Rust, the shell's too, which still ships. `gone-things` and `doc-paths` read every file, as a removed word or a dead path is wrong anywhere.
- The Tauri shell is checked only at release, until releases ship the gpui app. The release workflow's `checks` job runs its tests on both Macs, Windows and Linux, its screens test and lint on the Apple chip Mac, and its lint on Windows. Its gates job (`quality`) lints it on Linux with `npm run rust:check:shell`.
- The React checks moved to `tests/frontend`, where nothing runs them. Their lists stay in `tests/repo/exceptions/` (`core-tests-reach-inside`, `css-unused`, `own-headings`, `small-labels`), still guarded by the ratchet.
- ESLint's rules (`eslint.config.mjs`) all cover the React screens, so `npm run check` and the git hooks no longer run `npm run lint`. The script and its config stay, beside the moved React tests, until the React app is deleted. `tsc` still parses the kept TypeScript.
- A debug build of the shell warns that `tauri-plugin-single-instance` is unused: the shell uses it only in release builds (`crates/shell/src/main.rs`), so it stays.

## When the checks run

| When | What runs | Can an agent skip it |
|---|---|---|
| `git commit` and `git push` | `npm run check:fast`, about 15 seconds: typecheck, dead code and the repo checks in `tests/repo`. | Yes (`--no-verify`). It is an early warning, not the gate. |
| A push of any branch to GitHub | CI's `quality` job: `npm run check` and the skill's tests, about 8 minutes. | No. |
| A push to `main` | GitHub's rule "main takes checked commits" refuses a commit until `quality` has passed on it. CI's run on `main` then leaves `quality` out when another run already passed it on that commit (the "What changed" job looks it up, and a failed lookup runs it), since the rule took the commit for that pass. | No. |

The hooks are the files in `.githooks`. `npm install` points git at them for every worktree. They are read from the main checkout's files, so a change to a hook works once that checkout has the commit. `post-checkout` is no check: it gives a new worktree a warm build ([development.md](development.md), `warm-worktree.mjs`). In a checkout where it never ran, run `node scripts/install-hooks.mjs` once.

## Landing a change on main

1. Rebase the branch on `origin/main`, so `main` can move to it without a merge commit.
2. Run the tests of what you changed, each through `node scripts/heavy.mjs "<command>"` ([development.md](development.md#heavy-jobs-on-the-mac)). When anything under `crates/`, `Cargo.lock` or `rust-toolchain.toml` changed, also run the Mac-only part, which CI never checks on a branch (in a new worktree, run `node scripts/fetch-model.mjs` once first, since the search tests read `models/`) (the layout gate, the Apple-chip recordings of search and PDF, and the Mac's own code): `node scripts/heavy.mjs "cargo test -p gs-app -p gs-search -p gs-pdf && cargo clippy --workspace --exclude gs-shell --all-targets -- -D warnings && cargo clippy --workspace --exclude gs-shell --lib --bins -- -D warnings -D clippy::unwrap_used -D clippy::expect_used"`. The rest of `npm run check` runs in CI at step 5.
3. Have a fresh agent review the branch with [review.md](review.md) as its whole brief, and fix what it finds. The checks cannot see what it looks for.
4. Push the branch: `git push origin <branch>`.
5. Wait for CI on that commit (`--interval 60`: the default asks GitHub every 3 seconds and uses up the hourly request limit every pane shares): `gh run watch -R bayshores/godspeed --interval 60 --exit-status $(gh run list -R bayshores/godspeed --branch <branch> --limit 1 --json databaseId --jq '.[0].databaseId')`.
6. Move `main` to it: `git push origin <branch>:main`. GitHub refuses when `quality` has not passed on that exact commit, or when `main` moved since step 1 (go back to step 1).
7. CI then runs the slow jobs (`desktop`, `window`) on `main`, without `quality`, which already passed on that commit. Watch them too.

## What each check stops

| Kind of mess | Check | Where it is set |
|---|---|---|
| An unused variable or parameter | `npm run typecheck` | `tsconfig.json`, `tsconfig.check.json` |
| An unused file, export, type or npm package | `npm run deadcode` (knip) | `knip.json` |
| A function, constant or type written in two files, also with its names changed | `tests/repo/copies.test.ts` | the test |
| A name or file in a comment that does not exist, or history in a comment ("for now", "phase 2", "Wave D") | `tests/repo/comment-names.test.ts` | the test |
| A path in a doc that leads nowhere | `tests/repo/doc-paths.test.ts` | the test |
| A removed thing still named by one of its listed words in a comment, a doc, a test or a text | `tests/repo/gone-things.test.ts` | the test's `GONE` list: removing a feature adds its words |
| A value written in both languages that no longer matches | `tests/repo/rust-twins.test.ts` | the test |
| A teacher tool with no row in `docs/features.md`, a row naming a tool that is gone, a Home id no string in `crates/app/src` makes, or a Shown by file that is not a layout check | `tests/repo/features.test.ts` | the test |
| A Rust warning, `unsafe`, `dbg!`, `println!` | clippy with `-D warnings` | `Cargo.toml`, `[workspace.lints]` |
| An exception to a Rust lint without a reason, or one nothing needs any more (`#[allow]`) | clippy | `Cargo.toml`, `[workspace.lints]` |
| A Rust function over 100 lines, a block nested more than 6 deep, a result dropped with `.ok();` | clippy | `Cargo.toml`, `clippy.toml` |
| An `unwrap` or `expect` in Rust the app runs, other than an `expect` that cannot fail under `#[expect(clippy::expect_used, reason = "...")]` | clippy on the libraries and binaries only | `package.json`, `rust:check` |
| A bare task spawn, clock read, sleep or file write in Rust | clippy | `clippy.toml` |
| A Rust `pub` item whose name the code the app builds writes only where an item is defined or in a `pub use` | `tests/repo/rust-pub-used.test.ts` | the test |
| A Rust `pub` item that no other crate, and no test outside its crate's `src`, names along a path from the crate (`use gs_core::a::B`, `gs_core::a::b()`), through a macro the crate exports, or in the signature of an item it takes; where two items of the crate share a name, only a path to the item's own module counts. A crate with no library (the shell) is left out, because rustc already reports what a binary does not use | `tests/repo/rust-pub-used.test.ts` | the test |
| A `pub` line at the root of a binary (the shell's and the server's `main.rs`), which hides what is under it from rustc's dead code report | `tests/repo/rust-pub-used.test.ts` | the test |
| A Rust save or delete whose error is thrown away (`let _ =`, `.ok();`) | `tests/repo/ignored-writes.test.ts` | the test |
| A Rust file over 17,000 characters, about 500 lines | `tests/repo/file-size.test.ts` | `tests/repo/exceptions/file-size.json` |
| A link, file or folder handed to the system (`open`, `xdg-open`, `explorer`, `rundll32`, `open_url`) outside `crates/app/src/os/open.rs`, whose `start` keeps the command under tests so checks open no browser tab or window | `tests/repo/system-launch.test.ts` | `tests/repo/exceptions/system-launch.json` |
| An unused Rust dependency | `cargo machete` | `package.json`, `rust:check` |
| PDF tests silently skipped in CI because pdfium is missing | `crates/pdf/src/test_support.rs` | `.github/workflows/ci.yml`, `.github/workflows/release.yml` |
| A broken screen in the gpui app: a place or page state missing from the screen list, a control or text outside the window, two that overlap, a text cut off (drawn math counts as text; none is cut off in a formula's own sideways scroll or a box made with `kit::clipping`, which clips on purpose), a lit space tab reaching outside the space strip (rule 9), a control or text under a scrollbar while its region scrolls (rule 10), a control cut by the edge fade of a region that scrolls by less than two fade bands (rule 11), a control laid over a region it is not in (rule 12), a pop-up opened from a key in a bar that does not start at the bar's lower edge lined up with its key, or a hanging one whose key sits in no bar (rule 13), a pop-up drawn over the key that opened it (rule 14; a pop-up opened from a hidden anchor, as the space tab's menu and Lesson stats are, is measured at that anchor, not at the key the learner sees), a menu row of the wrong height or one lit as the menu opens, a page or Activity of the wrong width, choice tiles of one line at different heights, a hollow box without `reg_fills`, a control Tab cannot reach or cannot leave, or whose focus ring leaves the window, a page control that cannot scroll out from under a corner card, a move that breaks a rule or asks for frames at rest, or a place no control reaches | the app's layout gate, tests of `gs-app` on the Mac (`cargo test -p gs-app` in step 2 of landing and CI's `window` job on `main`; CI's Windows and Linux `desktop` jobs build and lint `gs-app`) | `crates/app/src/layout_check/screens.rs`, `crates/app/src/layout_check/rules.rs`, `crates/app/src/layout_check/tab_order.rs`, `crates/app/src/layout_check/motion.rs`, `crates/app/src/layout_check/reduced_motion.rs`, `crates/app/src/layout_check/reach.rs` |
| The gpui app spawning `claude`/`codex` directly outside `gs_services`/`gs_runtime` | `tests/repo/app-agent-boundary.test.ts` | the test |
| The Mac's reopen building the gpui app's window before startup has put on the look, which ends the app as it starts (the Mac asks an app to reopen before it has started when reopen is its first event, as when the Dock opens it from Show All Windows) | `a_reopen_before_startup_builds_no_window` in `crates/app/src/main.rs` | the test |
| The gpui app handing the Mac one big picture as the icon to save on the app, which logs a fault for each of the ten icon sizes and saves none of the small sharp-screen ones | `each_picked_icon_holds_every_size_a_mac_icon_has` in `crates/app/src/os/mac/app_icon.rs` | the test |
| A list of exceptions that grew | `tests/repo/ratchet.test.ts` | `tests/repo/exceptions/` |

## Exceptions

A check that must let something through reads it from a list, never from a comment that switches the check off.

- A list is a file in `tests/repo/exceptions/`: each name with its reason, or each name with a count.
- A list may only shrink. `tests/repo/ratchet.test.ts` compares every commit since the branch left `origin/main` with the commit before it, and fails on a new name or a higher count.
- To grow a list for a reason that holds, write one line in the message of the commit that grows it: `Ratchet: <list>, <reason>`. The list's name is its file name without `.json`.
- A check whose own cases are the list (`rust-twins`) is counted from its source, by the `COUNTED` table in the ratchet test.

## Adding a check

1. Fix the mistake, and write the check in the same change.
2. A check of the repo itself is a test in `tests/repo/`. Have it also run its own reader on a few lines of made-up text, so a reader that stops finding anything fails.
3. Mess already in the code that cannot be fixed in the same change goes in a list in `tests/repo/exceptions/`.
4. Add a row to "What each check stops", and remove the written rule from `AGENTS.md` that the check now enforces.
