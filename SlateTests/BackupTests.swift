import Foundation
import Testing
@testable import Slate

struct BackupTests {
	let box: Sandbox

	init() throws {
		box = try Sandbox()
	}

	/// connect connects the suites folder to `remote` and gives its repository a committer, so a test does not depend on the user's git identity.
	private func connect(to remote: URL) async throws {
		let suites = box.paths.suites
		try await Backup.connect(suites, to: remote.path)
		try await Git.run(["-C", suites.path, "config", "user.name", "test"])
		try await Git.run(["-C", suites.path, "config", "user.email", "test@example.com"])
	}

	private func commits(in remote: URL) async throws -> Int {
		Int(try await Git.run(["--git-dir", remote.path, "rev-list", "--count", "main"]).trimmingCharacters(in: .whitespacesAndNewlines)) ?? 0
	}

	@Test func connectsThenPushesOnlyWhenSomethingChanged() async throws {
		try box.skill("suites/store/pdf", name: "pdf")
		try box.write("suites/slates.json", "{}")
		let remote = box.url("remote.git")
		try await Git.run(["init", "-q", "--bare", "-b", "main", remote.path])
		let suites = box.paths.suites
		#expect(await Backup.remote(of: suites) == nil)

		try await connect(to: remote)
		#expect(await Backup.remote(of: suites) == remote.path)
		#expect(try await Backup.backUp(suites, at: .now))
		#expect(try await commits(in: remote) == 1)
		#expect(try await Git.run(["--git-dir", remote.path, "ls-tree", "-r", "--name-only", "main"]).split(separator: "\n") == [".gitignore", "slates.json", "store/pdf/SKILL.md"])

		#expect(try await !Backup.backUp(suites, at: .now))
		try box.write("suites/slates.json", "{\"slates\":[]}")
		#expect(try await Backup.backUp(suites, at: .now))
		#expect(try await commits(in: remote) == 2)
	}

	@Test func listsChangesBySkill() async throws {
		try box.skill("suites/store/tools/kept", name: "kept")
		try box.write("suites/store/tools/kept/notes.md", "old")
		try box.skill("suites/store/gone", name: "gone")
		try box.write("suites/slates.json", "{}")
		let remote = box.url("remote.git")
		try await Git.run(["init", "-q", "--bare", "-b", "main", remote.path])
		let suites = box.paths.suites
		try await connect(to: remote)
		_ = try await Backup.backUp(suites, at: .now)

		try box.write("suites/store/tools/kept/notes.md", "new")
		try box.write("suites/store/tools/kept/extra.md", "x")
		try FileManager.default.removeItem(at: box.url("suites/store/gone"))
		try box.skill("suites/store/tools/fresh", name: "fresh")
		try box.write("suites/slates.json", "{\"slates\":[]}")

		let changes = try await Backup.changes(in: suites, skills: ["store/tools/kept", "store/tools/fresh"])
		#expect(changes == [
			BackupChange(kind: .modified, path: "slates.json"),
			BackupChange(kind: .deleted, path: "store/gone"),
			BackupChange(kind: .added, path: "store/tools/fresh"),
			BackupChange(kind: .modified, path: "store/tools/kept"),
		])
	}
}
