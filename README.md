# Slate

Slate is a small macOS app for managing agent skills. It keeps your skills in one local store, lets you group them into named slates, and writes a slate into a project's `.claude/skills` and `.agents/skills` in one step.

## Features

- **Store**: browse every skill in `~/.agents/skills-suites`, in collapsible groups, read its files, and view `SKILL.md` rendered or as text. Create a group with New Group below the list or from the list's context menu, or rename one or move it to the Trash from its context menu; slates follow a renamed group. Move skills to another group, or to the Trash, from the context menu; Command-Delete also moves them to the Trash. Skills that share a name with another skill in the store are marked.
- **Import**: from folders you pick, or from a GitHub repository (`owner/repo` or any clone URL, cloned with your git and credentials). Slate finds every skill inside (any folder with a `SKILL.md`, at any depth) and copies each skill folder, without any `.git` inside, side by side into a group you choose: an existing one, a new one, or none. If a skill's folder is already taken there, choose replace, skip, or cancel.
- **Slates**: create, rename, and delete named lists of skills from the store, adding skills one by one or a whole group at once. Skills with the same name in different groups can each go into a different slate.
- **Backup**: in Settings (Command-Comma), connect a repository once, then choose Back Up Now to review the skills and files added, modified, or deleted since the last backup, and commit `~/.agents/skills-suites` with git and push it over SSH, using your SSH keys. To restore it on another Mac, clone that repository to `~/.agents/skills-suites`.
- **Export**: write a slate into a project's `.claude/skills` and `.agents/skills`, as symbolic links into the store, or as copies in `.agents/skills` with `.claude/skills` a relative link to that folder, so the project works when shared on its own, each named after the skill, whatever folders it sits in within the store. If those directories already have skills, choose overwrite, append, or cancel.

## Requirements

macOS 14 or later. Importing from GitHub and backing up use `/usr/bin/git`, which comes with the Xcode Command Line Tools.

## Install

Download `Slate.dmg` from the [latest release](https://github.com/JINZIPING/slate/releases/latest), open it, and drag `Slate.app` to `/Applications`. Release builds are signed with a Developer ID and notarized by Apple, so they open without a Gatekeeper warning.

Slate checks for a newer release once a day, and on demand with **Slate › Check for Updates…**; it downloads the update, installs it in place, and relaunches. Versions before 0.2.0 have no updater: install 0.2.0 or later from the disk image once.

## Build from source

Requires Xcode 16 or later.

```sh
git clone https://github.com/JINZIPING/slate.git
cd slate
xcodebuild -project Slate.xcodeproj -scheme Slate -configuration Release -derivedDataPath build build
open build/Build/Products/Release/Slate.app
```

Or open `Slate.xcodeproj` in Xcode and run the `Slate` scheme.

## How it works

Slate keeps everything in `~/.agents/skills-suites/`:

```
~/.agents/skills-suites/
├── <skill>/        # a skill: a folder with a SKILL.md
├── <group>/        # a group folder holding skills
│   └── <skill>/
└── slates.json     # your slates
```

The skills sit at the top of that folder or in one level of group folders; together they are the store. Folders whose names start with a dot, such as `.git`, are not part of it.

`slates.json` lists each slate by name and the paths of its skills within the store:

```json
{
  "slates": [
    { "name": "backend", "skills": ["code-review", "db/postgres-schema"] }
  ]
}
```

A slate refers to a skill by that path, compared ignoring case, so moving or renaming a skill's folder outside Slate takes it out of its slates. Export names each skill after the `name` in its `SKILL.md` front matter, so one slate cannot hold two skills of the same name. Slate writes only to the store (when importing or renaming), to `slates.json`, to the git repository of `~/.agents/skills-suites` (when backing up), and to the two skill directories of the project you export to.

## Development

```sh
xcodebuild -project Slate.xcodeproj -scheme Slate -destination 'platform=macOS' -derivedDataPath build test
```

The core logic lives in `Slate/Core/` and is covered by the tests in `SlateTests/`; the views are in `Slate/Views/`.

## Releasing

On a Mac whose keychain holds the Developer ID Application certificate, run [`scripts/release.sh`](scripts/release.sh), then publish its disk image and appcast:

```sh
VERSION=1.0.0 NOTARY_KEY_ID=<API key ID> scripts/release.sh
gh release create v1.0.0 build/release/Slate.dmg build/release/appcast.xml --title "Slate 1.0.0" --generate-notes
```

The script archives a universal build signed with Developer ID, notarizes and staples it, and writes it into a notarized `build/release/Slate.dmg`. It signs the disk image with the Sparkle update key and writes `build/release/appcast.xml`, the feed installed copies read from the latest release. The script's header lists where it finds the notarization key, issuer ID, and update key.

The update key is an EdDSA key that Sparkle's `generate_keys` saved in the login keychain; its public half is `SUPublicEDKey` in [`Slate/Info.plist`](Slate/Info.plist). Keep a backup (`generate_keys -x <file>` exports it): without it, installed copies cannot accept another update.

The [release workflow](.github/workflows/release.yml) does the same on GitHub when run by hand on a tag. It needs these repository secrets:

| Secret | Value |
| --- | --- |
| `DEVELOPER_ID_P12_BASE64` | The Developer ID Application certificate and its private key, exported as `.p12` and base64-encoded |
| `DEVELOPER_ID_P12_PASSWORD` | The `.p12` export password |
| `NOTARY_PRIVATE_KEY` | Contents of an App Store Connect API key (`.p8`) |
| `NOTARY_KEY_ID` | That key's ID |
| `NOTARY_ISSUER_ID` | Its issuer ID |
| `SPARKLE_PRIVATE_KEY` | The update key, as `generate_keys -x` exports it |

## License

[MIT](LICENSE)
