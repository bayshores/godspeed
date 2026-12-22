## 12. The seam directory

Each seam is the one place a future change should touch.

| Seam | Where | Swaps |
|---|---|---|
| Storage | `Stores::new` in `crates/store` (called by `gs_services::App`) | stores, once |
| The learner's agent | `gs_runtime` (`Runtime`), `services::app::agents` | which agent program runs lessons and jobs, and how godspeed speaks to it |
| Background jobs | `agent::subagents::job_agent` (`JobAgent`), `services::jobs::job_agent` | where and when a job's session runs |
| Turn composition | `services::turns::chat_handler` | what a turn consists of |
| Extraction trigger | `services::turns::turn_service` (`trigger_extraction`) | when Library runs |
| The agent's tools | `services::talk::tools` (the Ask page's chat), `engine::turn::tool_host` (a lesson's) | which of godspeed's tools each session gets |
| Teacher's graph access | `agent::tools::graph` (`search_graph`), filled in by `services::turns::lesson_setup` | what teacher can read of graph |
| Steer delivery | `services::jobs` (`deliver_job_result`; wake turns go through `handle_chat_input`) | how background results re-enter lessons |
| Push events | `Events` and `EventKind` in `crates/base`, `bridge::on_event` in `crates/app/src/bridge.rs` | change notification, end to end |
| Agent construction | `AgentBuildOptions` in `agent::teacher::teacher_agent` | scripted engines and tool registries in tests |
| Sub-agent checks | `agent::subagents::headless` (`get_headless`) | demo checks through the app's hidden web view (`crates/app/src/browser/headless_probe.rs`), or none; SVG checks with resvg |
| Data location | `LH_DATA_DIR` (`gs_base::config`, `Paths`) | where `data/` lives |
| Desktop host | `crates/app/src/os/shell_bridge.rs`, talking to the services through `crates/shell-rpc` | notifications, menu bar, demo checks |
