import Foundation
import Testing
@testable import Slate

struct GroupFoldersTests {
	let box: Sandbox

	init() throws {
		box = try Sandbox()
	}

	@Test func renamesAFolderInPlace() throws {
		try box.skill("suites/store/tools/pdf", name: "pdf")
		let renamed = try GroupFolders.rename(box.url("suites/store/tools"), to: "docs")
		#expect(renamed == box.url("suites/store/docs"))
		#expect(box.entries("suites/store") == ["docs"])
		#expect(box.entries("suites/store/docs") == ["pdf"])
	}

	@Test func changesOnlyCapitalLetters() throws {
		try box.skill("suites/store/tools/pdf", name: "pdf")
		_ = try GroupFolders.rename(box.url("suites/store/tools"), to: "Tools")
		#expect(box.entries("suites/store") == ["Tools"])
	}

	@Test func refusesATakenOrUnusableName() throws {
		try box.skill("suites/store/tools/pdf", name: "pdf")
		try box.mkdir("suites/store/Docs")
		for name in ["docs", ".hidden"] {
			#expect(throws: GroupFailure.self) {
				try GroupFolders.rename(box.url("suites/store/tools"), to: name)
			}
		}
		#expect(box.entries("suites/store") == ["Docs", "tools"])
	}

	@Test func createsAnEmptyGroupAndListsIt() throws {
		try box.skill("suites/store/top", name: "top")
		try box.skill("suites/store/tools/pdf", name: "pdf")
		try box.mkdir("suites/store/.hidden")
		#expect(try GroupFolders.create(" docs ", in: box.store) == "docs")
		#expect(GroupFolders.names(in: box.store).sorted() == ["docs", "tools"])
	}

	@Test func refusesCreatingATakenOrUnusableGroup() throws {
		try box.mkdir("suites/store/Docs")
		for name in ["docs", ".hidden"] {
			#expect(throws: GroupFailure.self) {
				try GroupFolders.create(name, in: box.store)
			}
		}
	}

	@Test func movesASkillBetweenGroupsAndTheTop() throws {
		try box.skill("suites/store/tools/pdf", name: "pdf")
		try box.mkdir("suites/store/docs")
		let moved = try GroupFolders.move(box.url("suites/store/tools/pdf"), into: "docs", in: box.store)
		#expect(moved == box.url("suites/store/docs/pdf"))
		#expect(box.entries("suites/store/tools").isEmpty)
		_ = try GroupFolders.move(moved, into: nil, in: box.store)
		#expect(box.entries("suites/store") == ["docs", "pdf", "tools"])
	}

	@Test func refusesMovingOntoATakenFolder() throws {
		try box.skill("suites/store/tools/pdf", name: "pdf")
		try box.skill("suites/store/docs/PDF", name: "other")
		#expect(throws: GroupFailure.self) {
			try GroupFolders.move(box.url("suites/store/tools/pdf"), into: "docs", in: box.store)
		}
		#expect(box.entries("suites/store/tools") == ["pdf"])
	}
}
