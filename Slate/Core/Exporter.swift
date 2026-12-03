import Foundation

enum ExportMode: Sendable {
	case link
	case copy
}

enum ExportChoice: Sendable {
	case overwrite
	case append
}

struct ExportPlan: Equatable, Sendable {
	let project: URL
	let mode: ExportMode
	let skills: [Skill]
	let existingTargets: [URL]
	/// claudeLinked is true when .claude/skills already links to .agents/skills, so writing .agents/skills fills both.
	let claudeLinked: Bool
	/// appendBlockers names the entries of a .claude/skills directory that copy mode cannot move into .agents/skills, which has entries of the same names; append is unavailable while there are any.
	let appendBlockers: [String]

	var agents: URL { Exporter.agents(in: project) }
	var claude: URL { Exporter.claude(in: project) }
}

enum ExportCheck: Equatable, Sendable {
	case refused([String])
	case nothingToExport
	case ready(ExportPlan)
}

struct ExportFailure: Error, Equatable {
	let directory: URL
	/// entry is nil when the project skill directory itself could not be created or listed.
	let entry: String?
	let reason: String
}

struct Exporter: Sendable {
	let paths: SuitePaths
	let home: URL

	static func agents(in project: URL) -> URL {
		project.appendingPathComponent(".agents/skills", isDirectory: true)
	}

	static func claude(in project: URL) -> URL {
		project.appendingPathComponent(".claude/skills", isDirectory: true)
	}

	func check(slate: Slate, store: StoreState, project: URL, mode: ExportMode) -> ExportCheck {
		let resolvedProject = FilePaths.resolved(project)
		if resolvedProject == FilePaths.resolved(home) {
			return .refused(["\(project.path) is the home directory."])
		}
		if FilePaths.isSameOrInside(resolvedProject, FilePaths.resolved(paths.suites)) {
			return .refused(["\(project.path) lies inside \(paths.suites.path)."])
		}

		var problems: [String] = []
		var existingTargets: [URL] = []
		let agents = Self.agents(in: project)
		let claude = Self.claude(in: project)
		switch FilePaths.entryType(agents) {
		case nil: break
		case .typeDirectory?: existingTargets.append(agents)
		case .typeSymbolicLink?: problems.append("\(agents.path) is a symbolic link.")
		default: problems.append("\(agents.path) is not a directory.")
		}
		var claudeLinked = false
		switch FilePaths.entryType(claude) {
		case nil: break
		case .typeDirectory?: existingTargets.append(claude)
		case .typeSymbolicLink? where Self.links(claude, to: agents): claudeLinked = true
		case .typeSymbolicLink?: problems.append("\(claude.path) is a symbolic link to somewhere other than \(agents.path).")
		default: problems.append("\(claude.path) is not a directory.")
		}

		var skills: [Skill] = []
		for entry in slate.skills {
			guard let skill = store.skill(at: entry, in: paths.store) else {
				problems.append("\(entry) is not in the store.")
				continue
			}
			guard !skill.isUnreadable else {
				problems.append("\(entry) has no usable name in its \(StoreScanner.skillFileName).")
				continue
			}
			skills.append(skill)
		}
		for group in Dictionary(grouping: skills, by: { $0.key ?? "" }).values where group.count > 1 {
			let entries = group.map { $0.storePath(in: paths.store) }.joined(separator: ", ")
			problems.append("\(entries) would all be exported as \(group[0].displayName).")
		}

		if !problems.isEmpty {
			return .refused(problems)
		}
		if slate.skills.isEmpty {
			return .nothingToExport
		}
		var appendBlockers: [String] = []
		if mode == .copy, existingTargets.contains(claude) {
			let taken = Set(((try? FileManager.default.contentsOfDirectory(atPath: agents.path)) ?? []).map { $0.lowercased() })
			appendBlockers = movedEntries(from: claude, to: agents, skills: skills).filter { taken.contains($0.lowercased()) }.sorted()
		}
		return .ready(ExportPlan(
			project: project,
			mode: mode,
			skills: skills,
			existingTargets: existingTargets,
			claudeLinked: claudeLinked,
			appendBlockers: appendBlockers
		))
	}

