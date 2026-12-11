## 2. Layers and the import law

All code is Rust, in `crates/`. `crates/app` is the desktop app: its screens are drawn by gpui, and it calls `crates/services` directly inside its own process.

| Code | May import | Enforced by |
|---|---|---|
| `crates/*` | only crates permitted for its layer in its own `Cargo.toml` | Cargo (refuses dependency cycles) and `tests/repo/crate-dag.test.ts` (enforces the layer law) |

`tests/` and `scripts/` are outside the law: tests import freely.

Main direct dependencies below; an arrow means "depends on". Exact lists: each crate's `Cargo.toml`; crate table: [rust-server.md](../rust-server.md).

```mermaid
flowchart TB
    APP["app (the window)"] --> SERVICES["services"]
    APP --> RPC["shell-rpc"]
    APP --> PDF["pdf"]
    SERVICES["services"] --> AGENT["agent"]
    SERVICES --> RUNTIME["runtime"]
    AGENT --> ENGINE["engine"]
    AGENT --> RUNTIME
    SERVICES --> EDGE["edge crates: store, files, pdf, search, media, web, transcribe"]
    AGENT -->|"store, pdf, search, media, web"| EDGE
    SERVICES --> RPC
    AGENT --> RPC
    ENGINE --> RUNTIME
    ENGINE --> CORE["core"]
    RUNTIME --> CORE
    EDGE -->|"all but pdf and web"| CORE
    CORE --> BASE["base, json"]
    EDGE --> BASE
    RPC --> BASE
```

Edge crates also depend on each other along three paths: `files` uses `pdf`, `pdf` uses `media`, and `transcribe` uses `web`. `runtime` and `engine` never depend on edge crates. `app` also uses `core`, `base` and `json` directly.

### 2.1 Contracts

`core::contracts` holds the shared constants and guards for each domain, one file each:

| File | Holds |
|---|---|
| `chat.rs` | lesson records, usage log, handoff text |
| `space.rs` | space records, space files, deadlines, signatures, icons |
| `graph.rs` | ledgers, findings shapes, snapshot, topics |

Records are `Json`, not structs (see [rust-server.md](../rust-server.md)). Other contract functions sit with their logic, mostly `core::session`.
