<p align="center">
  <img src="docs/assets/banner.png" alt="godspeed, in alpha" width="640">
</p>

<p align="center">A free study app where the AI agent you already pay for (Claude Code or Codex) teaches you, and godspeed remembers what you got stuck on. It's in alpha, so things still change a lot between updates.</p>

<p align="center">
  <a href="https://github.com/bayshores/godspeed/releases/latest/download/godspeed-mac-apple-silicon.dmg"><img src="https://img.shields.io/badge/Mac_(Apple_chip)-1b324b?style=for-the-badge" alt="Download for Mac with an Apple chip"></a>
  <a href="https://github.com/bayshores/godspeed/releases/latest/download/godspeed-windows-x64-setup.exe"><img src="https://img.shields.io/badge/Windows-1b324b?style=for-the-badge" alt="Download for Windows"></a>
  <a href="https://github.com/bayshores/godspeed/releases/latest/download/godspeed-linux-x64.AppImage"><img src="https://img.shields.io/badge/Linux-1b324b?style=for-the-badge" alt="Download for Linux"></a>
</p>

<p align="center">
  <a href="https://learnatgodspeed.com/">Website</a>&emsp;
  <a href="https://github.com/bayshores/godspeed/issues">Issues</a>&emsp;
  <a href="docs/development.md">Docs</a>
</p>

<p align="center">
  <img src="docs/assets/lesson.gif" alt="Opening a Bayes' rule chat from the Probability space in godspeed, viewing the cited Lecture 04 slide beside the formula, picking an answer and confidence on a check, and seeing the feedback" width="1000">
</p>

<p align="center"><sub>A made-up probability space. Captured from the app on fixed replies, a real agent is a bit slower.</sub></p>

## Why I made this

I was using Claude to study for discrete math and kept going in circles. I'd get stuck on a counting problem, work through it with Claude, and then like ten days later get stuck on basically the same problem in a new chat that had no idea we'd already done this. I tried writing a tutoring skill so it would give hints instead of answers, but every new chat still started out knowing nothing about me, so it didn't help much.

So godspeed keeps all of that outside the chat. Your lessons, your answers, how sure you were on each one, and a graph of what you actually know all live in the app, and your agent teaches from that instead of from a blank chat.

## How it teaches

Each thing you study gets its own space with your slides, PDFs, notes and lecture recordings, so the teacher works from your actual material and not from whatever it thinks the topic is. It starts by working out where your understanding stops and builds up from there one step at a time. You guess before it explains and say how sure you are, which is how it catches the stuff you think you know but don't. Old questions come back when they're due, and godspeed grades those itself so they don't cost you any tokens.

Homework mode gives hints but won't hand you the answer, and there are mock exams too. You're never stuck on a check either, so you can answer it, skip it, or just keep talking. When you're not sure what to ask, Ideas shows what the teacher can do with the thing you're looking at, like the problem you're on, a file or a deadline, and most of them start with one press. On a Mac or Linux, you can also run `godspeed chat` in a code folder to work beside your own editor while the same chat stays live in the app, and `/test` runs a coding problem's tests whenever you save.

<table>
  <tr>
    <td width="50%"><img src="docs/assets/space.png" alt="A space's page in godspeed, with the next deadline in large words, how ready you are, the teacher's note, and a glass panel holding the lesson to go on with, the Ask box and Chats and files"></td>
    <td width="50%"><img src="docs/assets/chats-and-files.png" alt="The Chats and files sheet over a space's page, with the space's chats on one side and its files and what the teacher made on the other"></td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/assets/deadline.png" alt="A deadline's page in glass panels, with the days left, Study and Mark done, mocks, what to study weakest first with readiness, the files it covers and its lessons"></td>
    <td width="50%"><img src="docs/assets/graph.png" alt="The Graph with All spaces on, showing the topics and facts of every space at once"></td>
  </tr>
</table>

![How godspeed works: you study in the godspeed app, your own agent teaches inside it, and your data stays on your computer](docs/assets/how-godspeed-works.png)

## Good to know

You need Claude Code 2.1.331+ or Codex 0.169.0+, and on a Mac, macOS 14 or newer and an Apple chip. Windows will warn you that the app isn't signed yet (More info, then Run anyway), and Linux also has a [.deb](https://github.com/bayshores/godspeed/releases/latest/download/godspeed-linux-x64.deb).

godspeed runs your agent in its own `~/godspeed` folder so lessons stay out of your normal chats. Your agent's installed skills, plugins and MCP servers are available during lessons by default, and you can turn Own skills and tools off in Settings if you'd rather not drag extra tokens along. It isn't offline though, since your agent still talks to Claude or OpenAI like it normally does.

## Where it came from

godspeed started as a fork of [LearnHarness](https://github.com/amosblomqvist/learnharness) by Amos Blomqvist, and the way it teaches comes from there. I forked it in late October because I couldn't hook it up to the Claude plan I was already paying for and didn't want to buy API credits on top, so the first thing I changed was that your own agent does the teaching. Then I kept changing it to fit how I study, and a couple thousand commits later it's pretty much its own app.

It also got rebuilt twice along the way. LearnHarness is an Electron app, and godspeed was too until I moved it to Tauri and Rust in 0.6.1. Now it's a native app written fully in Rust with [GPUI](https://gpui.rs) (the UI framework Zed uses), so there's no web page inside it anymore and it's a lot lighter on your computer.

## Working on it

```bash
npm install                    # once, installs check tools, git hooks and script packages
node scripts/fetch-model.mjs   # once, gets the small local search model
cargo run -p gs-app            # runs the app on a data folder in the repo
npm run check                  # everything CI runs
```

The [development guide](docs/development.md) and the [architecture notes](docs/architecture/README.md) have the rest. Bugs and ideas go in [Issues](https://github.com/bayshores/godspeed/issues).

## License

[AGPL-3.0](LICENSE), same as LearnHarness.