	/// movedEntries lists the entries of a .claude/skills directory that copy mode keeps by moving them into .agents/skills: every entry except the slate's skills, Finder's .DS_Store, and links into .agents/skills, which the directory link replaces.
	private func movedEntries(from claude: URL, to agents: URL, skills: [Skill]) -> [String] {
		let names = Set(skills.compactMap(\.key))
		let entries = (try? FileManager.default.contentsOfDirectory(atPath: claude.path)) ?? []
		return entries.filter { name in
			if names.contains(name.lowercased()) || name == ".DS_Store" {
				return false
			}
			guard let target = Self.linkTarget(claude.appendingPathComponent(name)) else {
				return true
			}
			return !FilePaths.isSameOrInside(target, agents.standardizedFileURL.path)
		}
	}

	/// links reports whether `link` is a symbolic link to `folder`, by what it names or by where it resolves, so a link to a missing folder still counts.
	private static func links(_ link: URL, to folder: URL) -> Bool {
		linkTarget(link) == folder.standardizedFileURL.path || FilePaths.resolved(link) == FilePaths.resolved(folder)
	}

	/// linkTarget returns the absolute path a symbolic link names, or nil when `link` is not one.
	private static func linkTarget(_ link: URL) -> String? {
		guard let destination = try? FileManager.default.destinationOfSymbolicLink(atPath: link.path) else {
			return nil
		}
		return URL(fileURLWithPath: destination, relativeTo: link.deletingLastPathComponent()).standardizedFileURL.path
	}

	func write(_ plan: ExportPlan, choice: ExportChoice) throws(ExportFailure) {
		let fileManager = FileManager.default
		let agents = plan.agents
		let claude = plan.claude
		let moved = plan.mode == .copy && choice == .append && FilePaths.entryType(claude) == .typeDirectory
			? movedEntries(from: claude, to: agents, skills: plan.skills)
			: []

		try fill(agents, plan, choice: choice) { skill, destination in
			switch plan.mode {
			case .link: try fileManager.createSymbolicLink(atPath: destination, withDestinationPath: skill.path.path)
			case .copy: try fileManager.copyItem(atPath: FilePaths.resolved(skill.path), toPath: destination)
			}
		}
		if plan.claudeLinked {
			return
		}
		switch plan.mode {
		case .link:
			try fill(claude, plan, choice: choice) { skill, destination in
				try fileManager.createSymbolicLink(atPath: destination, withDestinationPath: skill.path.path)
			}
		case .copy:
			for name in moved {
				try attempt(claude, name) {
					try fileManager.moveItem(at: claude.appendingPathComponent(name), to: agents.appendingPathComponent(name))
				}
			}
			if FilePaths.entryType(claude) != nil {
				try attempt(claude, nil) {
					try fileManager.removeItem(at: claude)
				}
			}
			let parent = claude.deletingLastPathComponent()
			try attempt(claude, nil) {
				try fileManager.createDirectory(at: parent, withIntermediateDirectories: true)
				try fileManager.createSymbolicLink(
					atPath: claude.path,
					withDestinationPath: FilePaths.relativePath(from: FilePaths.resolved(parent), to: FilePaths.resolved(agents))
				)
			}
		}
	}

	/// fill makes `target` a directory holding the plan's skills, emptied first on overwrite, replacing any entry named like a skill ignoring case.
	private func fill(_ target: URL, _ plan: ExportPlan, choice: ExportChoice, place: (Skill, String) throws -> Void) throws(ExportFailure) {
		let fileManager = FileManager.default
		try attempt(target, nil) {
			try fileManager.createDirectory(at: target, withIntermediateDirectories: true)
		}
		if choice == .overwrite {
			for name in try contents(of: target) {
				try attempt(target, name) {
					try fileManager.removeItem(at: target.appendingPathComponent(name))
				}
			}
		}
		for skill in plan.skills {
			guard let name = skill.declaredName else {
				continue
			}
			for existing in try contents(of: target) where existing.lowercased() == name.lowercased() {
				try attempt(target, existing) {
					try fileManager.removeItem(at: target.appendingPathComponent(existing))
				}
			}
			try attempt(target, name) {
				try place(skill, target.appendingPathComponent(name).path)
			}
		}
	}

	private func contents(of target: URL) throws(ExportFailure) -> [String] {
		do {
			return try FileManager.default.contentsOfDirectory(atPath: target.path)
		} catch {
			throw ExportFailure(directory: target, entry: nil, reason: error.localizedDescription)
		}
	}

	private func attempt(_ target: URL, _ entry: String?, _ body: () throws -> Void) throws(ExportFailure) {
		do {
			try body()
		} catch {
			throw ExportFailure(directory: target, entry: entry, reason: error.localizedDescription)
		}
	}
}
