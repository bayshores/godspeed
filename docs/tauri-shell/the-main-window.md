## The main window

| Item | Value |
|---|---|
| Label | `main`, one at a time. |
| Size | 1440 × 900 logical, centered, minimum 640 × 600. |
| Color | `appearance.background` from `<data>/settings.json`, read for each new window, else Graphite `#0c0c0c`. |
| Title | `godspeed`, then the page's `document.title` (empty and unchanged titles skipped). |
| Mac title bar | `TitleBarStyle::Overlay`, `hidden_title(true)`, `traffic_light_position(16, 25)`. |
| Windows and Linux title bar | The system title bar. The menu bar is hidden after build; a lone Alt press and release toggles it (Alt pressed with any other key in between does nothing). |
| First paint | Starts hidden on `boot/index.html`, a blank page with no background. Moves to the app once the server is ready; `show_window` shows it. |
| Show fallback | 5 s after the first finished load of an app page, the shell shows a window still hidden. |
| Other settings | `zoom_hotkeys_enabled(false)`, `disable_drag_drop_handler()`, and on the Mac `allow_link_preview(false)`. |
| Windows browser arguments | `--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --autoplay-policy=no-user-gesture-required`. WebView2 refuses a second webview with other arguments in the same profile, which is why the demo window has its own. |
| Debug builds | Mac: `data_store_identifier(*b"godspeed-dev-web")`. Windows and Linux: `data_directory(<userData>/webview)`. A debug build never shares localStorage or cookies with the installed app. |

The window is built by `window::create`: the shim, the navigation and new-window rules, downloads, the window color, the page's own drops, the Windows browser arguments and the debug profile above, and `allow_link_preview(false)` on the Mac.

### The gpui app's title bar on Windows and Linux

The gpui app (`crates/app`) has no system title bar on Windows: its top bar is the window's top edge. On Linux the system draws one where it can (KDE, X11); GNOME on Wayland draws none.

| Part | What it does | Code |
|---|---|---|
| Menu row | A lone Alt shows a 32 px row above the top bar, which moves the page down. It holds the menus of `os::menus` (godspeed, Edit, View, Window, Help) as bar words, each opening the app's own hanging menu with the item's key beside it. Alt again, Esc or a pick hides it. | `crates/app/src/look/quiet/menu_row.rs`, `crates/app/src/frame/menu_row.rs` |
| Window keys | Minimize, maximize (restore when maximized) and close at the right end of the top bar: always on Windows, and on Linux only when the system draws no title bar. On Windows each key is also the system's own button area (`WindowControlArea`), so a mouse press there is the system's own button press, snap layouts included; the key itself answers only the keyboard. Elsewhere the key runs the Window menu's actions. Close Window, from a key or a menu, runs the same close hook as the system close (`Frame::close_window`, then `finish_window_close`). Zoom restores a maximized window; on Windows, whose gpui zoom only maximizes, through `crates/app/src/os/win_window.rs`. | `crates/app/src/look/quiet/top_bar/window_keys.rs`, `crates/app/src/frame/window.rs` |

### The gpui app's title bar drag on the Mac

The gpui app's window opens with `app_owns_titlebar_drag` (`main_window_options` in `crates/app/src/frame/window.rs`), so AppKit never moves the window from its title bar strip, the top 28 pt. Left to AppKit, a click on a tab in that strip that slides a point while pressed would move the window. Only the parts below move it, each through `frame::window::drags` (press and drag moves, a double click does what System Settings asks of a title bar double click) or `kit::title_strip`.

| Screen | What moves the window | Code |
|---|---|---|
| Every page | The top bar's plain parts: the traffic light gutter, the date, the clock and the space after the tabs. The tabs and words do not. | `crates/app/src/look/quiet/top_bar.rs` |
| First run (no top bar) | A 28 pt strip at the top. The content scrolls below it, so no control sits under it. | `crates/app/src/kit/onboarding.rs` |
| A dialog or the full picture open | A strip over the bar (at least 28 pt). A press that slides 3 px moves the window and leaves the layer open; a plain click does what a press on the layer does. | `crates/app/src/kit/title_strip.rs` |

### Mac traffic lights

