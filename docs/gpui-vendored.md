# The vendored gpui

The app in `crates/app` is built with GPUI Kit (`gpui-kit` in `Cargo.toml`), which pins gpui as `gpui-pre`. The app uses a patched copy of that crate in `vendor/gpui-pre`, because stock gpui cannot draw a part of the window scaled or faded as one, and the app needs both. It also uses a patched copy of gpui's scheduler, `gpui-pre-scheduler`, in `vendor/gpui-pre-scheduler`, because the stock test scheduler can deadlock a test while its app shuts down. And it uses a patched copy of GPUI Kit's own base crate, `gpui-base`, in `vendor/gpui-base`, because its text view fades a streamed reply in only whole or word by word, and the chat shows a reply letter by letter.

| What | Where |
|---|---|
| The copies | `vendor/gpui-pre` and `vendor/gpui-pre-scheduler`, each at 0.3.14, and `vendor/gpui-base` at 0.11.0: each crate as crates.io ships it, then the patch. The gpui examples are left out to keep the repo small, all but the one picture a gpui test reads. |
| Where the build takes them | `[patch.crates-io]` in the workspace `Cargo.toml`. Every GPUI Kit crate builds against the copies. |
| What changed and why | Each copy's `NOTICE-MODIFICATIONS.md`. Each change in the code is marked `Modified for godspeed`. |
| The paint transform | Draws an element and its children scaled and shifted without changing the layout: the page magnifier, and a key squeezed as it is pressed (`kit/glass.rs`). |
| Public element opacity | `Window::with_element_opacity` is public, so an element can fade everything it draws as one: the page receding behind a dialog (`kit/backdrop.rs`). |
| Fading text keeps its shaping | Colors that differ only in alpha do not split gpui's shaping runs (`vendor/gpui-pre/src/text_system.rs`), so letters fading in one by one keep their kerning and their places. |
| The letter reveal | A streamed reply's letters show one after another at a steady pace, each fading in, with a caret after the last one and the last word held until it is whole, and hurry once something comes after them, telling when all have begun to show (`TextViewMotion::with_letter_pace`, `TextViewState::set_writing`, `TextViewState::hurry`). The teacher's text in the chat uses it (`reading/teacher_text.rs`). |
| The scheduler's lock order | The test scheduler takes its two locks in one order everywhere, so a test whose tokio work wakes a gpui task while the app shuts down no longer hangs. Zed's own fix, kept until GPUI Kit moves to a gpui-pre that has it. |
| Their tests | `cargo test -p gpui-pre --lib` and `cargo test -p gpui-pre-scheduler --lib`; `npm run rust:check` runs the patches' own: `cargo test -p gpui-pre --lib -- paint_transform shapes_as_one`, the scheduler's deadlock test by its exact name, which fails the check unless exactly that one test ran and passed, and `node scripts/test-gpui-base-patch.mjs`. Cargo does not test `gpui-base` in place, as it has test-only dependencies and is not a workspace member, so that script tests a copy of it with GPUI Kit's own text view tests. |
| What the repo checks leave out | The workspace `exclude`s all three, so `cargo test --workspace` and clippy treat them as dependencies. The checks that read prose (comments, removed things, doc paths) skip `vendor/`, by `isOwn` in `tests/repo/repo-source.ts`. |

## Updating GPUI Kit

A GPUI Kit of another version no longer matches the `gpui-base` copy, and one that pins another gpui-pre version no longer matches the gpui copies. Cargo then builds the crates.io crates in their place and only warns that a patch "was not used", so the stock scheduler, deadlock included, would come back unseen. The vendor audit (`tests/repo/vendor-gpui-patch.test.ts`) fails instead: it requires every crate in `vendor/` to have a `Cargo.lock` entry with no `source =` line. Redo the copies with the steps below, for each crate whose version moved.

1. Find the new version: `cargo tree -p gpui-kit -i gpui-pre` (or `-i gpui-base`) after bumping `gpui-kit`, or the Kit's own `Cargo.toml`.
2. Save the patch: `git diff <the commit "Vendor <crate> <old version> unchanged"> HEAD -- vendor/<crate> > /tmp/<crate>.patch`.
3. Replace the copy with the new crate unchanged: copy `~/.cargo/registry/src/index.crates.io-*/<crate>-<version>` over `vendor/<crate>` (leave out `.cargo-ok`) and commit it on its own, as "Vendor <crate> <version> unchanged".
4. Apply the patch: `git apply --3way /tmp/<crate>.patch`, fix what no longer applies by the table in its `NOTICE-MODIFICATIONS.md`, and commit. A new `gpui-pre-scheduler` whose `block_until` already reads `timeout_ticks` before it locks `rng` has Zed's fix: delete `vendor/gpui-pre-scheduler`, its `[patch.crates-io]` line, its `exclude` entry, its entry in `CRATES` in `tests/repo/vendor-gpui-patch.test.ts`, and its rows here and in `package.json`'s `rust:check`.
5. Run `node scripts/heavy.mjs "cargo test -p gpui-pre --lib -- paint_transform shapes_as_one && cargo test -p gpui-pre-scheduler --lib && node scripts/test-gpui-base-patch.mjs"`, then the magnifier and reveal checks in `crates/app` (`node scripts/heavy.mjs "cargo test -p gs-app magnif a_streamed_reply"`).
