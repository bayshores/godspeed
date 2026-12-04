## 8. Process boundaries

godspeed is one app process, `godspeed-app` (`crates/app`). It draws the screens and runs every service in the same process, on a tokio runtime of its own (`crates/app/src/start.rs`). No HTTP server starts and no port opens. Data folder and environment variables: [rust-server.md](../rust-server.md).

| Part | What it does |
|---|---|
| Single instance (`crates/app/src/os/single_instance.rs`) | a second launch on the same data folder hands off to the running app and exits |
| Data lock | advisory lock on data folder (`base::data_lock`) keeps a second app off same data |
| Shell link (`crates/shell-rpc`) | the message types between the services and the app's window and system actions: `notify`, `show_window`, the menu bar countdown, and the `demo` and `svg` checks. They travel over an in-process channel (`crates/app/src/os/shell_bridge.rs`), one JSON object per line. A run with no link (the self-test) skips them |
| The learner's agent | Claude Code or Codex, started by `gs_runtime` as child processes of the app, never read from or written to except through their own protocols ([8.1](08.1-the-outside-agent-boundary.md)) |
| Web views (`crates/app/src/browser`) | an installed plugin's page and a teacher's demo each run in a window of their own that holds the system web view. The page may load only its own address, opens no other window, downloads nothing and keeps no cookie or storage ([8.2](08.2-plugins.md)). The same web view runs the demo and SVG checks, hidden (`browser/headless_probe.rs`) |
| Log | an installed app opened outside a terminal writes its stderr to `logs/main.log` beside the data folder (`crates/app/src/os/log_file.rs`); a panic writes its backtrace there (`gs_base::crash`) |

The window opens after `start` has the services running. The first launch shows onboarding in place of the app (`crates/app/src/pages/onboarding.rs`, chosen by `boot_info`). The startup sound plays behind its own Startup sound switch (`crates/app/src/frame/sound.rs`).