tao puts the first light's left edge at x and its center at y - 2, so the lights span x 16 to 76 with centers on y 23 in the 48 px top bar. AppKit moves the lights back to their default place on every title change and when a hidden window first shows. So the title handler sets the title through `mac::window::set_title`, and `show` sets it again after showing.

### Drag areas (Mac)

WebKit has no `-webkit-app-region`, so the shim copies Chromium's rule.

1. On a plain primary `mousedown` while `html.lh-desktop[data-lh-platform="darwin"]` matches, the shim walks `.lh-drag, .lh-no-drag, .lh-drag :is(button, input, textarea, select, a, summary, [contenteditable])` in document order.
2. The last element under the point decides: drag unless it matches the no-drag part.
3. On a drag, the shim calls `preventDefault()` and invokes `start_drag`. It drags the window the page is in.
4. The second press of a double click starts no drag, because the drag would swallow the mouse-up and WebKit would never send `dblclick`. That press remembers its point instead.
5. A `mouseup` with `detail === 2` at the same point invokes `title_bar_double_click`. It reads `AppleActionOnDoubleClick`: `Minimize` minimizes, `None` does nothing, anything else toggles zoom.

Windows and Linux have no drag areas.

### Zoom

Ladder: `[0.75, 0.9, 1, 1.1, 1.25, 1.5, 1.75, 2]`. Applying a factor sets the webview zoom of the window, stores it and pushes `zoom` to it.

