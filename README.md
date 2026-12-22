<p align="center">
  <img src="design/app-icon.svg" width="128" height="128" alt="Slate app icon">
</p>

<h1 align="center">Slate</h1>

<p align="center">
  <b>All your agent skills, one slate.</b><br>
  A desktop app for the <a href="https://github.com/vercel-labs/skills">agent skills</a> your coding agents use:
  keep them in one place, group them into slates,<br>
  and keep every project up to date for Claude Code, Cursor, Codex and more.
</p>

<p align="center">
  <a href="https://github.com/JINZIPING/slate/releases/latest"><img src="https://img.shields.io/github/v/release/JINZIPING/slate?label=download&color=3b4a54" alt="Latest release"></a>
  <img src="https://img.shields.io/badge/platform-macOS%20%7C%20Windows-53646f" alt="Platform: macOS and Windows">
  <a href="https://github.com/JINZIPING/slate/actions/workflows/tauri-ci.yml"><img src="https://github.com/JINZIPING/slate/actions/workflows/tauri-ci.yml/badge.svg" alt="CI"></a>
  <a href="https://slate.sharkshark-studio.xyz"><img src="https://img.shields.io/badge/website-slate.sharkshark--studio.xyz-6e808c" alt="Website"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/JINZIPING/slate?color=8a9aa5" alt="MIT license"></a>
</p>

<p align="center">
  <a href="https://slate.sharkshark-studio.xyz"><b>Website</b></a> ·
  <a href="https://github.com/JINZIPING/slate/releases/latest"><b>Download</b></a> ·
  <a href="#getting-started"><b>Getting started</b></a> ·
  <a href="#faq"><b>FAQ</b></a>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/screenshot-dark.png">
    <img src="docs/images/screenshot-light.png" width="900" alt="The Slate window: a slate named backend with its skills in groups, and two linked projects with their sync status">
  </picture>
</p>

A **skill** is a folder with a `SKILL.md` that teaches a coding agent how to do one kind of task, such as reviewing code or designing a database schema. A **slate** is a named set of skills, such as `backend` or `writing`, that you link to the projects that need it.

