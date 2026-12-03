import Foundation
import Testing
@testable import Slate

struct SlateConfigTests {
	let box: Sandbox

	init() throws {
		box = try Sandbox()
	}

	private var config: SlateConfig { SlateConfig(url: box.paths.config) }

	@Test func missingFile() {
		#expect(config.load() == .missing)
	}

	@Test func saveCreatesFileAndLoadsBack() throws {
		try box.mkdir("suites")
		let slates = [Slate(name: "work", skills: ["pdf-tools", "code-review"])]
		try config.save(slates)
		#expect(config.load() == .loaded(slates))
	}

	@Test func undecodableFileIsInvalidAndLeftUnchanged() throws {
		try box.write("suites/slates.json", "{ not json")
		guard case .invalid = config.load() else {
			Issue.record("expected invalid")
			return
		}
		#expect(box.read("suites/slates.json") == "{ not json")
	}

	@Test func duplicateNamesIgnoringCaseAreInvalid() throws {
		try box.write("suites/slates.json", #"{"slates":[{"name":"Work","skills":[]},{"name":"work","skills":[]}]}"#)
		guard case .invalid(let reason) = config.load() else {
			Issue.record("expected invalid")
			return
		}
		#expect(reason.contains("Work"))
	}

	@Test func failedSaveLeavesPreviousFile() throws {
		try box.mkdir("suites")
		try config.save([Slate(name: "a", skills: [])])
		let before = box.read("suites/slates.json")
		try FileManager.default.setAttributes([.posixPermissions: 0o500], ofItemAtPath: box.url("suites").path)
		defer { try? FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: box.url("suites").path) }
		#expect(throws: (any Error).self) {
			try config.save([Slate(name: "b", skills: [])])
		}
		#expect(box.read("suites/slates.json") == before)
	}

	@Test func nameRules() {
		let slates = [Slate(name: "Work", skills: []), Slate(name: "Home", skills: [])]
		#expect(SlateRules.validatedName("  ", in: slates, excluding: nil) == .failure(.empty))
		#expect(SlateRules.validatedName("work", in: slates, excluding: nil) == .failure(.taken("Work")))
		#expect(SlateRules.validatedName("work", in: slates, excluding: 1) == .failure(.taken("Work")))
		#expect(SlateRules.validatedName("WORK", in: slates, excluding: 0) == .success("WORK"))
		#expect(SlateRules.validatedName(" Play ", in: slates, excluding: nil) == .success("Play"))
	}

	@Test func untitledNames() {
		#expect(SlateRules.untitledName(in: []) == "Untitled")
		let taken = [Slate(name: "untitled", skills: []), Slate(name: "Untitled 2", skills: [])]
		#expect(SlateRules.untitledName(in: taken) == "Untitled 3")
	}

	@Test func addingIgnoresNamesAlreadyPresent() {
		let slate = Slate(name: "s", skills: ["Alpha"])
		#expect(SlateRules.adding(["alpha", "beta", "Beta"], to: slate).skills == ["Alpha", "beta"])
	}

	@Test func movingFolderRewritesEntriesInsideIt() {
		let slates = [Slate(name: "s", skills: ["Tools/pdf", "tools", "toolsmith/x", "other/tools/y"])]
		#expect(SlateRules.movingFolder("tools", to: "docs", in: slates)[0].skills == ["docs/pdf", "docs", "toolsmith/x", "other/tools/y"])
	}
}
