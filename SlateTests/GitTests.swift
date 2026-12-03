import Foundation
import Testing
@testable import Slate

struct GitTests {
	let box: Sandbox

	init() throws {
		box = try Sandbox()
	}

	private struct CommandError: Error {}

	private func git(_ arguments: String..., in folder: String) throws {
		let process = Process()
		process.executableURL = URL(fileURLWithPath: "/usr/bin/git")
		process.arguments = ["-C", box.url(folder).path, "-c", "user.name=test", "-c", "user.email=test@example.com"] + arguments
		process.standardOutput = FileHandle.nullDevice
		process.standardError = FileHandle.nullDevice
		try process.run()
		process.waitUntilExit()
		if process.terminationStatus != 0 {
			throw CommandError()
		}
	}

	@Test func readsShorthandAndCloneURLs() {
		let shorthand = Repository("anthropics/skills")
		#expect(shorthand?.url == "https://github.com/anthropics/skills.git")
		#expect(shorthand?.name == "skills")
		#expect(Repository("https://github.com/o/tools.git")?.name == "tools")
		let ssh = Repository("git@github.com:o/tools.git")
		#expect(ssh?.url == "git@github.com:o/tools.git")
		#expect(ssh?.name == "tools")
		#expect(Repository("  ") == nil)
	}

	@Test func readsOnlySSHAddressesOverSSH() {
		#expect(Repository("o/suites", overSSH: true)?.url == "git@github.com:o/suites.git")
		#expect(Repository("git@github.com:o/suites.git", overSSH: true)?.url == "git@github.com:o/suites.git")
		#expect(Repository("ssh://git@host/o/suites.git", overSSH: true) != nil)
		#expect(Repository("https://github.com/o/suites.git", overSSH: true) == nil)
	}

	@Test func clonesWithHistory() async throws {
		try box.skill("origin/pdf", name: "pdf")
		try git("init", "-q", in: "origin")
		try git("add", ".", in: "origin")
		try git("commit", "-q", "-m", "init", in: "origin")
		let repository = try #require(Repository(box.url("origin").path))

		try await Git.clone(repository, into: box.url("clone/origin"))

		#expect(box.read("clone/origin/pdf/SKILL.md") == box.read("origin/pdf/SKILL.md"))
		#expect(box.type("clone/origin/.git") == .typeDirectory)
	}

	@Test func reportsGitsReasonWhenCloneFails() async throws {
		let repository = try #require(Repository(box.url("missing").path))
		do {
			try await Git.clone(repository, into: box.url("clone/missing"))
			Issue.record("expected failure")
		} catch {
			#expect(!error.message.isEmpty)
		}
	}
}
