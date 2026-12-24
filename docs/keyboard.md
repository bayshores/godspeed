# Keyboard shortcuts

How shortcuts work in the code. Read this before you add, change or debug a shortcut.

Most learners use the mouse, so a shortcut is always an extra, never the only way. In the app `?` opens the full list, and so do Keyboard shortcuts in the top bar's Menu and in the Help menu. Keys are fixed and cannot be changed.

A button whose action has a shortcut shows the key inside it as a key cap (`cap` in `crates/app/src/kit/keys.rs`), read from the list in `crates/app/src/kit/keymap.rs`. Tooltips carry no key, and a key is never typed by hand.

## Where the code lives

| Part | File | What it does |
|---|---|---|
| Registry | `crates/app/src/kit/keymap.rs` | `ACTIONS` lists every action as `{ id, label, scope, key }`, scope `Everywhere` or `In a lesson`. A key that fires is bound once in the frame (`bind`); a key that is only listed belongs to one surface. |
| Frame | `crates/app/src/frame/keys.rs` | Answers each action the registry binds, and Esc. |
| Shortcuts list | `crates/app/src/kit/shortcuts.rs` | The dialog `?` opens: every key of the list that this system has, one key cap per key. |
| Focus | `crates/app/src/kit/focus.rs` | Every control is a stop of the Tab order, in the order the page draws it; Enter or Space presses it. |

A key press becomes an action in three steps:

1. gpui matches the key to an action bound in the frame (`mod+b` is ⌘B on a Mac and Ctrl elsewhere).
2. The frame runs the action for the page that is open.
3. If no open page owns the action, nothing happens.

`mod` is ⌘ on a Mac and Ctrl elsewhere; both work on a Mac.

There is no conflict check. Two actions with one key would both be bound, so a new key is looked up in the list first.

An entry with no action (`listed` in the registry) is a key one surface owns, like the question rows below. It is shown in the shortcuts list only, so arrow keys stay free on every other page.

## Rules

- Tab moves focus as usual, through buttons, links and the rows of an open question too.
- When the control with the focus leaves the screen, the focus goes to the nearest thing still drawn around it, such as its dialog, and else to the page (`take_lost_keys` in `crates/app/src/frame/keys.rs`). A control given the focus before it is drawn gets it once it is on the screen; until then the page has it.
- An open file that covers a space's page takes the keys (`keep_file_cover` in `crates/app/src/pages/progress.rs`), but not from a sheet under the top bar or a dialog, which keeps them until it closes. When the page only became too narrow for the file beside it, as when ⌘F opens the sidebar, the keys also stay in the sidebar until they leave it.
- In a text field only shortcuts with a modifier fire, like ⌘B. Bare keys, `?` included, type normally.
- A dialog that opens closes any open menu or pop-up, since those are drawn over it (`Open::new` in `crates/app/src/kit/dialog.rs`).
- The shortcuts list and About godspeed open on top of a dialog that is open, one of the two at a time. Closing them gives the keys back to that dialog.
- A page change closes any open menu or pop-up card, whoever moved the page, but not a sheet under the top bar (`close_menus_for` in `crates/app/src/frame/popups.rs`).
- While a menu, a pop-up card or a sheet under the top bar is open, the page's bare keys do nothing: the question rows' keys, Enter for the next key and the Graph's zoom keys (`on_frame_key_down` in `crates/app/src/frame/keys.rs`).
- While a dialog has the keys, the page behind it holds still: a shortcut, a menu item or a mouse's side button that goes somewhere or changes the page does nothing (`unless_dialog` in `crates/app/src/frame/keys.rs`, for the Mac's menu bar, a row of its countdown and `/open` in the terminal too). The keys of the window and the app still work: Quit, closing, minimizing and zooming the window, full screen, the text size, the shortcuts list, About godspeed, Report a bug and Open godspeed folder. First-run setup draws no page, so an item of the Mac's menu bar that goes somewhere does nothing there either, while the shortcuts list and About godspeed open over it. ⌘G also closes the Graph while the Graph's All facts has the keys.
- One Esc does one thing. The top open layer handles it first: a dialog, a menu or pop-up, the focused field's own action, then the page's own. A sidebar lying over the page is above the chat's Find, and a chat's open Find is a layer over the chat, so Esc closes the sidebar first, then Find, and only then stops a running reply (`dismiss` in `crates/app/src/frame/keys.rs`). On a space's page Esc leaves a field first, then closes the sidebar lying over the page, then the open file that covers the page. With Find open, Esc closes Find wherever the focus is, and the composer keeps its caret; from Find's own field the focus goes to the window. A diagram, figure, page, plan or problem shown large over the chat closes with Esc wherever the focus is, before Esc stops a running reply. Opening Find closes it first, since it covers the chat Find searches.
- In Settings, Esc closes any open inline editor, confirmation, or full-page instructions view in the active tab first; with nothing open inside Settings, Esc leaves Settings for the previous page (or the start space when there is no earlier page).
- With nothing open, Esc stops the running reply at once (`esc_target`, `crates/app/src/derive/lesson.rs`), like the Stop button, and what it wrote stays. On a waiting question or an open problem, Esc asks first (Skip question or Discard problem); an active in-stream check card also has its own Skip key directly on the card.
- In first-run setup Return goes on to the next step only while no control, field or dialog has the focus (`answering_setup_keys` in `crates/app/src/frame/first_run.rs`). One that has it keeps its own Return.
- The focus ring shows after Tab and never after a click (`crates/app/src/kit/focus.rs`).

## Key map

