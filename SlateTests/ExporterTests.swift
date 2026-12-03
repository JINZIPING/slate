import Foundation
import Testing
@testable import Slate

struct ExporterTests {
	let box: Sandbox
	let exporter: Exporter

	init() throws {
		box = try Sandbox()
		exporter = Exporter(paths: box.paths, home: box.url("home"))
		try box.mkdir("home")
		try box.mkdir("project")
		try box.skill("suites/store/pdf", name: "pdf-tools")
		try box.skill("suites/store/group/review", name: "code-review")
	}

	private var store: StoreState { StoreScanner.scanStore(at: box.store) }
	private var project: URL { box.url("project") }
	private let work = Slate(name: "work", skills: ["pdf", "group/review"])

	private func ready(_ mode: ExportMode, _ slate: Slate? = nil) throws -> ExportPlan {
		guard case .ready(let plan) = exporter.check(slate: slate ?? work, store: store, project: project, mode: mode) else {
			throw CheckError()
		}
		return plan
	}

	private struct CheckError: Error {}

	private func refused(_ slate: Slate? = nil, project: URL? = nil, store: StoreState? = nil) -> [String]? {
		if case .refused(let problems) = exporter.check(slate: slate ?? work, store: store ?? self.store, project: project ?? self.project, mode: .link) {
			return problems
		}
		return nil
	}

	@Test func refusesHomeAndSuites() {
		#expect(refused(project: box.url("home")) != nil)
		#expect(refused(project: box.url("suites/store")) != nil)
		#expect(refused(project: box.url("suites")) != nil)
	}

	@Test func refusesLinkedOrFileTargets() throws {
		try box.mkdir("elsewhere")
		try box.link("project/.claude/skills", to: box.url("elsewhere").path)
		try box.write("project/.agents/skills", "file")
		let problems = try #require(refused())
		#expect(problems.count == 2)
		#expect(problems[0].contains(".agents/skills"))
		#expect(problems[1].contains(".claude/skills"))
	}

	@Test func refusesMissingEntriesAndNameClashes() throws {
		try box.skill("suites/store/other/review", name: "Code-Review")
		let problems = try #require(refused(Slate(name: "s", skills: ["PDF", "gone", "group/review", "other/review"])))
		#expect(problems.count == 2)
		#expect(problems[0].contains("gone"))
		#expect(problems[1].contains("group/review, other/review"))
		#expect(refused(store: .missing) != nil)
	}

	@Test func emptySlateHasNothingToExport() {
		#expect(exporter.check(slate: Slate(name: "e", skills: []), store: store, project: project, mode: .link) == .nothingToExport)
	}

	@Test func linksIntoFreshProject() throws {
		let plan = try ready(.link)
		#expect(plan.existingTargets.isEmpty)
		try exporter.write(plan, choice: .append)
		for target in [".claude/skills", ".agents/skills"] {
			#expect(box.entries("project/\(target)") == ["code-review", "pdf-tools"])
			#expect(box.type("project/\(target)/pdf-tools") == .typeSymbolicLink)
			#expect(box.linkDestination("project/\(target)/pdf-tools") == box.store.appendingPathComponent("pdf").path)
		}
	}

	@Test func copiesIntoAgentsAndLinksClaudeToTheCopies() throws {
		try box.write("suites/store/pdf/.hidden", "h")
		try box.link("suites/store/pdf/alias.md", to: "SKILL.md")
		try exporter.write(try ready(.copy), choice: .append)
		#expect(box.linkDestination("project/.claude/skills") == "../.agents/skills")
		#expect(box.type("project/.agents/skills/pdf-tools") == .typeDirectory)
		#expect(box.read("project/.agents/skills/pdf-tools/.hidden") == "h")
		#expect(box.linkDestination("project/.agents/skills/pdf-tools/alias.md") == "SKILL.md")
		try box.write("suites/store/pdf/SKILL.md", "changed")
		#expect(box.read("project/.claude/skills/pdf-tools/SKILL.md") != "changed")
	}

	@Test func overwriteLeavesOnlyTheSlateAndKeepsStoreIntact() throws {
		try box.write("project/.claude/skills/other/SKILL.md", "x")
		try box.write("project/.claude/skills/.DS_Store", "x")
		try box.link("project/.agents/skills/old-link", to: box.url("suites/store/group/review").path)
		let storeBefore = box.snapshot("suites/store")
		let plan = try ready(.link)
		#expect(plan.existingTargets.count == 2)
		try exporter.write(plan, choice: .overwrite)
		#expect(box.entries("project/.claude/skills") == ["code-review", "pdf-tools"])
		#expect(box.entries("project/.agents/skills") == ["code-review", "pdf-tools"])
		#expect(box.snapshot("suites/store") == storeBefore)
	}

	@Test func appendKeepsOthersAndReplacesNamesIgnoringCase() throws {
		try box.write("project/.claude/skills/other/SKILL.md", "keep")
		try box.write("project/.claude/skills/PDF-Tools/SKILL.md", "old")
		try box.link("project/.claude/skills/stale", to: "../../.agents/skills/stale")
		try exporter.write(try ready(.copy), choice: .append)
		#expect(box.type("project/.claude/skills") == .typeSymbolicLink)
		#expect(box.entries("project/.agents/skills") == ["code-review", "other", "pdf-tools"])
		#expect(box.read("project/.claude/skills/other/SKILL.md") == "keep")
		#expect(box.read("project/.claude/skills/pdf-tools/SKILL.md") != "old")
	}

	@Test func followsLinkedParentDirectory() throws {
		try box.mkdir("shared/claude")
		try box.link("project/.claude", to: box.url("shared/claude").path)
		try exporter.write(try ready(.copy), choice: .append)
		#expect(box.entries("shared/claude/skills") == ["code-review", "pdf-tools"])
		#expect(box.read("shared/claude/skills/pdf-tools/SKILL.md") == box.read("project/.agents/skills/pdf-tools/SKILL.md"))
	}

	@Test func failureReportsWhereItStoppedAndKeepsEarlierWrites() throws {
		try box.write("project/.claude", "a file where a directory belongs")
		let plan = try ready(.link)
		#expect(throws: ExportFailure.self) {
			try exporter.write(plan, choice: .append)
		}
		do {
			try exporter.write(plan, choice: .append)
		} catch {
			#expect(error.directory.path.hasSuffix(".claude/skills"))
			#expect(error.entry == nil)
		}
		#expect(box.entries("project/.agents/skills") == ["code-review", "pdf-tools"])
	}

	@Test func copyExportAgainKeepsTheLinkAndBothModesWriteThroughIt() throws {
		try exporter.write(try ready(.copy), choice: .append)
		let again = try ready(.copy)
		#expect(again.claudeLinked)
		#expect(again.existingTargets == [box.url("project/.agents/skills")])
		try exporter.write(again, choice: .overwrite)
		try exporter.write(try ready(.link, Slate(name: "one", skills: ["pdf"])), choice: .overwrite)
		#expect(box.linkDestination("project/.claude/skills") == "../.agents/skills")
		#expect(box.entries("project/.claude/skills") == ["pdf-tools"])
		#expect(box.type("project/.agents/skills/pdf-tools") == .typeSymbolicLink)
	}

	@Test func appendIsBlockedWhenBothDirectoriesHoldTheSameName() throws {
		try box.write("project/.claude/skills/notes/a.md", "claude")
		try box.write("project/.agents/skills/Notes/a.md", "agents")
		#expect(try ready(.copy).appendBlockers == ["notes"])
		#expect(try ready(.link).appendBlockers.isEmpty)
	}
}