- The menu owns `CmdOrCtrl+0`, `CmdOrCtrl+=` and `CmdOrCtrl+-`. muda has no Plus key.
- The shim's `keydown` listener catches the keys the menu does not claim (⌘ or Ctrl with `=`, `+`, `-` or `0`) and calls `zoom_step` or `zoom_reset`. Menu keys never reach the page, so exactly one applies.
- A trackpad pinch, or a scroll with ⌘ or Ctrl held, does not change the factor: the shim sends it to the page as an `lh-pinch` event on `window` (`{ by, x, y }`: how much bigger, and the pointer's point), and the page magnifies there ([Magnifier](magnifier-menu-bar-and-icon.md#magnifier)). One mouse notch is a quarter at most. Its listeners are in the capture phase, before any listener on the page.
  - A pinch reaches it as `wheel` events with Ctrl held, and in WebKit on the Mac as `gesturestart`, `gesturechange` and `gestureend` too. A pinch counted from its gesture events is not counted again from its wheels.
  - Wheels less than 100 ms apart are one run, and the keys at its start decide for all of it, so a key pressed while a scroll coasts does not magnify.
  - A view that zooms itself (the graph, a cheat sheet, a diagram or plan in focus) takes its wheel with `ownWheel` in `src/frontend/lib/own-wheel.ts`, which marks it `data-lh-own-zoom`. The shim leaves a wheel or pinch over that mark alone.
  - A wheel inside a demo or plugin frame never reaches the shim. Linux's web view keeps a pinch to itself.
- While the factor is not 1 the top bar shows it ("125%", `BarZoom` in `src/frontend/components/top-bar/bar-zoom.tsx`); a click calls `set_zoom` with 1. While the page is magnified the same word shows the magnifier's size instead, and a click ends it. The page reads the factor through `useZoom` (`src/frontend/components/use-zoom.ts`) only.
- Settings > Appearance "Text size" is a slider over the ladder. It calls `set_zoom` and follows every `zoom` push, so the keys and the menu move it too. The browser build has no slider.
- The shim saves each pushed factor in `localStorage["lh-zoom"]` and calls `set_zoom` with it at document start.

The magnifier is in [magnifier-menu-bar-and-icon.md](magnifier-menu-bar-and-icon.md#magnifier).

### Menu

`menu.rs` builds it once at setup.

| Submenu | Items |
|---|---|
| godspeed | About godspeed, Mac only: Settings… (⌘,); Check for Updates…, separator, Mac only: Hide, Hide Others, separator; Quit godspeed (a custom item on every OS, CmdOrCtrl+Q, `app.exit(0)`; GTK 3 has no predefined Quit). |
| File | Mac only: Study (⌘N), Search Lessons (⌘⇧F), separator, Open godspeed Folder (asks the server for the folder off the menu's thread, then opens it in Finder). |
| Edit | Mac and Windows: Undo, Redo, separator, Cut, Copy, Paste, Select All. Linux: Cut, Copy, Paste, Select All. GTK 3 has no Undo or Redo item, and a custom one would take Ctrl+Z from the page's editors. |
| View | Reload (CmdOrCtrl+R), Toggle Developer Tools (⌥⌘I or Ctrl+Shift+I; works in debug builds or with cargo feature `devtools`), separator, Actual Size, Zoom In, Zoom Out, separator, Toggle Full Screen (Mac predefined; Windows and Linux a custom F11). |
| Go | Mac only: Back (⌘[), Forward (⌘]), separator, Home, Ask, Graph (⌘G), Progress, Files, Deadlines. |
| Window | Mac: Minimize, Zoom, separator, Bring All to Front, set as the windows menu. Windows: Minimize, Close Window. Linux: custom Minimize and Close Window. |
| Help | Report a Bug…; on the Mac set as the help menu. |

The bar's order on the Mac is godspeed, File, Edit, View, Go, Window, Help. Windows and Linux have no File or Go menu.

Settings…, Check for Updates… and every File and Go item except Open godspeed Folder reopen the window if gone, unminimize and focus it. Check for Updates… then pushes `open-settings` with `general` and starts a manual check. Settings… and a File or Go item push `menu` with the item's id: a keyboard action id (`open-settings`, `new-session`, `sessions-search`, `jump-graph`), `go:<path>`, `back` or `forward`. The page runs it (`keyboard-shortcuts.tsx`). Menu keys never reach the page, so each runs once.

Every item acts on the main window. Close Window (Windows and Linux) closes it. The Mac has no Close Window item, so ⌘W does nothing.

A push sent before the page has loaded waits in one slot (`window::push_when_loaded`) and goes out when it loads; a later one replaces it.

`ToShell::ShowWindow { page }` (a page the agent opened, [architecture/08.1.3](../architecture/08.1.3-agent-tools-and-notes.md#opening-a-page)) runs the same `window::bring_forward` as the menu on the main thread, and on the Mac first shows a hidden app (⌘H). A page that hasn't loaded (a window made again, or one reloading) gets `menu` `go:<path>?space=<id or none>`, and the page switches to that space the way Follow does (`followMoves`) before it goes. A loaded page goes there itself from the activity event, so its holds (unsent lesson text, a mock, a dialog) still count.

| Limit | Why |
|---|---|
| Windows may only flash the taskbar button | Its focus lock keeps another app's window in front. |
| Wayland may not focus | The compositor decides. |
| The screens lab never focuses | `window::focus` and the app show skip it, so a check never takes the learner's screen. |
| Browser mode has no shell | The page goes there; nothing brings a browser tab forward. |

The Mac menu bar countdown is in [magnifier-menu-bar-and-icon.md](magnifier-menu-bar-and-icon.md#menu-bar-countdown).

### Single instance

Release builds register `tauri_plugin_single_instance` first. Debug builds skip it, so `tauri dev` runs beside the installed app. A second launch unminimizes and focuses the main window if visible, otherwise does nothing. The plugin does not see a running Electron godspeed; see [The old app still open](data.md#the-old-app-still-open).

### Window lifecycle

- Mac: closing the window keeps the app running. `RunEvent::ExitRequested` with no code is the only prevented exit.
- Mac: `RunEvent::Reopen` creates the window again and logs it in when no `main` window exists. It does nothing while the server is not managed yet (the old-app dialog, a failed port choice).
- Windows and Linux: when the main window is destroyed, the shell calls `app.exit(0)`. A `demo` window would otherwise keep the process alive.
- A server restart reloads the window.
- Every way out ends in `RunEvent::Exit`, where `quit.rs` runs. See [Shutdown](the-server-child.md#shutdown).

### Links and navigation

WebKit asks `on_navigation` about every frame without saying which. So the shell only allows or cancels and never opens the browser from there. A demo iframe that set its own `location` to a web address would otherwise open the learner's browser with no click.

- Allowed: the app origin, the boot page (`tauri://localhost`, or `http://tauri.localhost` on Windows), `about:srcdoc` and `about:blank`.
- A click on an `a[href]` with an http, https or mailto URL off the app origin: the shim calls `preventDefault()` and invokes `open_link`, which checks the URL again and opens it with `tauri_plugin_opener::open_url`.
- `on_new_window` comes only from the page itself, because the demo iframe's sandbox has no `allow-popups`. A web or mail link opens in the browser, and the answer is always `NewWindowResponse::Deny`.
- The opener plugin is not registered (its page script would add a surface). The shell calls its crate functions.

### Context menus

The shim adds a `contextmenu` listener on `window` that calls `preventDefault()`, so the browser's own menu never shows. The app opens no right-click menu of its own (ESLint fails `onContextMenu` in `src/frontend`), so a right-click does nothing.

### Spellcheck and text substitution

Before the window is built, the Mac registers app defaults: `WebContinuousSpellCheckingEnabled` is `YES`. `WebAutomaticSpellingCorrectionEnabled`, `WebAutomaticTextReplacementEnabled`, `WebAutomaticQuoteSubstitutionEnabled` and `WebAutomaticDashSubstitutionEnabled` are `NO`, because math and code boxes depend on typing staying as typed.

### File drops

Tauri's drag-drop handler blocks HTML5 drops, so it is disabled and the page's own drop handlers work.

- Mac: the shim listens for `drop` in the capture phase and invokes `drag_paths`, which reads file URLs from the drag pasteboard. `pathForFile(file)` resolves the path whose last segment equals `file.name`, else `""`.
- Windows: `pathForFile(file)` sends `chrome.webview.postMessageWithAdditionalObjects(JSON.stringify({lhDrop: <n>}), [file])` and waits up to 2 s for the push `drop-path` `{n, path}`. `win/drop.rs` adds a second `WebMessageReceived` handler that reads `ICoreWebView2File::Path`.
- The Windows message must be a string. wry's own handler runs first and calls `TryGetWebMessageAsString`, and WebView2 calls no later handler when that fails.
- Linux resolves `""`, because WebKitGTK gives pages no path. Onboarding then asks the learner to click the box and choose the folder.

### Startup sound

wry's `autoplay` defaults to true, so WKWebView plays `new Audio().play()` without a click. Windows gets the same from the browser argument above.

### Downloads

Blob downloads (demo and visual cards, Export as Markdown) show a save dialog. On `Requested`, `on_download` shows `rfd::FileDialog` with the destination's folder (else Downloads) and file name, synchronously on the main thread. Cancel returns false. A pick replaces the destination. `Finished` is logged with its success flag.

### Printing

Mac: `print_pdf(path)` canonicalizes the path and refuses anything that is not a `.pdf` file inside the data folder. It prints the PDF with PDFKit as a sheet on the main window, scaled to fit, on a copy of the shared print info. Windows and Linux keep the page's pdf.js and `window.print()` path; the `print` capability grants `core:webview:allow-print` there.

The gpui app (`crates/app`) prints a cheat sheet through `os::print::print_pdf`, and Print stays busy until the dialog closes. The services hand out every sheet's PDF inside the cheat sheets folder of the godspeed folder in use (`sheet_pdf_file` copies a sheet's own PDF there when it was made under an earlier godspeed folder). Before printing, on every system, `os::print::printable` takes the file's real path and refuses anything that is not a `.pdf` file inside that folder (`cheat_sheets_dir`): "Only a cheat sheet's PDF in the godspeed folder can be printed."

| System | What opens | Code |
|---|---|---|
| Mac | The PDFKit sheet, as above. | `crates/app/src/os/mac/print.rs` |
| Windows | The system print dialog (`PrintDlgExW`) over the window: printer, pages and copies. Each chosen page is drawn by pdfium at the printer's resolution, up to 300 dpi, and placed at its own size, scaled down only to fit and centered. The dialog and the printer run on a thread of their own. | `crates/app/src/os/print/win.rs` |
| Linux | The desktop's print portal (`org.freedesktop.portal.Print`): `PreparePrint` shows the dialog over the window, then `Print` hands the portal the PDF with the chosen settings. | `crates/app/src/os/print/linux.rs` |

On Windows and Linux, when the dialog cannot open (no print portal, a dialog error), the PDF opens in the default viewer instead and the reason is logged as `[print]`. Cancelling the dialog prints nothing and shows nothing. A failure after the learner chose Print shows under the sheet as "Couldn't print: …".

The app icon is in [magnifier-menu-bar-and-icon.md](magnifier-menu-bar-and-icon.md#app-icon).