| Action | Key | Who handles it |
|---|---|---|
| Open Settings | ⌘, | `frame/keys.rs`, goes to Settings |
| Search chats | ⌘⇧F | `frame/keys.rs` opens the Search sheet (`crates/app/src/kit/search.rs`) on every page with the top bar; first-run setup, which has no bar, does not bind it |
| Go to Graph | ⌘G | `frame/keys.rs`, goes to the Graph page |
| New chat | ⌘N | `frame/keys.rs`, focuses the open space's "Ask anything" composer, else the start space's; with no space open the window makes one and focuses its Ask box |
| Show or hide Chats and files | ⌘B | `frame/sidebar.rs` (`toggle_sidebar`): opens or closes the sidebar of the open space, beside the page or, in a narrow window, over it |
| Rename session | F2 | `frame/keys.rs`, the open lesson or chat (`start_rename`) |
| Show or hide all your thinking | ⌘T | `frame/keys.rs`, the open lesson (`toggle_thinking`) |
| Find | ⌘F | the open page: the sidebar with its Find field on a space's page, Find in the Graph's foot row (`crates/app/src/kit/graph/bar.rs`), Find in the top bar of Files (`crates/app/src/look/quiet/bar_find.rs`), or text Find in a lesson (`crates/app/src/pages/lesson_find.rs`) |
| Show keyboard shortcuts | ? | `frame/keys.rs` opens the list, which the top bar's Menu line and the Help menu open too |

On the Mac the menu bar owns ⌘, (godspeed, Settings…), ⌘N (File, Study), ⌘⇧F (File, Search Chats), ⌘G (Go, Graph), ⌘[ (Go, Back) and ⌘] (Go, Forward) (`crates/app/src/os/menus.rs`). Help, Keyboard Shortcuts has no key: a bare `?` would take it from the field being typed in. It opens the same list as the `?` key, on every system.

On Windows and Linux a lone Alt, pressed and released with no other key, mouse press or window switch in between, shows or hides the menu row above the top bar (`crates/app/src/os/lone_alt.rs` decides, `crates/app/src/frame/menu_row.rs` listens); Esc or a pick hides the row again.

Search chats opens the Search sheet under the top bar's magnifier, over every space (lessons are chats too); the magnifier's tip names ⌘⇧F. Its field keeps the keys, so the results are not stops of the Tab order: one result is lit, the first match as the words change, ↑/↓ or the pointer move the light, the list scrolls to keep it in view, and Enter opens it. Space types in the field.

## Keys that are only listed

Some rows of the list have no action (`listed` in the registry) and are never dispatched by the frame; each is handled where it happens. Their `key` is only what the list draws as key caps.

| Row | Keycaps | Who handles it |
|---|---|---|
| Pick an answer by its number | 1-9 | `crates/app/src/kit/lesson/choice_keys.rs`, see below |
| Keep the calculator's answer, shown after a sum ending in `=` | Tab | the lesson's math box (calculator) |
| Magnify the page, or pinch | ⌘ Scroll (Ctrl on Windows) | `crates/app/src/frame/magnify.rs` |

## Graph topics

The Graph page's picture (`crates/app/src/pages/graph_keys.rs`) is one Tab stop: the topic last moved to or picked, else the leftmost one. Focus stays on a topic while its panel opens beside the picture. When the panel takes the picture's place, focus moves to the panel's Close, and closing gives it back to the topic.

| Key | What it does |
|---|---|
| Tab | Moves focus into the picture, on one topic, and out again. |
| ← → ↑ ↓ | Moves to the nearest topic in that direction; zoomed in, one outside the view comes into it. |
| Enter or Space | Picks the topic and opens its panel. Pressed on the picked topic, closes it. |
| Esc | In Find's field in the foot row, clears and closes Find, returns focus to the Find key, and keeps any open panel. Otherwise, in this order: takes back All facts' delete question, closes All facts, takes back the panel's delete question, closes the open fact, then the open topic, then flies a zoomed-in picture back to the whole space. A question whose delete is running stays. |
| + or =, -, 0 | Zoom in, zoom out, and back to the whole space (`crates/app/src/pages/graph_keys.rs`). They pause while All facts is open, while a panel takes the picture's place, and while typing in Find. |

## Question rows

While a question is open, the lesson's question card owns these keys (`crates/app/src/kit/lesson/choice_keys.rs`). The rows of a choice problem use the same keys; there Enter sends. They work only when focus is not in a text field and no menu or pop-up is open, never with a modifier held, and never in a read-only chat (one in no space), whose keys show switched off.

| Key | What it does |
|---|---|
| 1 to 9 | Picks that option. Pressed again on a one-answer question, clears the pick. |
| ↑/↓ | Walk the options, from the option that has the focus if one does, and take the focus along. Stops at the ends. |
| ←/→ | Change the "How sure?" level on a quiz, once an answer is picked. |
| Space | Acts on the walked row like a click. With the focus on another control, such as Skip, it presses that control. |
| Enter | Submits the walked choice on the in-stream check card (`Answer`), once there is a pick. With the focus on another control, it presses that control. In a written check's "Your answer" field, ⌘Enter (Ctrl+Enter on Windows and Linux) submits the answer. |
| Tab | Moves the focus to the next control in the page's order: through the options, then the check card's controls and the foot composer. |

From the written check field, Tab moves on as usual to Stuck?, Skip, and Answer.

## The writing row and next keys

With no question or problem open, Enter away from a text field presses the next key, when one shows: "Continue" or "Next problem" after a problem given up (once its solution is read) or discarded, or "Start again", except in a read-only chat. Enter in the foot "Ask anything" box always sends a chat message (or steers a running reply) via `Send` (`crates/app/src/kit/lesson/foot.rs`) and never grades an open check card; Shift+Enter makes a new line.
