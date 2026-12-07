# Code checks

What stops messy code, when each check runs, and how a change reaches `main`. Read before landing a branch, adding a check or adding an exception.

A rule that is only written down gets broken. A kind of mistake is stopped by a check in `npm run check`, so each row below names the check, not the rule. The checks cover the Rust crates, the scripts and the repo itself.

## When the checks run

| When | What runs | Can an agent skip it |
|---|---|---|
| `git commit` and `git push` | `npm run check:fast`, about 15 seconds: typecheck, dead code and the repo checks in `tests/repo`. | Yes (`--no-verify`). It is an early warning, not the gate. |
| A push of any branch to GitHub | CI's `quality` job: `npm run check` and the skill's tests, about 8 minutes. | No. |
| A push to `main` | GitHub's rule "main takes checked commits" refuses a commit until `quality` has passed on it. CI's run on `main` then leaves `quality` out when another run already passed it on that commit and `main` still holds a Rust quality cache (the "What changed" job looks both up, and a failed lookup or missing cache runs it), since the rule took the commit for that pass. | No. |

The hooks are the files in `.githooks`. `npm install` points git at them for every worktree. They are read from the main checkout's files, so a change to a hook works once that checkout has the commit. `post-checkout` is no check: it gives a new worktree a warm build ([development.md](development.md), `warm-worktree.mjs`). In a checkout where it never ran, run `node scripts/install-hooks.mjs` once.

## Landing a change on main

