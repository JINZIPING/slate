import Foundation

struct BackupChange: Equatable, Sendable {
	enum Kind: Sendable {
		case added
		case modified
		case deleted
	}

	let kind: Kind
	/// path is relative to the suites folder: a skill folder for any change inside a skill, otherwise the changed file.
	let path: String
}

enum Backup {
	/// remote returns the URL a backup pushes to, or nil when the folder is not a git repository with an origin.
	static func remote(of suites: URL) async -> String? {
		let url = (try? await Git.run(["-C", suites.path, "remote", "get-url", "origin"]))?.trimmingCharacters(in: .whitespacesAndNewlines)
		return url?.isEmpty == false ? url : nil
	}

	/// connect makes the folder a git repository if it is not one yet, then points origin at `url`.
	static func connect(_ suites: URL, to url: String) async throws(GitFailure) {
		if FilePaths.entryType(suites.appendingPathComponent(".git")) == nil {
			try await Git.run(["-C", suites.path, "init", "-b", "main"])
			let ignore = suites.appendingPathComponent(".gitignore")
			if FilePaths.entryType(ignore) == nil {
				do {
					try ".DS_Store\n".write(to: ignore, atomically: true, encoding: .utf8)
				} catch {
					throw GitFailure(message: "\(ignore.path): \(error.localizedDescription)")
				}
			}
		}
		try await Git.run(["-C", suites.path, "remote", "add", "origin", url])
	}

	/// changes lists what the next backup commits, one entry per changed skill or file outside a skill, sorted by path. `skills` holds the paths of the skill folders in the store, relative to the suites folder.
	static func changes(in suites: URL, skills: [String]) async throws(GitFailure) -> [BackupChange] {
		let status = try await Git.run(["-C", suites.path, "status", "--porcelain", "-z", "--untracked-files=all", "--no-renames"])
		let files = status.split(separator: "\0").map { entry in
			(code: entry.prefix(2), path: String(entry.dropFirst(3)))
		}
		let touchedSkills = Set(files.filter { $0.path.hasSuffix("/" + StoreScanner.skillFileName) }.map { ($0.path as NSString).deletingLastPathComponent })
		let folders = Set(skills).union(touchedSkills).sorted { $0.count > $1.count }
		let byEntry = Dictionary(grouping: files) { file in
			folders.first { FilePaths.isSameOrInside(file.path, $0) } ?? file.path
		}
		return byEntry.map { path, files in
			let kinds = Set(files.map { file -> BackupChange.Kind in
				if file.code.contains("?") || file.code.contains("A") {
					.added
				} else if file.code.contains("D") {
					.deleted
				} else {
					.modified
				}
			})
			return BackupChange(kind: kinds.count == 1 ? kinds.first! : .modified, path: path)
		}.sorted { $0.path < $1.path }
	}

	/// backUp commits every change in the folder, when there is one, and pushes the branch to origin. It returns whether it made a commit.
	static func backUp(_ suites: URL, at date: Date) async throws(GitFailure) -> Bool {
		let git = ["-C", suites.path]
		try await Git.run(git + ["add", "-A"])
		let changed = try await !Git.succeeds(git + ["diff", "--cached", "--quiet"])
		if changed {
			try await Git.run(git + ["commit", "-q", "-m", "Back up \(date.ISO8601Format())"])
		}
		try await Git.run(git + ["push", "-q", "-u", "origin", "HEAD"])
		return changed
	}
}
