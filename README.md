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

## What using it is like

You make a space for each thing you're studying (a class, a cert, a language, whatever) and drop your lecture slides, PDFs, notes or recordings in it. Add your deadlines and Home shows what's coming up. Hit Study and the teacher figures out where your understanding stops, then goes one step at a time from there, quoting your own lecture and drawing plots when it helps. You guess before it tells you, say how sure you are, and then answer a question on your own to show you got it. Old questions come back later when they're due.

There's also homework help that gives hints but never the answer, mock exams, cheat sheets your agent makes as a PDF, a calculator in every text box, and brown noise if you want it.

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

## Getting it running

Grab it from the buttons up top and it keeps itself updated after that. You need macOS 14 or newer on a Mac, and Claude Code 2.1.331+ or Codex 0.169.0+. Open it, pick your agent under **Your teacher**, and it checks that it's installed and signed in. Your agent runs in its own `~/godspeed` folder without your other plugins and MCP servers, so it stays out of your normal chats and doesn't burn tokens on stuff it doesn't need.

On Windows you'll get a "Windows protected your PC" warning since the app isn't signed there yet, just click **More info** and then **Run anyway**. On Linux there's also a [.deb](https://github.com/bayshores/godspeed/releases/latest/download/godspeed-linux-x64.deb) if you'd rather not use the AppImage.

Everything you make stays on your computer as plain files, and there's no account or subscription. It isn't offline though, since your agent still talks to Claude or OpenAI like it normally would. Anything big your agent wants to do (run a command, change files, rework a space) waits for you to allow it first.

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
