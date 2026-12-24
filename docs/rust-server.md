# The Rust crates

The app (`godspeed-app`) draws the screens and runs the services in one process; the service crates read and write the data files. Read "Rules for every module" before changing one. Data from earlier versions (including the Node server) keeps working; written files read the same byte for byte.

## Layout

All Rust lives in `crates/`, a Cargo workspace (`Cargo.toml` at repo root, toolchain pinned in `rust-toolchain.toml`). A crate uses only crates above it here; Cargo refuses a cycle. Packages are named `gs-<crate>`.

| Crate | Holds |
|---|---|
| `json` (gs-json) | `Json`: JSON with JS key order, JS number text, lone surrogates |
| `base` (gs-base) | JS-compatible text, character references, formulas and table rows as text, the words of a terminal's output, numbers, dates, regex, sorting, ids, hashes, app clock, paths, events, locks, the data folder's lock, atomic writes, the environment of started programs |
| `core` (gs-core) | pure logic: `contracts`, `records`, `messages`, `session`, `graph`, `spaces`, `study`, `vault`, `mocks` |
| `shell-rpc` (gs-shell-rpc) | `ShellLink`, the typed in-process channel through which the services ask the app's hidden web view to run a demo, show notifications, or update the macOS menu bar |
| `runtime` | the learner's Claude Code, Codex, and Antigravity as child processes: environment and login-shell PATH, process groups and job objects, `codex app-server`'s JSON-RPC (in godspeed's own Codex settings folder, with its own ChatGPT sign-in), `agy acp`'s JSON-RPC 2.0 with a per-session loopback Streamable HTTP MCP server, the bundled Claude helper's JSON lines, one event stream for all agents, the setup card's checks, signing in from godspeed, updating the agent the way it was installed, the model lists; knows nothing about lessons |
| `engine` | a lesson's turn and a background job on the learner's agent: the session, godspeed's tools, the record |
| `store` (gs-store) | every data file, read and written byte for byte as earlier versions did |
| `media` | image re-encoding, SVG to PNG, PNG fixes |
| `pdf` | pdfium on one thread: text, shape, search, page images |
| `files` | space files to text, linked folder walks, fingerprints |
| `search` | embedding model (ort), MiniSearch BM25+, fusion, index tables |
| `web` | web page to markdown, PDF downloads, plugin zips, godspeed's plugin list from GitHub |
| `transcribe` | recordings to captions with the ffmpeg and whisper installed on the computer |
| `agent` | prompts, lesson tools, file tools, background jobs, extraction |
| `services` | `App` (all the services' state) and the services |
| `app` (gs-app, binary `godspeed-app`) | godspeed's screens drawn natively with gpui. It starts the services in its own process on a tokio runtime and calls them directly, so no web server starts and no port opens. It holds the data folder's lock ([One app per data folder](#one-app-per-data-folder)). It starts on `LH_DATA_DIR` when set; installed, on the OS application data folder the Tauri app used (on the Mac `~/Library/Application Support/godspeed/data`); else on `data` in the folder it starts in. Installed and shown, it first copies a data folder an older app wrote to `data-backup-<version>` beside it, once, and writes `shell.pid` there for Electron 0.5.51 (`crates/app/src/older_apps.rs`). `--self-test` and `--measure` open its window hidden. Installed and opened outside a terminal (on Windows, any release, which has no console), it sends its stderr (prints, panics with their backtrace, the C++ runtime's abort line) to `logs/main.log` beside the data folder, on the Mac `~/Library/Application Support/godspeed/logs/main.log`, once it holds the folder; a start that finds the file over 5 MiB moves it to `main.old.log` first. A Windows release prints only to a caller that pipes its output, so `--self-test` or `--measure` typed in a terminal there shows nothing. |

## Rules for every module

### Records are `Json`, not structs

Data files and the records the services hand out are `gs_json::Json` (`Null | Bool | Num(f64) | Str | Arr | Obj`). `Obj` keeps JS key order (array-index keys ascending, then insertion order). Unknown fields survive a round trip.

- Index with `v["key"]`; a missing key is `Null`. Test with `truthy()`, build with `json!({...})`.
- `stringify`, `stringify_pretty(v, "\t")` and `parse` match `JSON.stringify` and `JSON.parse` exactly, number text included (`js_number`).

### Text is JS text

`String`s may hold lone UTF-16 halves as stand-ins (`gs_json::lone`). JSON output writes them as `\udxxx` like `JSON.stringify`; UTF-8 output writes U+FFFD.

Where JS counts UTF-16 units (stored offsets, the screens), use `gs_base::text`: `len16`, `slice16`, `last_index_of16`, `cmp16`, `trim` with JS whitespace, `pad_start`. Never `s.len()` for a JS `.length`.

A file name may keep "é" as an "e" and a separate accent. Compare a name with a name or a typed word in the form `gs_base::text::composed` gives, on both sides.

### Regexes are JS regexes

Use `gs_base::re::Re::new(pattern, flags)` with the pattern as the screens' JS writes it. It runs on UTF-16 units, so `.` and `\w` act like V8. Never use the `regex` crate.

### Numbers, dates, ids and sorting

| Need | Use |
|---|---|
| `Math.round`, `toFixed` (JS tie rule), base 36 | `num::math_round`, `num::to_fixed`, `num::base36` |
| ISO text, `Date.parse`, local time (`TZ`) | `time::iso`, `time::parse_date`, `time::local` |
| ids | `ids::uuid`, `ids::timed(prefix)` and friends, one per id shape |
| `localeCompare` | `locale::compare` (ICU, locale from `LC_ALL`, then `LC_MESSAGES`, then `LANG`) |
| `createHash` | `hash::sha256_text` |

### Time goes through the app clock

`clock::now_ms()` is the time in ms; `clock::sleep(ms)` waits a length of time and `clock::sleep_until(t)` for a time of day. When the computer's clock is set back, only the second waits longer. Tests move this clock (`GODSPEED_CONTRACT_NOW`, `GODSPEED_CONTRACT_CLOCK_FILE`); a real-time timer would miss the jump. `clippy.toml` refuses `SystemTime::now`, tokio's `sleep`, `sleep_until`, `interval` and `timeout`, `fs::write` and `stdout`. A repeating timer loops over `sleep`.

### Files

- Write only with `fsx::write_atomic`, `fsx::write_text_atomic`, `fsx::write_atomic_pair`, `fsx::write_atomic_batch` or `fsx::write_text_over`. Each writes temp file `<name>.tmp-<8 hex>`, then renames, like `write-file-atomic`. `write_atomic_pair` streams two files that go together, and `write_atomic_batch` stages any number of files before renaming any. `write_text_over` is for changing a file the learner owns (a note in their vault): its temp file starts as a copy of the old one, so the file keeps its permissions, its creation date (on a Mac and on Windows) and its Finder tags, and a link stays a link.
- A data file the app rewrites is read with `fsx::load_json`: one that is not valid JSON is kept as `<name>.corrupt-<ms>`, so the next save cannot replace it, and one that is there but cannot be read is an error, which stops the save. Only a missing file counts as empty. `fsx::read_json_or_set_aside` is the same for a read nothing is saved from (a list): there an unreadable file is logged and left out. `fsx::read_json` is only for a file the app does not rewrite (a plugin's `manifest.json`) or a read that must not rename (`list_mocks_unlocked`). Other unreadable records go aside with `fsx::set_aside_corrupt`.
- Error texts the agent or the log gets come from `fsx::node_error_message`, which spells libuv's messages as Node did (`ENOENT: no such file or directory, open '<path>'`). When the learner's own file action fails, the learner reads `fsx::plain_reason`, a short sentence with no error code.
- A file the app made and no longer needs (a failed write's temp file, a cache entry, a finished run's folder) goes with `fsx::remove_leftover`, which logs a failure with the caller's place. Any other delete returns its error or logs it.
- A one-time copy of learner data before a step that changes it (the Talk backup, the older apps' `data-backup-<version>`, the backup before the move of old cheat sheets into files) is made with `backup::write_backup`, which fills `<name>.partial` and renames it only when whole, and removes the `.partial` folder at once when a copy fails; `backup::has_backup` finds a whole one from any version.
- Resolve real paths and folder containment through `fsx::real_path`, `fsx::try_real_path`, `fsx::real_path_async`, and `fsx::is_path_inside_folder` (which drop Windows' `\\?\` long-path prefix), never raw `canonicalize`.
- Directory and file order must not depend on the file system. Sort explicitly.

### No globals

Everything lives in `App` (`crates/services/src/lib.rs`): `paths`, `events`, `locks`, `stores`, `pdf`, `search`, `agents`, `shell` and one state struct per service package. The app's screens and the agent's tools get `Arc<App>`. Service state is a field of its package's state struct, behind a `parking_lot::Mutex`.

### Events, errors and concurrency

- Emit with `app.events.emit(EventKind::X, json!({...}))`. Payload is the event minus `type`.
- A fallible function returns `Result<T, String>`, or a small error enum when callers match on kind. Code the app runs has no `unwrap`. An `expect` stays, under `#[expect(clippy::expect_used, reason = "...")]`, only on a call that cannot fail (a literal, compiled-in data). Setting a key on a `Json` value uses `Json::try_set` or `as_obj_mut()` so a non-object never panics.
- A service the screens call returns `Outcome<T>` (`crates/services/src/outcome.rs`): the refusal's text is what the learner reads.
- Start every task through `gs_base::tasks`: `detach(label, future)` for one nobody awaits (it prints `[label] task panicked: ...` if it panics), `spawn(label, future)` where the handle is awaited, stored or aborted, and `spawn_blocking(label, work)`. They use the current runtime, else the one `main` stored with `set_runtime`, so a task started from a plain `std::thread` (a thread the app starts itself) still runs, where `tokio::spawn` would panic. With no runtime at all `detach` logs `[label] no runtime` and returns, while `spawn` and `spawn_blocking` panic with that text, since they must hand back a handle; so code on a plain thread starts its tasks with `detach`. Clippy refuses `tokio::spawn`, `tokio::task::spawn`, `tokio::task::spawn_blocking` and `Handle::current` everywhere else (`clippy.toml`).
- Never hold a lock across `.await`. See [Locks](#locks).

### Tests

Every module gets unit tests.

Where output must equal the original TypeScript's (formatting, ranking, merging, texts), a golden case replays a recorded output. `crates/<crate>/tests/golden/<name>.json` holds the cases; a Rust test in `crates/<crate>/tests/` replays them (see `crates/base/tests/golden.rs`). The `.json` files are recordings, not hand-written; change one only when behaviour is meant to change.

### Style and done

- Short files with one job, short comments that say why, no history or phase notes in comments, no dead code.
- An item is `pub` only when another crate takes it, or a test outside its crate's `src` does (`crates/<crate>/tests/`, another crate's tests). Anything else is `pub(crate)` or private, so rustc reports it once nothing uses it. The app has no library, so rustc already reports what it does not use: there `pub(crate)` is the widest an item gets. Nothing at the root of a binary's `main.rs` is `pub`.
- No `unsafe`, except the app's `crates/app/src/os/mac/`, `crates/app/src/os/print/win.rs`, `crates/app/src/os/win_window.rs`, the Windows `redirect` in `crates/app/src/os/log_file.rs`, `destroy` in `crates/app/src/browser/gtk_host.rs` (Linux), `load_address` in `crates/base/src/crash.rs`, and `in_own_session` in `crates/runtime/src/process.rs`, each marked `expect(unsafe_code, reason = "...")`.
- Workspace dependencies are listed in root `Cargo.toml`. Indent with tabs.
- Done means `npm run rust:check` passes: cargo test, clippy with `-D warnings` (also over the libraries and binaries with `unwrap` and `expect` refused) and cargo-machete, over every crate. Remove an unused dependency; do not ignore it.

## What every module can use

- `gs_json`: `Json`, `Obj`, `json!`, `parse`, `stringify`, `stringify_pretty`, `js_number`, `quote`, `lone`.
- `gs_base`: `backup`, `base64`, `child_env`, `clock`, `config` (`Paths`, `GraphFiles`, `resolve`, `VERSION`), `data_lock`, `events` (`Events`, `EventKind`), `fsx`, `hash`, `ids`, `locale`, `locks`, `num`, `posix`, `re`, `regexp`, `tasks`, `text`, `time`.
- `gs_core`: `contracts::{chat, space, graph}` (ids, versions, guards, space icons, deadline sort, scope parsing) and the pure logic above them.
- `gs_store`: `Stores::new` with every store's constructor.
- `gs_services`: `App::new(paths, shell)`.

## Locks

The screens' calls, the agent's tools and background jobs run in parallel, so every read-modify-write of a file takes a lock from `app.locks` (`gs_base::locks`).

| Key | Covers |
|---|---|
| `LockKey::Space(id)` | a space record and its files |
| `LockKey::Chat(id)` | a lesson record and its folder |
| `LockKey::Graph(scope)` | one graph family; `None` is "No space" |
| `LockKey::AppFile(name)` | one file under data/, like `"settings.json"` or `"agent-notes.json"`; `"plugins/<id>"` is one plugin's folder |

### Order

- Take at most one lock, or several in this order: space, chat, graph, app file.
- Tests check this order (gs-base feature `lock-order-check`, turned on by the dev-dependencies of store, services and agent; no built app has it): `Locks::lock` panics when the thread already holds a lock that comes later (taking the same key again is fine; `try_lock` never waits, so it is not checked). `Locks::try_lock_until` waits up to a deadline and is checked the same way; quitting uses it, so a busy chat cannot hold the app open. Settings count as an app file that comes before the other app files.
- Several of one kind go in id order. A space delete holds each of its lessons, then its graph, so a graph write in flight finishes before the folder goes. This is not checked.
- Of two app files, `settings.json` comes first. Reading settings takes its lock, so code holding another app file must not read settings unless it took `settings.json` first.
- Locks are re-entrant on one thread, so a store may take the lock its caller holds.
- A read that saves on the side while its caller may hold a later lock uses `try_lock`; if it gets the lock it leaves the save to a later read (a space's first color, `SpaceStore::get_space`).
- Code under a chat lock never waits for a space lock. Progress (`progress_for`) runs under a lesson's lock, so it reads mocks with `MockStore::list_mocks_unlocked`; mock writes are a temp file and a rename, so no half-written mock is read.

Locks outside `LockKey`, each guarding one piece of memory or one task:

| Lock | Guards | Taken |
|---|---|---|
| `SpaceStore::coloring` | picking and saving a space's color, so two spaces never get the same one | Inside the space lock (`get_space` holds it through `try_lock`); nothing else is locked while it is held |
| `SpacesState::new_spaces` | a new space made as one with its first chat or with the move of a chat into it, against the removal of new spaces left as made | Before any `LockKey`, never while one is held. Not re-entrant: nothing run inside `new_space_with` removes spaces |
| `SpacesState::shortcut_sync` | one shortcut sync at a time (it rewrites the manifest) | Never while a `LockKey` is held; the sync reads spaces inside it, which takes `LockKey::Space` briefly |
| `ExtractionState::graph_lock` | one graph extraction at a time (async mutex) | Never while a `LockKey` is held (a guard cannot cross an `.await`); the extraction takes graph and chat locks inside it |
| `TurnsState::carrying_talk` | one carry-over of the terminal's old chats at a time, and one naming again of a chat an older build named by a paste's wrapper, so two reads of the talk list never carry a chat over or rename it twice | Before any chat lock, never while a `LockKey` is held; the carry-over writes chat records inside it |
| `App::own_runs` (`gs_runtime::OwnRuns`) | the list of the learner's own programs in flight (mock examples and a coding problem's test), which a quit ends: on a Mac nothing is dropped at the end, so no other code would | While such a program starts, so a quit never misses one; nothing else is locked while it is held |
| `ONE_AT_A_TIME` in `reindex_kept_pages` | one kept-page re-index at a time (async mutex) | Never while a `LockKey` is held; the index reads spaces inside it |

### Holding a lock

- The guard is not `Send`. Hold it only in synchronous code.
- Read, change and write inside the guard. Do slow work (PDF, model, network, agent) outside, and check again after retaking the lock, as after any wait.
- A store method that does its own read-modify-write takes the lock itself. A service that reads a record, decides, then writes locks around all of it.

### Lessons and spaces

- A turn begins under its lesson's lock (the write-ahead), and an extraction reads its lesson under it. So a check under that lock that no turn or extraction runs holds until the lock is released.
- Deleting or moving a lesson checks again under the lock after waiting out its work (`rewrite_blocker`).
- A lesson enters a space (created in or moved to it) under the space's lock. A space delete holds that lock, so it sees every lesson in the space.

## The app's process

### Working directory and files

- The resources folder (`Paths::resources`) holds `models/` (`Snowflake/snowflake-arctic-embed-xs`) and the Claude helper.
- pdfium's library sits there too (package pdf decides the file name) unless `LH_PDFIUM_PATH` names the file. The Mac app keeps it in `Contents/Frameworks`, where the packager signs it. `scripts/fetch-pdfium.mjs` downloads the pinned library into `.stage/`.
- A debug build (`cargo build`) keeps the godspeed folder in `<data>/godspeed-folder` until the learner picks one, so a dev run never rewrites the real `~/godspeed`. A release build uses `~/godspeed`.
- The app version is package.json's, baked in at build time (`config::VERSION`).

### Environment

| Variable | Meaning |
|---|---|
| `LH_DATA_DIR` | Data folder. Unset, see the `app` row above. |
| `HOME`, `TMPDIR`, `TZ` | Home folder, temp folder, time zone. |
| `LH_PDFIUM_PATH` | pdfium's library file, when not in the resources folder. |
| `LH_CLAUDE_HELPER` | Debug builds only: a script started in place of the Claude helper (the self-test names `scripts/layout-helper.mjs`). |
| `GODSPEED_CONTRACT_NOW`, `GODSPEED_CONTRACT_CLOCK_FILE` | A fixed time for the app clock, which tests set. |
| `CLAUDE_CONFIG_DIR`, `CODEX_HOME` | Claude Code's and Codex's own folders, where an older godspeed's plugin, config lines and terminal chats are looked for. Unset, `~/.claude` and `~/.codex`. |

### Start-up and writes

- At start-up the app writes a missing data folder, made empty so its lock is held from the start.
- The deadline reminder check writes `reminders.json`: 10 seconds after start, then every 10 minutes.
- Reading `settings.json` can rewrite an old one or set aside one that does not parse.
- Data from before spaces were called spaces moves when its store is first used: `data/classes` to `data/spaces` (`SpaceStore::adopt_old_folder`), and a saved `shared/12-class-context.md` to `12-space-context.md` (`PromptOverrides::adopt_old_name`).
- `class.json`, v1 chats and v2 settings are read in their old shape and written in the new one.

### One app per data folder

On Mac and Linux, an advisory lock on the data folder itself (no lock file) keeps a second app off the same data. On Windows, an exclusive OS lock on `<data>/.lock` (`LockFileEx` via `File::try_lock`) does the same job (`crates/base/src/data_lock.rs`). On every OS a new launch waits up to 3 s for one still stopping.

### The hidden web view

`App::shell` holds the `ShellLink` of `gs-shell-rpc`. `get_headless` sends demo runs through it, each carrying its own reply channel, and waits at most 60 s (`demo check timed out`). The app answers them in its hidden web view (`crates/app/src/os/shell_bridge.rs`). Without a link they answer the no-browser error.

## Known gaps and decisions

- Source marks read Markdown with the `markdown` crate (CommonMark plus math), whose code offsets match mdast-util-from-markdown's. A web mark is checked with the `url` crate in place of `URL.canParse`.
- Unicode's last 2048 private-use code points (U+10F800 to U+10FFFF) are the lone-surrogate stand-ins and cannot appear as real text.
- A mock's Run examples runs JavaScript with the computer's own `node` from the `PATH` the agent's programs get (`AgentEnv::vars_with`: the login shell's folders, then the fallback ones), since the desktop app has no Node. When it is not there, the login shell is asked for its `PATH` once more. Without one it answers "godspeed couldn't find Node.js on this computer. Install Node.js, or answer in Python.". Python is found as Node is.
- Search vectors: stored tables are kept across an ONNX Runtime update that moves vectors only in their low bits (1.28 to 1.31 moved them by under 0.002 in cosine), so a table can hold vectors from two runtimes. A table is rebuilt only for a new model or a new `FORMAT` (`crates/search/src/table.rs`); an update that moves vectors further bumps `FORMAT`.
- ONNX Runtime's KleidiAI kernels stay on. Turning them off (`mlas.disable_kleidiai`) saved about 200 MB but changed the vectors by up to 0.014.
- The search model is dropped after 5 quiet minutes and loaded again on the next search (about 40 ms). On a Mac this frees about 15 MB; ONNX Runtime keeps the rest of its memory for the life of the process.
- An exit takes ONNX Runtime's own tables apart, and a thread still inside it then crashes the process. So every way out (a quit, the end of `main`, the app's `leave`) first calls `rest_before_exit`: it lets no other call start and waits up to 5 seconds for the one in flight. A batch sent later is answered as by a stopped worker, so nothing waits on the model while the process ends, and the model's thread stays parked: a thread that ends has ONNX Runtime clean up after it, which is one more call the exit must not meet. A panic that ends the main thread is the one way out that skips it.
