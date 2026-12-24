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

## Whether a font loads

A font that is missing is drawn as the first font of the fallback stack that loads, and only a log line says so. The list of installed families cannot answer in its place: on a Mac it leaves out Times and Courier, which load.

| Where | Change |
|---|---|
| `src/text_system.rs` | `TextSystem::has_font` says whether a font itself loads. |

The test is in godspeed's app, `crates/app/src/layout_check/screens_settings.rs`: `the_reading_font_is_one_this_computer_has`.

## An ellipsis leaves signs whole

A name too long for its room was cut before any character, so one that ended at a flag, a joined emoji or a letter with its accent apart showed a part of it before the ellipsis, which is another picture or another letter.

| Where | Change |
|---|---|
| `src/text_system/line_wrapper.rs` | `should_truncate_line`, for a cut at the end, and `truncate_wrapped_line` cut only between graphemes, as `wrap_line` already breaks a line. `truncate_wrapped_line` also starts each line at one. Text in ASCII skips the look for them. A cut at the start or in the middle is unchanged. |

The tests are `a_cut_keeps_signs_whole_on_one_line` and `a_cut_keeps_signs_whole_on_the_last_of_several_lines`, in the same file.

## The caret beside the last letter and beside an accent

The place nearest to a click was the end of the line for either half of its last letter, so a click could not put the caret in front of that letter. An accent the font cannot merge with its letter has a glyph of its own, and a click could put the caret between the two.

| Where | Change |
|---|---|
| `src/text_system/line_layout.rs` | `LineLayout::closest_index_for_x` compares the last glyph's two edges, as it does for every other glyph. |
| `src/text_system/right_to_left.rs` | `ShapedLine::closest_caret_for_x`, which has the text, gives the nearer side of the whole sign. |

The tests are `a_click_on_the_last_letter_picks_its_nearer_side` and `a_click_never_lands_between_a_letter_and_its_accent`, in `src/text_system/right_to_left.rs`.

## Right-to-left text

The platform hands over a line's glyphs in the order they stand on the screen. gpui read them as the order of the text, so a wrapped paragraph of Hebrew or Arabic showed its end on the first row and its start on the last, the caret stood at the left edge for every place but the end, a click gave the end or the start, and an underline covered the wrong letters. A line whose glyphs follow the text takes the same path as before.

| Where | Change |
|---|---|
| `src/text_system/right_to_left.rs` (new) | Which text is right-to-left (`is_right_to_left`), the glyphs put row by row, where the caret stands and which letter is at a place, the boxes of a range (`ShapedLine::caret_x_for_index`, `closest_caret_for_x`, `boxes_for_range`), the width of the text before a place (`LineLayout::advance_before`), and where each row starts (`WrappedLineLayout::row_starts`). Its unit tests. |
| `src/text_system.rs` | The `right_to_left` module, and `is_right_to_left` made public. |
| `src/text_system/line_layout.rs` | A wrapped line of right-to-left text breaks in the order of the text and keeps its caret places, which its places and clicks read. The space that Core Text hangs off the left edge is moved into the line (`start_at_the_left_edge`). Unit tests. |
| `src/text_system/line.rs` | Colors, underlines, strikethroughs and backgrounds go by the place each glyph draws. Unit test. |
| `src/elements/text.rs` | Reads the row starts from `row_starts`. |

The tests are the ones with `right_to_left` in their name or their module's.

## Warm tooltip

A tooltip waits 500 ms after the pointer comes onto its element. One asked for while another that shows something is on the screen, or within 1 s after one went off it, opens at once, as macOS's do. A press or a scroll that takes a tooltip away does not warm: the next one waits.

GPUI Base's `TooltipOverlay` was not used instead. It has no trigger the app can put on its parts, and its warm window is its grace period, the time a tip stays after the pointer leaves, so a tip that lingers 1 s could not also be one that fades out in 110 ms. Moving the app's 70 or so tips onto it would also mean new placement for each.

| Where | Change |
|---|---|
| `src/window.rs` | `TooltipWarmth`: a frame that drew a tooltip with content, and then one that does not, notes the time a tooltip went, whatever way it went (the pointer left, its part stopped being drawn). `Window::tooltip_has_content`, which a tooltip's render calls so one that draws nothing (words that fit) warms nothing. `Window::tooltip_is_warm`. `prepaint_tooltip` still checks every earlier request after it has drawn one, so a part no longer hovered clears its tooltip. |
| `src/elements/div.rs` | `handle_tooltip_mouse_move` shows a warm tooltip at once instead of scheduling it. A press or a scroll that clears a tooltip calls `Window::cool_tooltips`, so its going does not warm. |

The tests are in godspeed's app, `crates/app/src/kit/words.rs`: `the_first_tip_waits_half_a_second_after_the_pointer_comes`, `a_tip_asked_for_while_another_is_up_or_within_a_second_of_one_closing_opens_at_once`, `words_that_fit_draw_no_tip_and_leave_the_next_tip_waiting`, `going_back_to_the_first_part_after_a_warm_tip_fades_a_new_tip_in` and `a_press_that_takes_a_tip_away_leaves_the_next_one_waiting`.

## Held item

A list that builds only what is near its view guesses the height of the rest. A guess corrected above the view moved everything under it, and only a later frame could put the view right, so one frame showed the text away from its place. The scroll container is the one that knows this frame's layout before it places its children.

| Where | Change |
|---|---|
| `src/elements/div.rs` | `ScrollHandle::hold_item`, with `ScrollStrategy::Hold`: keeps a child where it stands in the view through the next layout, or, when the child has a new width, keeps the view's share of the way down it. An item already asked for is scrolled to instead. |

The tests are in godspeed's app, `crates/app/src/layout_check/reading_place.rs`.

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

## An emoji fades with its words

An emoji was always drawn at full strength, whatever color its text has. In a reply whose letters fade in one after another it stood there before the words around it, and where a long name fades out at its edge it was cut hard.

| Where | Change |
|---|---|
| `src/text_system/line.rs` | `paint_line` draws an emoji at the opacity of its text's color. |

The test is in godspeed's app, `crates/app/src/reading/teacher_text_tests.rs`: `a_streamed_replys_markers_and_emoji_wait_for_their_letters`.

## A control is read as one thing

A key whose words are drawn as a text of its own had no name for a screen reader, which stopped at the key and then at the words inside it. A control now takes the words drawn in it as its name, and one with a name of its own is read with the drawn words that name leaves out, such as a count or a day.

| Where | Change |
|---|---|
| `src/window/a11y.rs` | `reads_as_one` names the roles that are read whole. When such a node closes, `take_words` takes the texts drawn in it out of the tree, gives their words to the control behind the name it was given, without those the name holds as whole words (`leave_out_said`; to a pop-up list as its value), and moves a focus that stood on one of them to the control. |
| `src/window.rs` | `Window::activate_a11y`, for tests only, switches the tree on without a screen reader. |

The tests are in `src/window/a11y.rs`; their names begin with `reads_as_one`.

## Test modules switched off

The test modules of `src/svg_renderer.rs` and `src/style.rs` read files from Zed's repo (fonts and `util_macros`) that the published crate leaves out, so they are off and the rest of gpui's tests build: `cargo test -p gpui-pre --lib`.
