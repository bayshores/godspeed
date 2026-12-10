# The vendored gpui

The app in `crates/app` is built with GPUI Kit (`gpui-kit` in `Cargo.toml`), which pins gpui as `gpui-pre`. The app uses a patched copy of that crate in `vendor/gpui-pre`, because stock gpui cannot draw a part of the window scaled or faded as one, and the app needs both.

| What | Where |
|---|---|
| The copy | `vendor/gpui-pre`: gpui-pre 0.3.14 as crates.io ships it, then the patch. Its examples are left out to keep the repo small, all but the one picture a gpui test reads. |
| Where the build takes it | `[patch.crates-io]` in the workspace `Cargo.toml`. Every GPUI Kit crate builds against the copy. |
| What changed and why | `vendor/gpui-pre/NOTICE-MODIFICATIONS.md`. Each change in the code is marked `Modified for godspeed`. |
| The paint transform | Draws an element and its children scaled and shifted without changing the layout: the page magnifier, and a key squeezed as it is pressed (`kit/glass.rs`). |
| Public element opacity | `Window::with_element_opacity` is public, so an element can fade everything it draws as one: the page receding behind a dialog (`kit/backdrop.rs`). |
| Its tests | `cargo test -p gpui-pre --lib`; `npm run rust:check` runs the patch's own, `cargo test -p gpui-pre --lib paint_transform`. |
| What the repo checks leave out | The workspace `exclude`s it, so `cargo test --workspace` and clippy treat it as a dependency. The comment check skips `vendor/`. |

## Updating GPUI Kit

A GPUI Kit that pins another gpui-pre version no longer matches the copy, so `cargo` fails to resolve until the copy is redone.

1. Find the new version: `cargo tree -p gpui-kit -i gpui-pre` after bumping `gpui-kit`, or the Kit's own `Cargo.toml`.
2. Save the patch: `git diff <the commit "Vendor gpui-pre 0.3.14 unchanged"> HEAD -- vendor/gpui-pre > /tmp/gpui.patch`.
3. Replace the copy with the new crate unchanged: copy `~/.cargo/registry/src/index.crates.io-*/gpui-pre-<version>` over `vendor/gpui-pre` (leave out `.cargo-ok`) and commit it on its own, as "Vendor gpui-pre <version> unchanged".
4. Apply the patch: `git apply --3way /tmp/gpui.patch`, fix what no longer applies by the table in `NOTICE-MODIFICATIONS.md`, and commit.
5. Run `node scripts/heavy.mjs "cargo test -p gpui-pre --lib paint_transform"`, then the magnifier checks in `crates/app` (`node scripts/heavy.mjs "cargo test -p gs-app magnif"`).
