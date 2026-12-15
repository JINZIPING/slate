# Slate

Slate 2.0 is a cross-platform desktop app (macOS & Windows) for managing local AI agent skills (`SKILL.md` format). Built with **Tauri 2** (Rust `slate-core` + React 19 + TypeScript + Tailwind CSS), it keeps your skills in one local store, groups them into named slates, and performs managed project-level sync via your global `skills` CLI.

## Features

- **Store & Inline Editor**: browse every skill in `~/.agents/skills-suites` in collapsible groups, inspect its full file tree, and view `SKILL.md` as rendered Markdown or edit files inline with atomic save (`Cmd/Ctrl+S`). Create, rename, or trash groups and move or trash skills; duplicate skill names are marked, and slates automatically follow renamed groups or moved skills.
- **Import**: import skills from local folders, Git repositories (`owner/repo`, HTTPS, or SSH URLs), or pasted `npx skills add <source> [--skill <name>]` commands. Slate scans for every folder containing `SKILL.md`, strips `.git` directories, and lets you resolve conflicts (`replace` or `skip`) before copying into your chosen group.
- **Slates & Managed Project Sync**: organize skills into named slates, bind one or more local projects, and select target agents (such as `claude-code`, `cursor`, `codex`, `windsurf`, `gemini-cli`, or custom agents). All project writes, multi-agent symlinks, and Windows Junctions are delegated to your global `skills` CLI (`skills add` / `skills remove`).
  - **Diff Preview**: review `+ added`, `~ updated`, `- removed`, and read-only `external` skills before syncing.
  - **Partial-Failure Idempotency**: sync snapshots are committed per skill so failed items can be retried cleanly without redoing completed ones.
  - **Safe by Default**: Managed mode only removes skills previously synced by the slate and leaves externally installed skills untouched; an optional **Mirror** mode is available when you want to remove unlisted skills as well.
- **Git SSH Backup**: connect a remote repository once in Settings, review changes grouped by skill (`added`, `modified`, `deleted`), and commit & push `~/.agents/skills-suites` over SSH using your existing SSH keys.
- **CLI Environment Detection & Guided Install**: automatically detects `git`, `node`, `npm`, and the global `skills` CLI on startup (including login-shell `PATH` resolution on macOS and windowless subprocess execution on Windows), with one-click in-app install/upgrade (`npm install -g skills`) and custom path overrides in Settings.

## Requirements

- **OS**: macOS or Windows
- **Node.js & `skills` CLI**: Node.js with the global `skills` CLI (`npm install -g skills`, or install directly from within the Slate UI)
- **Git**: `git` in your `PATH` (used for Git repository imports and SSH backups)

## Install

Download the installer for your platform from [GitHub Releases](https://github.com/JINZIPING/slate/releases):

- **macOS**: `.dmg` (Universal binary for Apple Silicon & Intel)
- **Windows**: `.msi` or NSIS `.exe` installer

## How it works & Data compatibility

Slate 2.0 is **100% compatible** with data created by legacy macOS Slate. All shareable assets remain in `~/.agents/skills-suites/`:

```text
~/.agents/skills-suites/
├── <skill>/        # a skill: a folder with a SKILL.md
├── <group>/        # a group folder holding skills
│   └── <skill>/
└── slates.json     # your slates (POSIX '/' relative paths)
```

`slates.json` keeps the exact same schema:

```json
{
  "slates": [
    { "name": "backend", "skills": ["code-review", "db/postgres-schema"] }
  ]
}
```

Machine-local project bindings, selected target agents, and per-skill content hash snapshots are stored separately in the platform App Data directory as `sync-state.json` (outside `~/.agents/skills-suites/`), so machine-specific project paths never pollute your Git backup repository.

## Development & Build from source

### Prerequisites

- Node.js 22+ and `pnpm`
- Rust stable toolchain (`rustup`)
- Platform Tauri 2 build prerequisites (Xcode Command Line Tools on macOS; Visual Studio C++ Build Tools & WebView2 on Windows)

### Commands

```sh
# Install frontend dependencies
pnpm install

# Run the desktop app in development mode
pnpm tauri dev

# Build production desktop installers (.dmg on macOS, .msi/.exe on Windows)
pnpm tauri build

# Run Rust workspace tests (slate-core + src-tauri)
cargo test --workspace

# Type-check and build the frontend bundle
pnpm build
```

### Architecture

- `crates/slate-core/` — Pure Rust core library (zero Tauri dependency): store scanning, atomic editor, importer, slates config, sync engine, CLI environment detection, and Git backup.
- `src-tauri/` — Thin Tauri 2 desktop host exposing IPC commands, streaming events, and native dialogs.
- `src/` — React 19 + TypeScript + Tailwind CSS frontend.

## CI & Releasing

- **CI** ([`.github/workflows/tauri-ci.yml`](.github/workflows/tauri-ci.yml)): runs `pnpm build`, `cargo test --workspace`, and `cargo check --workspace` on both `macos-latest` and `windows-latest` for pushes to `main` and pull requests (changes only under `site/` are skipped).
- **Release** ([`.github/workflows/tauri-release.yml`](.github/workflows/tauri-release.yml)): triggered on `v*` tag pushes or manual `workflow_dispatch`; checks that the tag is `vX.Y.Z` or `vX.Y.Z-beta.N` and matches the app version, builds a Universal macOS `.dmg` and a Windows NSIS `.exe` via `tauri-apps/tauri-action`, and attaches them to a draft GitHub Release. Beta tags become prereleases, which the in-app updater never offers; only stable releases reach installed copies.
- **Site** ([`.github/workflows/site-deploy.yml`](.github/workflows/site-deploy.yml)): builds the website in `site/` (Astro) and deploys it to Cloudflare Pages (project `slate`) at [slate.sharkshark-studio.xyz](https://slate.sharkshark-studio.xyz) on pushes to `main` that touch `site/`, and again whenever a release is published, since the page bakes in the latest download links. Needs the `CLOUDFLARE_API_TOKEN` secret and the `CLOUDFLARE_ACCOUNT_ID` variable.

## License

[MIT](LICENSE)
