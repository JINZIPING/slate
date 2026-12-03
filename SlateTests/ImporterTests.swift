import Foundation
import Testing
@testable import Slate

struct ImporterTests {
	let box: Sandbox
	let importer: Importer

	init() throws {
		box = try Sandbox()
		importer = Importer(paths: box.paths)
	}

	private var store: StoreState { StoreScanner.scanStore(at: box.store) }

	private func check(_ sources: String..., group: String? = nil) -> ImportCheck {
		importer.check(sources: sources.map { box.url($0) }, group: group, store: store)
	}

	private func plan(_ sources: String..., group: String? = nil) throws -> ImportPlan {
		guard case .ready(let plan) = importer.check(sources: sources.map { box.url($0) }, group: group, store: store) else {
			throw PlanError()
		}
		return plan
	}

	private struct PlanError: Error {}

	@Test func flattensEverySkillUnderTheSources() throws {
		try box.skill("src/one-dir", name: "one")
		try box.write("src/one-dir/.hidden", "h")
		try box.link("src/one-dir/alias.md", to: "SKILL.md")
		try box.skill("bundle/a/two-dir", name: "two")
		try box.skill("bundle/a/b/three-dir", name: "three")
		try box.write("bundle/notes.txt", "not a skill")
		let sourcesBefore = box.snapshot("src").merging(box.snapshot("bundle")) { $1 }

		let result = try importer.write(try plan("src/one-dir", "bundle"), choice: .skip)

		#expect(result.imported == ["one-dir", "three-dir", "two-dir"])
		#expect(box.entries("suites/store") == ["one-dir", "three-dir", "two-dir"])
		#expect(box.read("suites/store/one-dir/.hidden") == "h")
		#expect(box.linkDestination("suites/store/one-dir/alias.md") == "SKILL.md")
		#expect(box.snapshot("src").merging(box.snapshot("bundle")) { $1 } == sourcesBefore)
	}

	@Test func leavesGitFoldersOutOfTheCopy() throws {
		try box.skill("src/pdf", name: "pdf")
		try box.write("src/pdf/.git/HEAD", "ref")
		try box.write("src/pdf/vendor/.git", "gitdir: elsewhere")
		try box.write("src/pdf/vendor/tool.sh", "t")
		_ = try importer.write(try plan("src"), choice: .skip)
		#expect(box.entries("suites/store/pdf") == ["SKILL.md", "vendor"])
		#expect(box.entries("suites/store/pdf/vendor") == ["tool.sh"])
	}

	@Test func importsIntoAGroup() throws {
		try box.skill("src/x/pdf", name: "pdf")
		_ = try importer.write(try plan("src", group: "tools"), choice: .skip)
		#expect(box.entries("suites/store") == ["tools"])
		#expect(box.entries("suites/store/tools") == ["pdf"])
	}

	@Test func refusesAGroupThatIsASkillOrHasNoUsableName() throws {
		try box.skill("suites/store/tools", name: "tools")
		try box.skill("src/pdf", name: "pdf")
		for group in ["tools", "a/b"] {
			guard case .refused = check("src", group: group) else {
				Issue.record("expected refusal for \(group)")
				continue
			}
		}
	}

	@Test func refusesSourcesTouchingTheSuitesDirectory() throws {
		try box.skill("suites/store/x", name: "x")
		for source in ["suites", "suites/store", ""] {
			guard case .refused = check(source) else {
				Issue.record("expected refusal for \(source)")
				continue
			}
		}
	}

	@Test func leavesOutUnreadableSkills() throws {
		try box.skill("src/good", name: "good")
		try box.skill("src/bad", name: nil)
		let plan = try plan("src")
		#expect(plan.items.map(\.name) == ["good"])
		#expect(plan.leftOut.map(\.lastPathComponent) == ["bad"])
	}

	@Test func nothingToImport() throws {
		try box.skill("src/bad", name: nil)
		#expect(check("src") == .nothingToImport(leftOut: [box.url("src/bad")]))
		try box.mkdir("empty")
		#expect(check("empty") == .nothingToImport(leftOut: []))
	}

	@Test func importsTheSameNameFromDifferentFolders() throws {
		try box.skill("src/a", name: "Same")
		try box.skill("src/b", name: "same")
		#expect(try plan("src").items.map(\.name) == ["a", "b"])
	}

	@Test func sameSkillFromTwoSourcesIsImportedOnce() throws {
		try box.skill("src/a", name: "a")
		#expect(try plan("src", "src/a").items.count == 1)
	}

	@Test func refusesTwoSkillsWithTheSameDestination() throws {
		try box.skill("one/deep/tool", name: "first")
		try box.skill("two/tool", name: "second")
		guard case .refused(let problems) = check("one", "two") else {
			Issue.record("expected refusal")
			return
		}
		#expect(problems.count == 1)
	}

	@Test func conflictsOnlyWhereTheDestinationIsTaken() throws {
		try box.skill("suites/store/old-dir", name: "Alpha")
		try box.mkdir("suites/store/beta")
		try box.skill("src/alpha", name: "alpha")
		try box.skill("src/beta", name: "beta")
		let plan = try plan("src")
		#expect(plan.conflictingNames == ["beta"])
	}

	@Test func refusesReplacingAGroup() throws {
		try box.skill("suites/store/tools/x", name: "x")
		try box.skill("src/tools", name: "tools")
		guard case .refused(let problems) = check("src") else {
			Issue.record("expected refusal")
			return
		}
		#expect(problems.count == 1)
	}

	@Test func skipKeepsExistingAndImportsTheRest() throws {
		try box.skill("suites/store/alpha", name: "alpha", description: "old")
		try box.skill("src/alpha", name: "alpha", description: "new")
		try box.skill("src/gamma", name: "gamma")
		let before = box.snapshot("suites/store/alpha")
		let result = try importer.write(try plan("src"), choice: .skip)
		#expect(result.skipped == ["alpha"])
		#expect(result.imported == ["gamma"])
		#expect(box.snapshot("suites/store/alpha") == before)
	}

	@Test func replaceDeletesOnlyTheDestination() throws {
		try box.skill("suites/store/nested/old-dir", name: "Alpha", description: "old")
		try box.write("suites/store/ALPHA", "stray file")
		try box.skill("src/alpha", name: "alpha", description: "new")
		_ = try importer.write(try plan("src"), choice: .replace)
		#expect(box.entries("suites/store") == ["alpha", "nested"])
		#expect(box.entries("suites/store/nested") == ["old-dir"])
		#expect(box.read("suites/store/alpha/SKILL.md")?.contains("new") == true)
	}

	@Test func replaceRemovesOnlyTheLinkForALinkedSkill() throws {
		try box.skill("outside/alpha", name: "alpha", description: "outside")
		try box.link("suites/store/alpha", to: box.url("outside/alpha").path)
		try box.skill("src/alpha", name: "alpha", description: "new")
		_ = try importer.write(try plan("src"), choice: .replace)
		#expect(box.type("suites/store/alpha") == .typeDirectory)
		#expect(box.read("outside/alpha/SKILL.md")?.contains("outside") == true)
	}
}
