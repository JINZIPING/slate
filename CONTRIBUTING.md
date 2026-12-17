# Contributing to Slate

Thanks for helping. This page covers building Slate from source, finding your way around the code, sending a pull request, and how CI and releases work. For what Slate is and how to use it, see the [README](README.md).

## Build from source

### Prerequisites

- Node.js 22+ and pnpm 10 (`corepack enable` picks up the version pinned in `package.json`)
- Rust stable (`rustup`)
- Git 2.28 or later (the backup tests run real `git`)
- Tauri 2 platform prerequisites: Xcode Command Line Tools on macOS; Visual Studio C++ Build Tools and WebView2 on Windows

macOS and Windows are supported. Linux is untested and not supported yet.

> [!WARNING]
> A development build uses your real data. `pnpm tauri dev` reads and writes `~/.agents/skills-suites/` and the same app-data folder as an installed Slate, so trashing, moving or syncing in a dev build changes your actual skills and projects. Back up `~/.agents/skills-suites/` first, or work with throwaway projects.

### Commands

Run these in order on a fresh clone. The Rust crates embed the built frontend, so `dist/` must exist before any `cargo` command.

```sh
pnpm install                 # frontend dependencies
pnpm build                   # type-check (tsc) and build the frontend into dist/
cargo test --workspace       # Rust tests (slate-core + src-tauri)
cargo fmt --all --check      # formatting, also checked in CI
pnpm tauri dev               # run the app with hot reload
```

To build an installer locally:

```sh
pnpm tauri build --config '{"bundle":{"createUpdaterArtifacts":false}}'
```

The override skips the signed update package, which needs the project's private signing key. A local build targets your own machine: on macOS an `.app` and `.dmg` for your architecture (the universal build is made in CI), on Windows an MSI and an NSIS installer.

### Website