1. Rebase the branch on `origin/main`, so `main` can move to it without a merge commit.
2. Run the tests of what you changed, each through `node scripts/heavy.mjs "<command>"` ([development.md](development.md#heavy-jobs-on-the-mac)). When anything under `crates/`, `Cargo.lock` or `rust-toolchain.toml` changed, also run the Mac-only part, which CI never checks on a branch (in a new worktree, run `node scripts/fetch-model.mjs` once first, since the search tests read `models/`) (the layout gate, the Apple-chip recordings of search and PDF, and the Mac's own code): `node scripts/heavy.mjs "cargo test -p gs-app -p gs-search -p gs-pdf && cargo clippy --workspace --all-targets -- -D warnings && cargo clippy --workspace --lib --bins -- -D warnings -D clippy::unwrap_used -D clippy::expect_used"`. The rest of `npm run check` runs in CI at step 5.
3. Have a fresh agent review the branch with [review.md](review.md) as its whole brief, and fix what it finds. The checks cannot see what it looks for.
4. Push the branch: `git push origin <branch>`.
5. Wait for CI on that commit (`--interval 60`: the default asks GitHub every 3 seconds and uses up the hourly request limit every pane shares): `gh run watch -R bayshores/godspeed --interval 60 --exit-status $(gh run list -R bayshores/godspeed --branch <branch> --limit 1 --json databaseId --jq '.[0].databaseId')`.
6. Move `main` to it: `git push origin <branch>:main`. GitHub refuses when `quality` has not passed on that exact commit, or when `main` moved since step 1 (go back to step 1).
7. CI then runs the slow jobs (`desktop`, `window`) on `main`, without `quality`, which already passed on that commit. Watch them too.

## What each check stops

| Kind of mess | Check | Where it is set |
|---|---|---|
| An unused variable or parameter | `npm run typecheck` | `tsconfig.json` |
| An unused file, export, type or npm package | `npm run deadcode` (knip) | `knip.json` |
| A function, constant or type written in two files, also with its names changed | `tests/repo/copies.test.ts` | the test |
| A name or file in a comment that does not exist, or history in a comment ("for now", "phase 2", "Wave D") | `tests/repo/comment-names.test.ts` | the test |
| A path in a doc that leads nowhere | `tests/repo/doc-paths.test.ts` | the test |
| A removed thing still named by one of its listed words in a comment, a doc, a test or a text | `tests/repo/gone-things.test.ts` | the test's `GONE` list: removing a feature adds its words |
| A value written in both Rust and a script that no longer matches | `tests/repo/rust-twins.test.ts` | the test |
| A teacher tool with no row in `docs/features.md`, a row naming a tool that is gone, a Home id no string in `crates/app/src` makes, or a Shown by file that is not a layout check | `tests/repo/features.test.ts` | the test |
| A Rust warning, `unsafe`, `dbg!`, `println!` | clippy with `-D warnings` | `Cargo.toml`, `[workspace.lints]` |
| An exception to a Rust lint without a reason, or one nothing needs any more (`#[allow]`) | clippy | `Cargo.toml`, `[workspace.lints]` |
| A Rust function over 100 lines, a block nested more than 6 deep, a result dropped with `.ok();` | clippy | `Cargo.toml`, `clippy.toml` |
| An `unwrap` or `expect` in Rust the app runs, other than an `expect` that cannot fail under `#[expect(clippy::expect_used, reason = "...")]` | clippy on the libraries and binaries only | `package.json`, `rust:check` |
| A bare task spawn, clock read, sleep or file write in Rust | clippy | `clippy.toml` |
| A Rust `pub` item whose name the code the app builds writes only where an item is defined or in a `pub use` | `tests/repo/rust-pub-used.test.ts` | the test |
| A Rust `pub` item that no other crate, and no test outside its crate's `src`, names along a path from the crate (`use gs_core::a::B`, `gs_core::a::b()`), through a macro the crate exports, or in the signature of an item it takes; where two items of the crate share a name, only a path to the item's own module counts. A crate with no library (the app) is left out, because rustc already reports what a binary does not use | `tests/repo/rust-pub-used.test.ts` | `tests/repo/exceptions/rust-pub-used.json` |
| A `pub` line at the root of a binary (the app's `main.rs`), which hides what is under it from rustc's dead code report | `tests/repo/rust-pub-used.test.ts` | the test |
| A Rust save or delete whose error is thrown away (`let _ =`, `.ok();`) | `tests/repo/ignored-writes.test.ts` | the test |
| A Rust file over 17,000 characters, about 500 lines | `tests/repo/file-size.test.ts` | `tests/repo/exceptions/file-size.json` |
| A link, file or folder handed to the system (`open`, `xdg-open`, `explorer`, `rundll32`, `open_url`) outside `crates/app/src/os/open.rs`, whose `start` keeps the command under tests so checks open no browser tab or window | `tests/repo/system-launch.test.ts` | `tests/repo/exceptions/system-launch.json` |
| A direct `.start_window_move(` or `.titlebar_double_click(` call outside `crates/app/src/frame/window.rs` (every drag band goes through `frame::window::drags` on mouse-down), or a dead spot or clickable control that drags in the top bar, menu row, onboarding strip, or dialog strip | `tests/repo/window-drag.test.ts` and `crates/app/src/layout_check/window_drag.rs` | the tests |
| Top bar text, keycaps or inline inputs reading the unbounded page zoom ladder instead of the capped `1.0×..=1.25×` bar scale | `tests/repo/top-bar-zoom.test.ts` and `top_bar_stays_at_one_scale_across_zoom_steps` in `crates/app/src/layout_check/screens_top_bar.rs` | the tests |
| An unused Rust dependency | `cargo machete` | `package.json`, `rust:check` |
| PDF tests silently skipped in CI because pdfium is missing | `crates/pdf/src/test_support.rs` | `.github/workflows/ci.yml`, `.github/workflows/release.yml` |
| CI's `release-cache` job looking for a cache key the release no longer saves | `tests/desktop/verify-release.test.ts` | the test |
| A workflow setting `cache: npm` on `actions/setup-node` (saves ~210 MB on every branch and pushes Rust caches out of the 10 GB cap), or CI's `changes` job checking the wrong Rust quality cache key | `tests/desktop/verify-release.test.ts` | the test |
| A Rust file that reads `docs/` or `README.md`, which CI's `quality` job would miss on a change to the docs alone (it skips cargo there) | `tests/desktop/verify-release.test.ts` | the test |
| A test of the gpui app that fails only on Windows or Linux, found first by a release run | CI's `desktop` job runs `cargo test -p gs-app` on Windows and (under `xvfb-run`) on Linux | `tests/desktop/verify-release.test.ts` |
| A broken screen in the gpui app: a place or page state missing from the screen list, a control or text outside the window, two that overlap, a text cut off (drawn math counts as text; none is cut off in a formula's own sideways scroll or a box made with `kit::clipping`, which clips on purpose), a lit space tab reaching outside the space strip (rule 9), a control or text under a scrollbar while its region scrolls (rule 10), a control cut by the edge fade of a region that scrolls by less than two fade bands (rule 11), a control laid over a region it is not in (rule 12), a pop-up opened from a key in a bar that does not start at the bar's lower edge lined up with its key, or a hanging one whose key sits in no bar (rule 13), a pop-up drawn over the key that opened it (rule 14; a pop-up opened from a hidden anchor, as the space tab's menu and Lesson stats are, is measured at that anchor, not at the key the learner sees), unfolded plan cells of one row differing in top/bottom or step numbers jumping vertically or Plan map floating far from Hide plan and its cells (rule 15), a menu row of the wrong height or one lit as the menu opens, a page or Activity of the wrong width, choice tiles of one line at different heights, a hollow box without `reg_fills`, a control Tab cannot reach or cannot leave, or whose focus ring leaves the window, a page control that cannot scroll out from under a corner card, a move that breaks a rule or asks for frames at rest, or a place no control reaches | the app's layout gate, tests of `gs-app` on the Mac (`cargo test -p gs-app` in step 2 of landing and CI's `window` job on `main`; CI's Windows and Linux `desktop` jobs build, lint and test `gs-app`) | `crates/app/src/layout_check/screens.rs`, `crates/app/src/layout_check/rules.rs`, `crates/app/src/layout_check/tab_order.rs`, `crates/app/src/layout_check/motion.rs`, `crates/app/src/layout_check/reduced_motion.rs`, `crates/app/src/layout_check/reach.rs` |
| The gpui app spawning `claude`/`codex` directly outside `gs_services`/`gs_runtime` | `tests/repo/app-agent-boundary.test.ts` | the test |
| The Mac's reopen building the gpui app's window before startup has put on the look, which ends the app as it starts (the Mac asks an app to reopen before it has started when reopen is its first event, as when the Dock opens it from Show All Windows) | `a_reopen_before_startup_builds_no_window` in `crates/app/src/main.rs` | the test |
| The gpui app handing the Mac one big picture as the icon to save on the app, which logs a fault for each of the ten icon sizes and saves none of the small sharp-screen ones | `each_picked_icon_holds_every_size_a_mac_icon_has` in `crates/app/src/os/mac/app_icon.rs` | the test |
| A list of exceptions that grew | `tests/repo/ratchet.test.ts` | `tests/repo/exceptions/` |
| A scroll-frame trap in the gpui app: `PopupRegistry` scanning every entry before its `get_mut` fast path, an eager `menu::menu` or `menu::menu_headed` in a list row renderer, loop or iterator closure, a nested-loop `paint_quad` or `paint_rect` whose outermost loop is not wrapped in `paint_layer`, a `request_animation_frame` poll in `kit/placeholder.rs` or stepped `kit/pencil.rs` widgets, or a disconnected `scroll_perf` layout check | `tests/repo/gpui-scroll-perf.test.ts` | `tests/repo/exceptions/gpui-scroll-perf.json` |
| An un-deferred `Frame` navigation call (`go`, `complete_onboarding`, `study_topic`, `start_*_lesson`, or another method that calls `Frame::go` or `Frame::leave_previous`) inside `crates/app/src/pages/`, which panics with a re-entrant entity borrow when leaving or arriving on the active page | `tests/repo/page-frame-reentrancy.test.ts` | the test |
| A real-backend interactive UI regression in the gpui app: re-entrant `Write the mock` crash on Deadline detail, Knowledge Graph `pick_topic` flying off-center into empty space, blank homework PDF problem image in narrow strip mode beside the Document panel, or vertical clipping of a 2x2 matrix in a collapsed answered row | `crates/app/src/layout_check/screens_journey.rs` (`cargo test -p gs-app`) and `crates/app/src/self_test/journeys.rs` (`godspeed-app --self-test` in `scripts/gpui-smoke.mjs`) | the tests and release smoke test |
| An enabled interactive control in the gpui app smaller than the WCAG 2.2 AA `24×24 px` hit target or missing an AccessKit role (rule 17) | `accessibility` in `crates/app/src/layout_check/rules.rs` (checked on every screen via `check_frame_rules`) | `crates/app/src/layout_check/rules.rs` |
| A vendored `vendor/gpui-pre/src/` file carrying `Modified for godspeed` missing from `vendor/gpui-pre/NOTICE-MODIFICATIONS.md` (or a listed file whose marker or path is stale) | `tests/repo/vendor-gpui-patch.test.ts` | the test |
| A background helper (`pdf`, `research`, `extraction`) stalling behind a side-held quiz, invoking built-in shell/file tools (`Bash`, `Edit`, `Write`, `Read`, `Glob`, `Grep`), hiding its live status/Stop control or idle permission card from an idle lesson, disabling the right-strip Peek when only background work is running, or showing the chat title instead of the job subject in Activity | `a_finished_pdf_brief_delivers_as_a_side_turn_and_keeps_the_open_quiz` (`crates/services/src/jobs/jobs_tests.rs`), `pdf_reader_disallows_builtin_shell_and_file_tools` (`crates/agent/src/subagents/pdf_reader_tests.rs`), `researcher_disallows_builtin_shell_and_file_tools_but_keeps_web_search` (`crates/agent/src/subagents/researcher.rs`), `extractor_disallows_builtin_shell_and_file_tools` (`crates/agent/src/extraction/pipeline_tests.rs`), `activity_feed_attaches_the_job_subject_while_keeping_the_lesson_title` (`crates/services/src/jobs/observability.rs`), `background_only_enables_teacher_peek` (`crates/app/src/pages/activity.rs`), and `background_helper_and_idle_approval_pass_layout_and_peek` (`crates/app/src/layout_check/screens_approvals.rs`) | the tests |
| A GPUI `on_prepaint`, `on_children_prepainted`, `canvas` prepaint/paint, `Element::{request_layout, prepaint, paint}`, or helper called from them invoking `window.refresh()` or `cx.notify()` directly (which GPUI silently drops during draw phases, freezing `glide` boxes or leaving empty voids until mouse movement), an animation/reveal stalling without mouse input, an exiting overlay accepting clicks, or `layout_check::motion_qa` being disconnected | `tests/repo/gpui-prepaint-redraw.test.ts`, `glide_wakes_next_frame_on_expand_and_collapse` (`crates/app/src/motion/glide.rs`), `plan_toggle_wakes_next_frame_and_glides_without_extra_input` (`crates/app/src/layout_check/lesson_keys.rs`), and `crates/app/src/layout_check/motion_qa.rs` | the tests |
| A lecture recording or caption series swallowing an unrelated coursework series like homework (`HW1..7`) or discussions in `file_groups` | `lecture_captions_never_swallow_homework_or_discussion_series` (`crates/core/src/spaces/file_groups.rs`) | the test |
| An unrounded edge-anchored strip painted directly inside a rounded container in the gpui app, or any stray accent or image pixel poking outside a rounded card, figure, or desk slip corner on dark Graphite or light Paper | `tests/repo/rounded-edge-strips.test.ts` and `crates/app/src/layout_check/rounded_corners.rs` | the tests |
| Any of the six composed lesson prompts, context cards, tool descriptions, or tool parameter schemas telling the agent to run setup tools, search files, use `pdf` for ordinary space PDFs, or open a plot before writing its first words to the learner, sending off-map checks to `ask_user_question`, or both forbidding further tool calls and asking for `topic_done` | `crates/agent/tests/words_first.rs` | the test |
| A `KeyKind::Flat` control inside a top-bar or lit-tab module, a hover/open contrast inversion or invisible hover state on lit tabs, floating pop-ups, the Space Files filter clear button, or space-colored primary buttons on Dark Graphite or Paper Light, or an un-clamped lesson crumb tooltip | `tests/repo/lit-tab-keys.test.ts` and `crates/app/src/layout_check/hover_contrast.rs` | the tests |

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
