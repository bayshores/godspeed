## 3. Stores, ports and the composition roots

One store per kind of data file, never one generic interface. `Stores` (`crates/store`) is built once in `App::new`; it holds settings, prompt overrides, agent notes, agent rules, activity log (agent actions), Tavily key (`search_key`), deadline reminders, vault notes (`vault_notes`, a damaged file is kept aside), jobs, graph ledgers (`GraphStores`, scoped by `Option<&str>` for "No space" or a space id), chats, spaces, mocks.

Stores persist and shape-guard; they never merge, dedupe or derive (readers do, in core).

Every store is a concrete type. Pure graph code (`core::graph::graph`, `core::graph::merge`, `core::graph::graph_deletion`) takes borrowed `GraphLedgers` slices and returns pure `GraphDelta` values that `GraphStores::apply` persists atomically under one graph lock.

### How data is written

- Graph evidence: append-only JSONL ledgers. Reads skip corrupt lines; strict shape guards drop invalid lines instead of guessing.
- Chats, spaces, jobs, sources, agent notes, agent rules, activity log, settings: whole-file JSON, read, changed, written back.
- Every write uses atomic writers in `gs_base::fsx` (temp file, then rename, or `write_atomic_batch` to stage multiple files before renaming any).
- Every read-modify-write first takes a lock from `app.locks` (keys `Space`, `Chat`, `Graph`, `AppFile`); order and rules in [rust-server.md](../rust-server.md).
- Store caches use `FileCache` (`crates/store/src/file_cache.rs`), keying on a file's modified time and size and evicting only after disk I/O completes (`invalidate_after` / `invalidate_many_after`). `chat_version` on chat store gives a lesson's version likewise, so caches can key on it (graded answers in `services::graph::progress`, waiting-question check in `services::jobs::jobs`).

### The two composition roots

`App` (`crates/services/src/lib.rs`) is the root for storage and state. `App::new` builds the stores and holds `paths`, `events`, `locks`, `stores`, `pdf`, `search`, `agents` (the learner's agent program), one state struct per service area, and the shell link (`crates/shell-rpc`) the app opens. The screens and the agent's tools get an `Arc<App>`. `graph_of(app, scope)` (`services::graph::graph`) derives the graph for one scope (§6.1).

`services::turns::chat_handler` is the root for a turn: wires stores, job runner, extraction pipeline and engine into it. The wake pipeline (`services::jobs`) calls it directly: its wake turns go through `handle_chat_input`, and an orphaned job runs again through `turns::job_host::run_job`.

The agent layer takes dependencies as arguments, so tests inject the hosts production wires:

- `create_job_runner(host)` takes a `JobHost` (`agent::subagents::runner`), and every job takes a `JobAgent` (`agent::subagents::job_agent`), so tests run jobs on a stand-in agent.
- `prober_setup`, `teacher_setup` and the other lesson builders take `AgentBuildOptions`: prompts, tool switches, the learner's rules, optionally a tool registry.

### The engine

The learner's own agent (Claude Code or Codex, `gs_runtime`) is the only model. A lesson's turn runs on the lesson's session ([5.3](05.3-the-agent-session.md), `engine::turn::session_turn`) and a background job on a one-off session ([5.4](05.4-background-jobs.md), `engine::turn::job_session`). No model settings, no API keys; the agent uses its own default model.

Lesson records store the engine's own message shapes (`core::messages::native_messages`), so a turn replays the record directly. `to_llm_messages` turns app markers into model text and gives dangling tool calls an "interrupted" result. `engine::turn::record` assigns unique tool-call ids at ingress (`TranscriptBuilder`) before `ToolHost` runs them, and `engine::turn::ui_stream` streams typed turn events to the app (`TurnStreamEvent` via `TurnHandle::subscribe`).
