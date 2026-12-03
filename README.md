<p align="center">
  <img src="docs/assets/banner.png" alt="godspeed, in alpha" width="640">
</p>

<p align="center">A free study app where the AI agent you already pay for (Claude Code or Codex) teaches you, and godspeed remembers what you got stuck on. It's in alpha, so things still change a lot between updates.</p>

<p align="center">
  <a href="https://github.com/bayshores/godspeed/releases/latest/download/godspeed-mac-apple-silicon.dmg"><img src="https://img.shields.io/badge/Mac_(Apple_chip)-2a2a2a?style=for-the-badge" alt="Download for Mac with an Apple chip"></a>
  <a href="https://github.com/bayshores/godspeed/releases/latest/download/godspeed-mac-intel.dmg"><img src="https://img.shields.io/badge/Mac_(Intel)-2a2a2a?style=for-the-badge" alt="Download for Mac with an Intel chip"></a>
  <a href="https://github.com/bayshores/godspeed/releases/latest/download/godspeed-windows-x64-setup.exe"><img src="https://img.shields.io/badge/Windows-2a2a2a?style=for-the-badge" alt="Download for Windows"></a>
  <a href="https://github.com/bayshores/godspeed/releases/latest/download/godspeed-linux-x64.AppImage"><img src="https://img.shields.io/badge/Linux-2a2a2a?style=for-the-badge" alt="Download for Linux"></a>
</p>

<p align="center">
  <a href="https://learnatgodspeed.com/">Website</a>&emsp;
  <a href="https://github.com/bayshores/godspeed/issues">Issues</a>&emsp;
  <a href="docs/development.md">Docs</a>
</p>

<p align="center">
  <img src="docs/assets/lesson.gif" alt="One topic of a godspeed lesson: a deadline is picked on Home, the teacher reads the lecture notes, quotes them and draws a plot, a guess on the plot is checked, a question is answered right, and the lesson stops at the end of the topic and goes back to Home" width="1000">
</p>

<p align="center"><sub>A made-up machine learning class. The teacher's replies are scripted here, a real agent is a bit slower.</sub></p>

## Why I made this

I was using Claude to study for discrete math and kept going in circles. I'd get stuck on a counting problem, work through it with Claude, and then like ten days later get stuck on basically the same problem in a new chat that had no idea we'd already done this. I tried writing a tutoring skill so it would give hints instead of answers, but every new chat still started out knowing nothing about me, so it didn't help much.

So godspeed keeps all of that outside the chat. Your lessons, your answers, how sure you were on each one, and a graph of what you actually know all live in the app, and your agent teaches from that instead of from a blank chat.

## How it teaches

Each thing you study gets its own space with your slides, PDFs, notes and lecture recordings, so the teacher works from your actual class and not from whatever it thinks the topic is. It starts by working out where your understanding stops and builds up from there one step at a time. You guess before it explains and say how sure you are, which is how it catches the stuff you think you know but don't. Old questions come back when they're due, and godspeed grades those itself so they don't cost you any tokens.

Homework mode gives hints but won't hand you the answer, and there are mock exams and cheat sheets too.

<table>
  <tr>
    <td width="50%"><img src="docs/assets/home.png" alt="Home in godspeed: the next deadline with a Study button, the week of deadlines, spaces and unfinished lessons"></td>
    <td width="50%"><img src="docs/assets/progress.png" alt="Progress for a space: the Continue card for your newest unfinished lesson, the next deadline, lesson history and fact squares"></td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/assets/deadline.png" alt="A deadline page: readiness bar, covered files, study path by day and a Take a mock button"></td>
    <td width="50%"><img src="docs/assets/files.png" alt="Files for a space: the live folder tree on the left and a file preview on the right"></td>
  </tr>
</table>

![How godspeed works: you study in the godspeed app, your own agent teaches inside it, and your data stays on your computer](docs/assets/how-godspeed-works.png)

## Good to know

You need Claude Code 2.1.331+ or Codex 0.169.0+, and macOS 14 or newer on a Mac. Windows will warn you that the app isn't signed yet (More info, then Run anyway), and Linux also has a [.deb](https://github.com/bayshores/godspeed/releases/latest/download/godspeed-linux-x64.deb).

godspeed runs your agent in its own `~/godspeed` folder without your plugins and MCP servers, so lessons stay out of your normal chats and don't drag extra tokens along. Everything stays on your computer as plain files with no account, but it isn't offline, since your agent still talks to Claude or OpenAI like it normally does.

## Where it came from

godspeed started as a fork of [LearnHarness](https://github.com/amosblomqvist/learnharness) by Amos Blomqvist, and the way it teaches comes from there. I forked it in late October because I couldn't hook it up to the Claude plan I was already paying for and didn't want to buy API credits on top, so the first thing I changed was that your own agent does the teaching. Then I kept changing it to fit how I study, and a couple thousand commits later it's pretty much its own app.

It also got rebuilt twice along the way. LearnHarness is an Electron app, and godspeed was too until I moved it to Tauri and Rust in 0.6.1. Now it's a native app written fully in Rust with [GPUI](https://gpui.rs) (the UI framework Zed uses), so there's no web page inside it anymore and it's a lot lighter on your computer.

## Working on it

```bash
node scripts/fetch-model.mjs   # once, gets the small local search model
cargo run -p gs-app            # runs the app on a data folder in the repo
npm run check                  # everything CI runs
```

The [development guide](docs/development.md) and the [architecture notes](docs/architecture/README.md) have the rest. Bugs and ideas go in [Issues](https://github.com/bayshores/godspeed/issues).

## License

[AGPL-3.0](LICENSE), same as LearnHarness.
