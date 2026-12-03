import Foundation
import Testing
@testable import Slate

struct StoreGroupsTests {
	let store = URL(fileURLWithPath: "/s/store")

	private func skill(_ relative: String, _ name: String) -> Skill {
		Skill(path: store.appendingPathComponent(relative), declaredName: name, description: nil)
	}

	@Test func listsTopSkillsFirstThenGroupsSortedByName() {
		let zeta = skill("zeta", "zeta")
		let alpha = skill("tools/alpha", "alpha")
		let beta = skill("tools/beta", "Beta")
		let pdf = skill("docs/pdf", "pdf")
		let groups = StoreGroup.groups(of: [zeta, beta, pdf, alpha], in: store)
		#expect(groups == [
			StoreGroup(name: nil, skills: [GroupedSkill(skill: zeta, remainder: nil)]),
			StoreGroup(name: "docs", skills: [GroupedSkill(skill: pdf, remainder: nil)]),
			StoreGroup(name: "tools", skills: [GroupedSkill(skill: alpha, remainder: nil), GroupedSkill(skill: beta, remainder: nil)]),
		])
	}

	@Test func foldersBelowTheGroupBecomeTheRemainder() {
		let deep = skill("dotagents/skills/pdf", "pdf")
		#expect(StoreGroup.groups(of: [deep], in: store) == [
			StoreGroup(name: "dotagents", skills: [GroupedSkill(skill: deep, remainder: "skills")]),
		])
	}

	@Test func listsEmptyGroupFolders() {
		let pdf = skill("tools/pdf", "pdf")
		#expect(StoreGroup.groups(of: [pdf], folders: ["empty", "tools"], in: store) == [
			StoreGroup(name: "empty", skills: []),
			StoreGroup(name: "tools", skills: [GroupedSkill(skill: pdf, remainder: nil)]),
		])
	}
}