Installing skills by hand gives every project its own copy. When you improve a skill, you have to find and update each copy yourself, and it is easy to lose track of which project has which version. Slate keeps the original of every skill in one place, shows which projects are out of date, and updates them in one step after showing you exactly what will change. Under the hood it runs the same open [`skills`](https://github.com/vercel-labs/skills) CLI you would use yourself, so nothing is locked in.

## Features

- **One store for every skill.** Browse your skills in collapsible groups, read `SKILL.md` rendered, or edit files right in the app. Rename and move freely; your slates follow along. Deleted skills go to the system Trash.
- **Import from anywhere.** Add skills from a local folder (such as `~/.claude/skills`), a Git repository, or a pasted `npx skills add …` command. Slate finds every skill inside and asks before replacing anything.
- **Slates for each kind of work.** Group skills into slates, then link each slate to the projects that need it and choose which agents each project uses. The built-in **Global** slate holds the skills you want in every project.
- **Know what is out of date.** After you edit a skill, every linked project that still has the old version shows *N to sync*.
- **Preview, then sync.** See what will be added, updated and removed before anything is written, then sync to Claude Code, Cursor, Codex, Windsurf, Antigravity, GitHub Copilot, or any other agent the `skills` CLI supports.
- **Safe by default.** Syncing only removes skills that Slate added, and leaves skills you installed another way alone. When a global skill has to be replaced, your copy goes to the Trash.
- **Back up with Git.** Push your whole skill library to a Git repository over SSH, with the changes listed skill by skill before each commit. Open one to see its diff.
- **Signed updates.** New versions are offered and installed from inside the app.

## Install

Download the latest version from the [website](https://slate.sharkshark-studio.xyz) or [GitHub Releases](https://github.com/JINZIPING/slate/releases/latest). Slate is free and open source.

| Platform | Download | Notes |
|---|---|---|
| macOS (Apple silicon or Intel) | `Slate_x.y.z_universal.dmg` | Open it and drag Slate to Applications. Signed and notarized by Apple. |
| Windows 10/11 (64-bit) | `Slate_x.y.z_x64-setup.exe` | Run the installer. It isn't code-signed yet, so if SmartScreen stops it, choose **More info → Run anyway**. |

Linux isn't supported yet.

**Requirements.** Slate installs skills through the [`skills`](https://github.com/vercel-labs/skills) CLI, so you need [Node.js](https://nodejs.org) with npm. On first launch Slate looks for the CLI (on macOS it uses the PATH from your login shell) and can run `npm install -g skills` for you. If that fails with a permissions error, install it yourself from a terminal. `git` is only needed to import from a Git repository or to use Backup.

## Getting started

1. **Import your skills.** Click Import and choose a folder that holds skills (for example `~/.claude/skills`), a Git repository, or paste an `npx skills add …` command. They land in your store, under a group you pick.
2. **Make a slate.** Click **New Slate**, name it, and use **Edit Skills…** to choose its skills.
3. **Link a project.** Click **Link Project…**, pick the project folder, and choose the agents that project uses.
4. **Sync.** Click **Sync…** on the project, check the preview, and apply. Next time you edit a skill, the project shows *N to sync* until you sync again.

## How it works

Slate has no account and no database. Your skills are plain folders on disk, and your slates are one small JSON file:

```text
~/.agents/skills-suites/
├── code-review/
│   └── SKILL.md
├── db/                 # a group
│   ├── postgres-schema/
│   └── redis-patterns/
└── slates.json         # your slates
```

You can read and edit these files yourself, or keep the whole folder in Git.

When you sync a project, Slate runs `skills add` and `skills remove` in the project. Each project gets its own copy of its skills in the folders its agents read (such as `.claude/skills/` and `.agents/skills/`), exactly as if you had run the CLI by hand. Commit those folders if you want teammates to get the skills; Slate doesn't need them committed.

The built-in **Global** slate works the same way with `skills add -g`, so its skills are available in every project on your machine. If a skill with the same name is already installed, the preview marks it **Replace** and your copy goes to the Trash first. The Global page also lists skills that were installed outside Slate, so you can add them to Global, copy them to your Store, or uninstall them to the Trash.

Which projects you linked, and which version of each skill they last got, is stored on your machine only, outside the folder above, so a backup never contains your local paths.

## FAQ

**Which agents does Slate support?**
The presets are Claude Code, Cursor, Codex, Windsurf, Antigravity and GitHub Copilot. Under **Other…** you can enter any other agent ID the `skills` CLI supports.

**Will syncing delete skills I installed myself?**
No. By default a slate only removes skills it added to a project; the sync preview lists anything installed some other way as left as is. If you want a project to match the slate exactly, turn on **Mirror mode** in the sync preview. Mirror mode removes every skill in the project that isn't in this slate, including skills from another slate linked to the same project, so check the preview before you apply. Slate remembers the choice per project.

**Does Slate collect data or need the internet?**
Slate itself has no account and no telemetry. It goes online to check for updates when it starts, and when you import from Git, install the `skills` CLI, sync, or back up. The `skills` CLI that Slate runs sends anonymous usage telemetry of its own; see [its README](https://github.com/vercel-labs/skills#telemetry) for what it sends and how to turn it off.

**How do updates work?**
Slate checks for a new version when it starts, and you can check any time in Settings. Updates are signed and come from this repository's GitHub Releases. Only stable releases are offered; beta builds are on the [Releases](https://github.com/JINZIPING/slate/releases) page for anyone who wants to try them.

**How do I back up and restore my skills?**
In Settings, connect a Git repository with an SSH remote (`git@…`; HTTPS isn't supported). Backup only pushes, so start with an empty repository. To restore on a new machine, clone it before opening Slate:

```sh
git clone git@github.com:you/your-skills.git ~/.agents/skills-suites
```

**I moved or renamed a project folder.**
The project shows *Missing folder*. Choose **Locate Folder…** from its menu and pick the new location; its sync history is kept.

**How do I uninstall?**
On macOS, delete Slate from Applications; on Windows, remove it in Settings → Apps. Your skills stay in `~/.agents/skills-suites/`, and skills already synced into projects or installed through Global stay where they are; unlinking a project doesn't remove them. To remove global skills, take them out of Global and sync before you uninstall. Slate's own records of linked projects are in `~/Library/Application Support/dev.slate.app/` on macOS and `%APPDATA%\dev.slate.app\` on Windows; delete that folder to remove them.

**Where do I report a bug or ask for a feature?**
Open an [issue](https://github.com/JINZIPING/slate/issues/new/choose).

**I used the earlier macOS-only Slate (0.x). How do I upgrade?**
Download the current version and install it over the old one; it won't update on its own. Your skills and slates in `~/.agents/skills-suites/` are read as they are.

## Contributing

Slate is built with Tauri 2: a Rust core and a React + TypeScript interface. To build it, find your way around the code, or send a pull request, see [CONTRIBUTING.md](CONTRIBUTING.md).

## License

[MIT](LICENSE)
