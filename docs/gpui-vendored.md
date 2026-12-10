# The vendored gpui

The app in `crates/app` is built with GPUI Kit (`gpui-kit` in `Cargo.toml`), which pins gpui as `gpui-pre`. The app uses a patched copy of that crate in `vendor/gpui-pre`, because stock gpui cannot draw a part of the window scaled or faded as one, and the app needs both. It also uses a patched copy of gpui's scheduler, `gpui-pre-scheduler`, in `vendor/gpui-pre-scheduler`, because the stock test scheduler can deadlock a test while its app shuts down.

| What | Where |
|---|---|
| The copies | `vendor/gpui-pre` and `vendor/gpui-pre-scheduler`: each crate at 0.3.14 as crates.io ships it, then the patch. The gpui examples are left out to keep the repo small, all but the one picture a gpui test reads. |
| Where the build takes them | `[patch.crates-io]` in the workspace `Cargo.toml`. Every GPUI Kit crate builds against the copies. |
| What changed and why | Each copy's `NOTICE-MODIFICATIONS.md`. Each change in the code is marked `Modified for godspeed`. |
| The paint transform | Draws an element and its children scaled and shifted without changing the layout: the page magnifier, and a key squeezed as it is pressed (`kit/glass.rs`). |
| Public element opacity | `Window::with_element_opacity` is public, so an element can fade everything it draws as one: the page receding behind a dialog (`kit/backdrop.rs`). |
| The scheduler's lock order | The test scheduler takes its two locks in one order everywhere, so a test whose tokio work wakes a gpui task while the app shuts down no longer hangs. Zed's own fix, kept until GPUI Kit moves to a gpui-pre that has it. |
| Their tests | `cargo test -p gpui-pre --lib` and `cargo test -p gpui-pre-scheduler --lib`; `npm run rust:check` runs the patches' own: `cargo test -p gpui-pre --lib paint_transform`, and the scheduler's deadlock test by its exact name, which fails the check unless exactly that one test ran and passed. |
| What the repo checks leave out | The workspace `exclude`s both, so `cargo test --workspace` and clippy treat them as dependencies. The comment check skips `vendor/`. |

## Updating GPUI Kit

A GPUI Kit that pins another gpui-pre version no longer matches the copies. Cargo then builds the crates.io crates in their place and only warns that a patch "was not used", so the stock scheduler, deadlock included, would come back unseen. The vendor audit (`tests/repo/vendor-gpui-patch.test.ts`) fails instead: it requires every crate in `vendor/` to have a `Cargo.lock` entry with no `source =` line. Redo the copies with the steps below, for `gpui-pre`, then for `gpui-pre-scheduler`.

1. Find the new version: `cargo tree -p gpui-kit -i gpui-pre` after bumping `gpui-kit`, or the Kit's own `Cargo.toml`.
2. Save the patch: `git diff <the commit "Vendor <crate> 0.3.14 unchanged"> HEAD -- vendor/<crate> > /tmp/<crate>.patch`.
3. Replace the copy with the new crate unchanged: copy `~/.cargo/registry/src/index.crates.io-*/<crate>-<version>` over `vendor/<crate>` (leave out `.cargo-ok`) and commit it on its own, as "Vendor <crate> <version> unchanged".
4. Apply the patch: `git apply --3way /tmp/<crate>.patch`, fix what no longer applies by the table in its `NOTICE-MODIFICATIONS.md`, and commit. A new `gpui-pre-scheduler` whose `block_until` already reads `timeout_ticks` before it locks `rng` has Zed's fix: delete `vendor/gpui-pre-scheduler`, its `[patch.crates-io]` line, its `exclude` entry, its entry in `CRATES` in `tests/repo/vendor-gpui-patch.test.ts`, and its rows here and in `package.json`'s `rust:check`.
5. Run `node scripts/heavy.mjs "cargo test -p gpui-pre --lib paint_transform && cargo test -p gpui-pre-scheduler --lib"`, then the magnifier checks in `crates/app` (`node scripts/heavy.mjs "cargo test -p gs-app magnif"`).
