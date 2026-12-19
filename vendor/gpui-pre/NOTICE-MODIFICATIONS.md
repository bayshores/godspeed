# Changes made for godspeed

This folder is gpui-pre 0.3.14 from crates.io (Zed's gpui, Apache-2.0, see `LICENSE-APACHE`), changed by the godspeed project. Every changed file starts with a line that says so, and each change is marked `Modified for godspeed`. How to redo the changes on a newer gpui-pre is in the godspeed repo's `docs/gpui-vendored.md`.

## Examples left out

`examples/` and its `[[example]]` entries in `Cargo.toml` are removed, about 5 MB, all but `examples/image/exif-orientation-rotate-180.jpg`, which a test in `src/platform.rs` reads.

## Paint transform

A uniform scale and shift that an element can draw its children through, the way a CSS `transform` works: layout, hitboxes and the positions listeners see stay in the children's own space, and the window maps them only where they meet the screen. godspeed's page magnifier uses it.

| Where | Change |
|---|---|
| `src/window/paint_transform.rs` (new) | `PaintTransform`: `about`, `then`, `apply`, `unapply`, `len`, the bounds versions, and the raster step glyphs and icons use. |
| `src/window.rs` | `Window::with_paint_transform`, kept like the element opacity. Inside it the content mask reads in the inner space, and every painted mask is cut to the window-space clip outside. Every `paint_*` maps its bounds, lengths and radii before snapping to device pixels. Glyphs, emoji and SVG icons rasterize at a step of 2^(1/8) near the scale and are stretched by the rest. Each hitbox keeps its transform, and hit testing maps the window point into it. A mouse listener registered inside a transform gets the event, and `mouse_position()`, in the inner space. Deferred draws keep their transform. Tooltips stay in the window's space. |
| `src/interactive.rs`, `src/gestures.rs` | `MouseEvent::map_position`, for every mouse, scroll, pinch, file-drop and gesture event. |
| `src/platform.rs` | `PlatformInputHandler` keeps the transform of its field: the IME's caret and selection bounds map out of it, a point it hands over maps into it. |
| `src/path_builder.rs` | `Path::transformed`. |
| `src/view.rs` | A cached view is reused only under the same transform. |
| `src/elements/svg.rs` | An animated icon turns about its center as drawn. |
| `src/elements/anchored.rs` | A pop-up keeps inside the window's edges as seen from inside a transform. |
| `src/elements/div.rs` | Debug bounds are recorded as drawn; a tooltip is placed at the window-space mouse position. |
| `src/element.rs` | Accessibility bounds are given as drawn. |
| `src/window/native_view.rs` | A native view is placed as drawn. |

The tests are in `src/window/paint_transform.rs` and in the `paint_transform` module at the end of the tests in `src/window.rs`.

## Public element opacity

| Where | Change |
|---|---|
| `src/window.rs` | `Window::with_element_opacity` is public, so an element can fade what it draws, children included, without writing an opacity into a child's style. A sheet that opens over the page fades the page behind it with it. |

## Text fading in keeps its shaping

gpui shapes text in runs and starts a new run wherever the color changes, so no ligature spans two colors. Text that fades in letter by letter has a color of its own for each letter, so each letter was shaped alone, lost its kerning with its neighbors and stood a little apart until its fade ended, moving the letters after it.

| Where | Change |
|---|---|
| `src/text_system.rs` | `shapes_as_one`: colors that differ only in alpha, the underline's, the strikethrough's and the background's included, do not start a new shaping run, in `shape_text` and in the runs `layout_line` shapes. |

## Warm tooltip

A tooltip waits 500 ms after the pointer comes onto its element. One asked for while another is on the screen, or within 1 s after one went off it, opens at once, as macOS's do.

| Where | Change |
|---|---|
| `src/window.rs` | `Window::tooltip_is_warm`, true while a tooltip is on the screen or within 1 s of one going off it; `Window::note_tooltip_closed` records when one goes. |
| `src/elements/div.rs` | A tooltip that is cleared (the pointer left it, a press or a scroll took it, a hoverable one's hide delay ended) notes its closing; `handle_tooltip_mouse_move` shows a warm tooltip at once instead of scheduling it. |

The tests are in godspeed's app, `crates/app/src/kit/words.rs`: `the_first_tip_waits_half_a_second_after_the_pointer_comes` and `a_tip_asked_for_while_another_is_up_or_within_a_second_of_one_closing_opens_at_once`.

## Disabled semantics

gpui has no way to tell assistive technology that a control takes no input, so a disabled key read as one that does.

| Where | Change |
|---|---|
| `src/elements/div.rs` | `aria_disabled`, which marks the element's accessibility node disabled. |

## No tab query for a window that cannot tab

Opening a window asked AppKit whether it shows a tab bar and which windows share its tabs. That query makes AppKit build a tab item, which fetches the app icon over a synchronous IconServices call, and on one of GitHub's Mac runners that call never returns, so opening a second window hung the app. A window without a tabbing identifier never shows a tab bar, so it no longer asks.

| Where | Change |
|---|---|
| `src/window.rs` | `Window::new` asks `tab_bar_visible` and `tabbed_windows` only when the window has a `tabbing_identifier`. |

## Test modules switched off

The test modules of `src/svg_renderer.rs` and `src/style.rs` read files from Zed's repo (fonts and `util_macros`) that the published crate leaves out, so they are off and the rest of gpui's tests build: `cargo test -p gpui-pre --lib`.
