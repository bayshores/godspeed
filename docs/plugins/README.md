# Writing a plugin

How to write a godspeed plugin. [architecture/08.2-plugins.md](../architecture/08.2-plugins.md#82-plugins) says how the app hosts one.

godspeed is in alpha, so the plugin format can still change between updates.

## What a plugin is

A plugin is a folder with a `manifest.json` and a web page, shown in a window of its own, opened from a word on the top bar of a lesson or of a space's page. The page talks to godspeed in the MCP Apps format (protocol `2026-01-26`, JSON-RPC 2.0 over `postMessage`). No build step, no server.

| A plugin can | How |
|---|---|
| Read the open lesson | `get_context`: title, open question, last answered question, teacher's last message. |
| Keep its own data | `storage_get`, `storage_set`: small JSON values in the plugin's folder. |
| Ask the learner's agent for model work | `ask_agent`, only with `"agent"` in `uses`. |
| Read the open space's facts and lesson list | `read_space`, only with `"space"` in `uses`. |
| Reach the internet | Only hosts in `network`, over https. |

| A plugin cannot | Why |
|---|---|
| Read the learner's files | The page is sandboxed with an origin of its own (no cookies or browser storage); only the tools below reach godspeed. |
| Call anything else in godspeed | The page is served from the app's own address, which no other page can reach, and only the tools below answer it. |
| Load code from elsewhere | Scripts come only from the plugin's folder; ship any library there. |
| Open pop-ups or navigate away | On navigation godspeed stops listening and shows that it didn't load. A link to a part of the page itself (`#part`) works. |

godspeed has no model. Model work goes to the learner's agent, one request at a time, at the learner's subscription cost. Ask rarely, keep prompts small.

## A smallest plugin

Folder `hello/` with four files: the three below and `kit.mjs`, which is copied from [the template](https://github.com/bayshores/godspeed-plugins/tree/main/template) unchanged. `kit.mjs` does the handshake with godspeed, sets its colors and fonts on the page. The page shows in lessons and prints the lesson's title.

`manifest.json`

```json
{
	"id": "hello",
	"name": "Hello",
	"version": "1.0.0",
	"description": "Shows the title of the lesson you are in.",
	"author": "you",
	"entry": "index.html",
	"lesson": { "label": "Hello" }
}
```

`index.html`

```html
<!doctype html>
<html>
	<head>
		<meta charset="utf-8" />
		<title>Hello</title>
		<style>
			body {
				margin: 0;
				padding: 16px;
				background: var(--color-background-primary);
				color: var(--color-text-primary);
				font-family: var(--font-sans);
			}
		</style>
	</head>
	<body>
		<p id="out">Waiting for godspeed.</p>
		<script type="module" src="app.js"></script>
	</body>
</html>
```

`app.js`

```js
import { callTool, connect, whenContextChanges } from "./kit.mjs";

const out = document.getElementById("out");
const say = (text) => (out.textContent = text);

const show = () =>
	callTool("get_context")
		.then((context) => say(context.topic ?? "No lesson is open."))
		.catch((error) => say(error.message));

connect({ name: "hello", version: "1.0.0" })
	.then(() => {
		whenContextChanges(show);
		return show();
	})
	.catch((error) => say(error.message));
```

| `kit.mjs` call | What it does |
|---|---|
| `connect({ name, version })` | Does the handshake first. Resolves with the host context: the plugin's settings, the theme. |
| `callTool(name, args)` | Calls a host tool and resolves with its result. Fails with godspeed's reason, or after a minute without an answer. |
| `whenContextChanges(fn)` | Runs `fn` when what `get_context` gives has changed. |

The manifest has only required fields, the shape of the `bare` case in `crates/services/src/plugins/manifest.rs`. The tools are in [host-tools.md](host-tools.md#host-tools), the manifest's fields in [manifest.md](manifest.md).

## Where the page shows

No title of its own; godspeed shows the label.

| Place | The page's box |
|---|---|
| A lesson | A window of its own, opened and closed by the plugin's word on the top bar, or by its row in the menu of the word Plugins when lessons have several. |
| A space | A window of its own, opened by the plugin's word on the top bar of the space's page, or by its row in the menu of the word Plugins when the space has several. Either also shows the plugin's own page, which has Open, Focus and Close. |

The window is a fixed size and a taller page scrolls inside it.

## Trying a plugin

1. Open Settings, then Plugins.
2. Click Add. A sheet shows the listed plugins you haven't added, with Add beside each. The last row, From a folder, has Choose and works even when the list could not be loaded. Choose the folder. godspeed copies the folder. A red message says what is wrong, for example `manifest.json: id must be lowercase letters, digits and dashes, like meme-cards`.
3. The new plugin is picked in the list; its sheet shows the switch, its settings, Show folder and Remove. A plugin that is off shows nowhere, its files are not served, and `ask_agent` is refused.
4. Open it. A lesson plugin is a word in the top bar, left of Document and Find: click opens the page in a window of its own, click again closes. A space plugin is a word in the top bar of a space's page, left of Graph: click opens its window and shows the plugin's own page, where Open opens the window again. With more than one plugin for the same place, the word is Plugins and its menu names them all.
5. After changing a file, click Add, then Choose, and pick the same folder again. godspeed replaces the copy and keeps stored JSON and settings. Open the page again.

A plugin added from the list shows Update beside Remove when the list moves its entry to another tag. Update installs that tag and keeps the switch, settings and stored JSON. Nothing updates by itself; a plugin added from a folder never shows Update.

A plugin whose folder can no longer load stays in the list with its error and Remove.

A page that did not finish the handshake within 10 seconds, or that navigated away from its entry page (a link, a form or `location` change), didn't load.

Every file is served with a policy limiting the page. If a request is blocked, check:

| Policy | Effect |
|---|---|
| Scripts and styles | Only from your folder, plus inline ones. No `eval`. |
| Images, fonts, audio and video | Your folder, `data:` and `blob:`, and the `network` hosts. |
| `fetch` and other requests | Only the `network` hosts, over https. With none, no requests at all. |
| Frames, forms and a changed base address | Not allowed. |

## Limits

Field lengths are in [the manifest](manifest.md), tool limits in [Host tools](host-tools.md#host-tools), the 10 second handshake under [Trying a plugin](#trying-a-plugin).

| Limit | Value |
|---|---|
| `manifest.json` | 64 KB |
| Files in a plugin | 1000 |
| A plugin's size | 20 MB |
| Names in the folder | Hidden files and folders (leading dot) left out. A link is refused. Nothing at the top of the folder may be named `data`, in any letter case (the plugin's storage). |

## The files in this folder

| File | Read when |
|---|---|
| [manifest.md](manifest.md) | You write or change `manifest.json`. |
| [host-tools.md](host-tools.md) | Your page reads the lesson, keeps data, asks the agent or follows the app's look, or sends the messages itself instead of using `kit.mjs`. |
| [getting-listed.md](getting-listed.md) | You want the plugin on the list in Settings, Plugins. |
