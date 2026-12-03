import Foundation

enum ImportChoice: Sendable {
	case replace
	case skip
}

struct ImportItem: Equatable, Sendable {
	let skill: Skill
	/// destination is the skill's folder in the store: the store or the chosen group, then the skill's folder name.
	let destination: URL

	var name: String { destination.lastPathComponent }
}

struct ImportPlan: Equatable, Sendable {
	/// items is sorted by name.
	let items: [ImportItem]
	let leftOut: [URL]
	/// conflicts holds the destination paths already taken in the store, which replace deletes.
	let conflicts: Set<String>

	var conflictingNames: [String] {
		items.filter { conflicts.contains($0.destination.path) }.map(\.name)
	}
}

enum ImportCheck: Equatable, Sendable {
	case refused([String])
	case nothingToImport(leftOut: [URL])
	case ready(ImportPlan)
}

struct ImportResult: Equatable, Sendable {
	let imported: [String]
	let skipped: [String]
	let leftOut: [URL]
}

struct ImportFailure: Error, Equatable {
	/// skill is nil when the store or the group folder could not be created.
	let skill: String?
	let reason: String
	let imported: [String]
}

struct Importer: Sendable {
	let paths: SuitePaths

	/// check plans copying every skill found under `sources` side by side into `group`, or into the store itself when `group` is nil.
	func check(sources: [URL], group: String?, store: StoreState) -> ImportCheck {
		let suites = FilePaths.resolved(paths.suites)
		var problems: [String] = []
		for source in sources {
			let resolved = FilePaths.resolved(source)
			if FilePaths.isSameOrInside(resolved, suites) || FilePaths.isSameOrInside(suites, resolved) {
				problems.append("\(source.path) is, lies inside, or contains \(paths.suites.path).")
			}
		}
		if let group {
			if StoreScanner.usableFolderName(group) != group {
				problems.append("\"\(group)\" cannot be a group name.")
			} else if FileManager.default.fileExists(atPath: folder(for: group).appendingPathComponent(StoreScanner.skillFileName).path) {
				problems.append("\(group) is a skill in the store, not a group.")
			}
		}
		if !problems.isEmpty {
			return .refused(problems)
		}

		let base = group.map(folder(for:)) ?? paths.store
		var seen = Set<String>()
		var items: [ImportItem] = []
		var leftOut: [URL] = []
		for source in sources {
			for skill in StoreScanner.findSkills(under: source) where seen.insert(FilePaths.resolved(skill.path)).inserted {
				if skill.isUnreadable {
					leftOut.append(skill.path)
				} else {
					items.append(ImportItem(skill: skill, destination: base.appendingPathComponent(skill.directoryName, isDirectory: true)))
				}
			}
		}

		for duplicates in Dictionary(grouping: items, by: { $0.destination.path.lowercased() }).values where duplicates.count > 1 {
			problems.append("\(duplicates.map(\.skill.path.path).joined(separator: ", ")) would all be copied to \(duplicates[0].destination.path).")
		}
		if !problems.isEmpty {
			return .refused(problems.sorted())
		}
		if items.isEmpty {
			return .nothingToImport(leftOut: leftOut)
		}

		var conflicts = Set<String>()
		for item in items where FilePaths.entryType(item.destination) != nil {
			let destination = item.destination.path.lowercased()
			let held = store.skills.filter { $0.path.path.lowercased() != destination && FilePaths.isSameOrInside($0.path.path.lowercased(), destination) }
			if held.isEmpty {
				conflicts.insert(item.destination.path)
			} else {
				problems.append("\(item.destination.path) is a group of skills; a skill cannot replace it.")
			}
		}
		if !problems.isEmpty {
			return .refused(problems)
		}
		let sorted = items.sorted { $0.name.lowercased() < $1.name.lowercased() }
		return .ready(ImportPlan(items: sorted, leftOut: leftOut, conflicts: conflicts))
	}

	private func folder(for group: String) -> URL {
		paths.store.appendingPathComponent(group, isDirectory: true)
	}

	func write(_ plan: ImportPlan, choice: ImportChoice) throws(ImportFailure) -> ImportResult {
		let fileManager = FileManager.default
		let copier = FileManager()
		copier.delegate = GitFolderSkipper.shared
		var imported: [String] = []
		var skipped: [String] = []

		func attempt(_ skill: String?, _ body: () throws -> Void) throws(ImportFailure) {
			do {
				try body()
			} catch {
				throw ImportFailure(skill: skill, reason: error.localizedDescription, imported: imported)
			}
		}

		for folder in Set(plan.items.map { $0.destination.deletingLastPathComponent() }) {
			try attempt(nil) {
				try fileManager.createDirectory(at: folder, withIntermediateDirectories: true)
			}
		}
		for item in plan.items {
			if plan.conflicts.contains(item.destination.path) {
				if choice == .skip {
					skipped.append(item.name)
					continue
				}
				try attempt(item.name) {
					try fileManager.removeItem(at: item.destination)
				}
			}
			try attempt(item.name) {
				try copier.copyItem(atPath: FilePaths.resolved(item.skill.path), toPath: item.destination.path)
			}
			imported.append(item.name)
		}
		return ImportResult(imported: imported, skipped: skipped, leftOut: plan.leftOut)
	}
}

/// GitFolderSkipper keeps `.git` out of a copy, at any depth, so an imported skill never brings a repository into the store.
private final class GitFolderSkipper: NSObject, FileManagerDelegate, Sendable {
	static let shared = GitFolderSkipper()

	func fileManager(_ fileManager: FileManager, shouldCopyItemAtPath srcPath: String, toPath dstPath: String) -> Bool {
		(srcPath as NSString).lastPathComponent != ".git"
	}
}
