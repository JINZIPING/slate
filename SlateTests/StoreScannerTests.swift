import Foundation
import Testing
@testable import Slate

struct StoreScannerTests {
	let box: Sandbox

	init() throws {
		box = try Sandbox()
	}

	private func scan() -> [Skill] {
		StoreScanner.scanStore(at: box.store).skills
	}

	@Test func missingStore() {
		#expect(StoreScanner.scanStore(at: box.store) == .missing)
	}

	@Test func walksNestedSkillsAndSkipsHiddenAndInnerSkills() throws {
		try box.skill("suites/alpha", name: "alpha")
		try box.skill("suites/group/beta", name: "beta")
		try box.skill("suites/.hidden/gamma", name: "gamma")
		try box.skill("suites/alpha/inner", name: "inner")
		let names = scan().compactMap(\.declaredName).sorted()
		#expect(names == ["alpha", "beta"])
	}

	@Test func followsLinksAndEndsCycles() throws {
		try box.skill("outside/linked", name: "linked")
		try box.mkdir("suites")
		try box.link("suites/ext", to: box.url("outside").path)
		try box.link("suites/loop", to: box.store.path)
		let skills = scan()
		#expect(skills.compactMap(\.declaredName) == ["linked"])
		#expect(skills[0].path.path == box.store.appendingPathComponent("ext/linked").path)
	}

	@Test func sharedKeysIgnoreCaseAndUnreadableSkills() throws {
		try box.skill("suites/a/pdf", name: "pdf")
		try box.skill("suites/b/pdf", name: "PDF")
		try box.skill("suites/solo", name: "solo")
		try box.skill("suites/c/x", name: nil)
		try box.skill("suites/d/x", name: nil)
		#expect(StoreScanner.scanStore(at: box.store).sharedKeys == ["pdf"])
	}

	@Test func unusableNamesAreUnreadable() throws {
		try box.skill("suites/slash", name: "a/b")
		try box.skill("suites/dots", name: "..")
		try box.skill("suites/empty", name: "\"\"")
		try box.skill("suites/none", name: nil)
		try box.write("suites/nofront/SKILL.md", "# Only a body\n")
		try box.write("suites/badyaml/SKILL.md", "---\nname: [unclosed\n---\n")
		let skills = scan()
		#expect(skills.count == 6)
		#expect(skills.allSatisfy { $0.isUnreadable })
		#expect(Set(skills.map(\.displayName)) == ["slash", "dots", "empty", "none", "nofront", "badyaml"])
	}

	@Test func readsFoldedDescription() throws {
		try box.write("suites/fold/SKILL.md", "---\nname: fold\ndescription: >\n  first line\n  second line\n---\nbody\n")
		let skill = try #require(scan().first)
		#expect(skill.description == "first line second line")
		#expect(!skill.isUnreadable)
	}

	@Test func markdownBodyLeavesOutFrontMatter() {
		#expect(StoreScanner.markdownBody(of: "---\nname: x\n---\n# Title\n") == "# Title\n")
		#expect(StoreScanner.markdownBody(of: "# No front\n") == "# No front\n")
	}

	@Test func fileTreeHidesHiddenFiles() throws {
		let dir = try box.skill("suites/tree", name: "tree")
		try box.write("suites/tree/.secret", "x")
		try box.write("suites/tree/scripts/run.sh", "echo")
		let tree = StoreScanner.fileTree(of: dir)
		#expect(tree.map(\.name) == ["scripts", "SKILL.md"])
		#expect(tree[0].children?.map(\.name) == ["run.sh"])
	}
}