`site/` is the website at [slate.sharkshark-studio.xyz](https://slate.sharkshark-studio.xyz), an Astro static site with its own `package.json` and lockfile (it is not a pnpm workspace):

```sh
pnpm --dir site install
pnpm --dir site dev          # http://localhost:4321
```

The build reads the latest release and the star count from the GitHub API. Without a `GITHUB_TOKEN` it uses the anonymous API (60 requests an hour) and falls back to links to the Releases page.

## Architecture

Slate is a Tauri 2 app: a Rust core, a thin desktop host, and a React frontend.

| Path | What it is |
|---|---|
| `crates/slate-core/` | Pure Rust library with no Tauri dependency, and all the logic: store scanning (`store.rs`), the atomic file editor (`editor.rs`), importer (`importer.rs`), slates config (`slates.rs`), sync engine (`sync_engine.rs`), unmanaged global skill discovery/migration/removal (`global_skills.rs`), CLI detection (`cli_env.rs`), Git backup (`backup.rs`), and `runner.rs`. |
| `src-tauri/` | The desktop host: IPC commands in `src/commands/`, registered in `src/lib.rs`; plugin permissions in `capabilities/default.json`; app config and the updater in `tauri.conf.json`. |
| `src/` | React 19 + TypeScript + Tailwind CSS. `api/client.ts` is the typed wrapper around every IPC command; screens and dialogs are in `components/`. |
| `site/` | The website (see above). |

`runner.rs` holds the `CliRunner` abstraction for every subprocess (`skills`, `git`, `npm`). It recovers the user's PATH from their login shell on macOS and hides console windows on Windows; new subprocess calls must go through it.

### Where a change goes

A feature that the UI calls into usually touches four places:

1. the logic, in `crates/slate-core/src/<module>.rs`, with a unit test next to it;
2. a command wrapper in `src-tauri/src/commands/<area>.rs`;
3. its registration in `generate_handler!` in `src-tauri/src/lib.rs`;
4. a typed function in `src/api/client.ts`, used from `src/components/`.

### Data layout

Everything a user would share or back up lives in `~/.agents/skills-suites/`:

```text
~/.agents/skills-suites/
├── <skill>/        # a skill: a folder with a SKILL.md
├── <group>/        # a group folder holding skills
│   └── <skill>/
└── slates.json     # slates (POSIX '/' relative paths)
```

`slates.json` keeps the same schema as the original macOS Slate:

```json
{
  "slates": [
    { "name": "backend", "skills": ["code-review", "db/postgres-schema"] }
  ]
}
```

Machine-local state (project bindings, global target agents, and per-skill content-hash snapshots) is stored as `sync-state.json` in the platform app-data directory for the identifier `dev.slate.app`, so machine-specific paths never end up in a user's Git backup. Changing the identifier would move that folder and lose every user's linked projects, so don't. `slates.json` also carries an optional top-level `global` object (`{ "skills": [...] }`) for the built-in Global slate.

### Sync

Project writes, multi-agent links and Windows junctions all go through the user's global [`skills`](https://github.com/vercel-labs/skills) CLI (`skills add` / `skills remove`); Slate is a store and interface on top of it, not a replacement, and it does not touch `skills-lock.json`. The sync engine computes a plan (`+ added`, `~ updated`, `- removed`, read-only `external`), shows it for review, and records a snapshot per skill, so a partial failure can be retried without redoing the skills that already succeeded. Managed mode only removes skills the slate itself synced; Mirror mode also removes unlisted ones.

Global sync (`skills add -g`) is always Managed. The CLI overwrites and deletes same-named folders in the user's home without asking, and writes `~/.agents/skills` whenever it targets more than one folder, so Slate moves anything it did not install to the Trash before an add and skips the CLI when a removal would reach a copy that isn't Slate's. `global_install_dirs` in `sync_engine.rs` lists what the CLI writes; check it against the CLI when either changes. Adding an already installed skill from the Global page installs it right away, without the sync preview.

## Pull requests

- For anything bigger than a small fix, open an issue first so we can agree on the approach.
- Logic changes in `slate-core` come with a unit test there. All current tests live in `slate-core`; `src-tauri` and the frontend have none, so for UI changes describe how you tested and add a screenshot.
- CI must pass on macOS and Windows: `pnpm build`, `cargo test --workspace`, `cargo check --workspace` and `cargo fmt --all --check`.
- Code style: rustfmt defaults for Rust; TypeScript is checked by `tsc` through `pnpm build`. There is no frontend linter.
- Commit messages are plain imperative sentences describing the change (for example "Keep skills at the top of the suites folder"), not Conventional Commits.

Report security problems privately as described in [SECURITY.md](SECURITY.md), not in an issue.

## CI and releasing

- **CI** ([`tauri-ci.yml`](.github/workflows/tauri-ci.yml)): runs `pnpm build`, `cargo fmt --all --check`, `cargo test --workspace` and `cargo check --workspace` on `macos-latest` and `windows-latest` for pushes to `main` and pull requests. Changes only under `site/` are skipped.
- **Release** ([`tauri-release.yml`](.github/workflows/tauri-release.yml)): runs when a `v*` tag is pushed, or by hand (`workflow_dispatch`; pick the tag as the ref to build, the `tag` input only names the release). It checks that the tag is `vX.Y.Z` or `vX.Y.Z-beta.N` and matches the app version, builds a universal macOS `.dmg` (signed and notarized) and a Windows NSIS `.exe`, and attaches them with the updater manifest to a draft GitHub Release. Beta tags become prereleases, which the in-app updater never offers; only stable releases reach installed copies.
- **Site** ([`site-deploy.yml`](.github/workflows/site-deploy.yml)): builds `site/` and deploys it to Cloudflare Pages (project `slate`) on pushes to `main` that touch `site/` or the workflow, whenever a release is published (the page bakes in the latest download links), or by hand.

### Cutting a release

1. Bump the version in `package.json`, `Cargo.toml` (workspace), `Cargo.lock` and `src-tauri/tauri.conf.json` in one commit.
2. Tag it (`git tag -a vX.Y.Z -m "Slate X.Y.Z"`) and push the tag. CI builds a draft release.
3. Check the draft's assets, then publish:
   - stable: `gh release edit vX.Y.Z --draft=false --latest`
   - beta: `gh release edit vX.Y.Z-beta.N --draft=false`
4. Publishing a stable release redeploys the website with the new download links.

### Secrets, and what a fork must change

The workflows need these repository secrets and variables, which a fork won't have:

| Workflow | Needs |
|---|---|
| Release, macOS | `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`, `APPLE_SIGNING_IDENTITY`, `APPLE_API_KEY`, `APPLE_API_ISSUER`, `APPLE_API_KEY_FILE` (the job stops early without them) |
| Release, both platforms | `TAURI_SIGNING_PRIVATE_KEY`, `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` |
| Site | `CLOUDFLARE_API_TOKEN` secret, `CLOUDFLARE_ACCOUNT_ID` variable |

CI itself needs nothing. A fork that ships its own builds must also change:

- the updater `pubkey` and `endpoints` in `src-tauri/tauri.conf.json` (generate a key pair with `pnpm tauri signer generate`);
- the `identifier` in `src-tauri/tauri.conf.json`, so it doesn't share data with the upstream app;
- for the website: `repo` in `site/src/lib/github.ts`, `site` in `site/astro.config.mjs`, and `--project-name` in `site-deploy.yml` (or disable that workflow);
- the links and badges in `README.md`.
