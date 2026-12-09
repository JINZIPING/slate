import AppKit
import Observation

enum SidebarItem: Hashable {
	case store
	case slate(String)
}

struct Notice {
	let title: String
	let message: String
}

struct PendingImport {
	let plan: ImportPlan
	/// staging is the temporary folder that holds a cloned repository, deleted once the import ends.
	let staging: URL?
}

struct PendingBackup {
	let remote: String
	let changes: [BackupChange]
}

struct PendingExport {
	let plan: ExportPlan
	let slateName: String
}

@MainActor
@Observable
final class AppModel {
	let paths: SuitePaths
	private let config: SlateConfig
	private let home = FileManager.default.homeDirectoryForCurrentUser

	private(set) var store: StoreState = .missing
	private(set) var groupFolders: [String] = []
	private(set) var configState: ConfigState = .missing
	var selection: SidebarItem? = .store
	var notice: Notice?
	var pendingImport: PendingImport?
	var importing = false
	var pendingExport: PendingExport?
	var pendingBackup: PendingBackup?
	/// backupNotice reports how a backup went, in the Settings window where backups start.
	var backupNotice: Notice?
	private(set) var backingUp = false

	init(paths: SuitePaths = .standard) {
		self.paths = paths
		self.config = SlateConfig(url: paths.config)
		reload()
	}

	var skills: [Skill] {
		store.skills.sorted { $0.displayName.localizedCaseInsensitiveCompare($1.displayName) == .orderedAscending }
	}

	var storeGroups: [StoreGroup] {
		StoreGroup.groups(of: store.skills, folders: groupFolders, in: paths.store)
	}

	var groupNames: [String] {
		storeGroups.compactMap(\.name)
	}

	var slates: [Slate] {
		if case .loaded(let slates) = configState { slates } else { [] }
	}

	var configError: String? {
		if case .invalid(let reason) = configState { reason } else { nil }
	}

	var canEditSlates: Bool { configError == nil }
	var hasUsableSkill: Bool { store.skills.contains { !$0.isUnreadable } }
	var canCreateSlate: Bool { canEditSlates && hasUsableSkill }

	func reload() {
		store = StoreScanner.scanStore(at: paths.store)
		groupFolders = GroupFolders.names(in: paths.store)
		configState = config.load()
	}

	func slate(withKey key: String) -> Slate? {
		slates.first { $0.key == key }
	}

	func skill(at entry: String) -> Skill? {
		store.skill(at: entry, in: paths.store)
	}

	func trash(_ skills: [Skill]) {
		moveToTrash(skills.map(\.path))
	}

	func trashGroup(_ group: String) {
		guard StoreScanner.usableFolderName(group) == group else {
			return
		}
		moveToTrash([paths.store.appendingPathComponent(group, isDirectory: true)])
	}

	private func moveToTrash(_ items: [URL]) {
		var failures: [String] = []
		for item in items {
			do {
				try FileManager.default.trashItem(at: item, resultingItemURL: nil)
			} catch {
				failures.append("\(item.path): \(error.localizedDescription)")
			}
		}
		reload()
		if !failures.isEmpty {
			present(Notice(title: "Could not move to the Trash", message: failures.joined(separator: "\n")))
		}
	}

	func hasProblems(_ slate: Slate) -> Bool {
		slate.skills.contains { skill(at: $0) == nil }
	}

	/// createSlate saves a new slate holding `entries` and selects it. It returns the reason the name was rejected, or nil when the slate was saved or could not be.
	func createSlate(named raw: String, skills entries: [String]) -> String? {
		guard canCreateSlate else {
			return nil
		}
		switch SlateRules.validatedName(raw, in: slates, excluding: nil) {
		case .failure(let error):
			return error.message
		case .success(let name):
			if save(slates + [SlateRules.adding(entries, to: Slate(name: name, skills: []))]) {
				selection = .slate(name.lowercased())
			}
			return nil
		}
	}

	/// rename returns the reason a name was rejected, or nil when the rename was saved or the slate no longer exists.
	func rename(_ key: String, to raw: String) -> String? {
		guard canEditSlates, let index = slates.firstIndex(where: { $0.key == key }) else {
			return nil
		}
		switch SlateRules.validatedName(raw, in: slates, excluding: index) {
		case .failure(let error):
			return error.message
		case .success(let name):
			guard name != slates[index].name else {
				return nil
			}
			var updated = slates
			updated[index].name = name
			if save(updated), selection == .slate(key) {
				selection = .slate(name.lowercased())
			}
			return nil
		}
	}

	func deleteSlate(_ key: String) {
		guard canEditSlates else {
			return
		}
		if save(slates.filter { $0.key != key }), selection == .slate(key) {
			selection = .store
		}
	}

	func addSkills(_ entries: [String], to key: String) {
		guard canEditSlates, let index = slates.firstIndex(where: { $0.key == key }) else {
			return
		}
		var updated = slates
		updated[index] = SlateRules.adding(entries, to: updated[index])
		save(updated)
	}

	func removeSkills(_ entries: Set<String>, from key: String) {
		guard canEditSlates, let index = slates.firstIndex(where: { $0.key == key }) else {
			return
		}
		var updated = slates
		updated[index].skills.removeAll { entries.contains($0) }
		save(updated)
	}

	/// createGroup makes an empty group in the store and returns its name, or nil when it was refused or failed.
	func createGroup(_ raw: String) -> String? {
		defer {
			reload()
		}
		do throws(GroupFailure) {
			return try GroupFolders.create(raw, in: paths.store)
		} catch {
			present(Notice(title: "Could not create the group", message: error.message))
			return nil
		}
	}

	/// renameGroup renames a group folder in the store and points the slates at the skills in it. It returns the renamed folder, or nil when the rename was refused or failed.
	func renameGroup(_ group: String, to raw: String) -> URL? {
		let folder = paths.store.appendingPathComponent(group, isDirectory: true)
		if let configError {
			present(Notice(title: "Could not rename", message: configError))
			return nil
		}
		let renamed: URL
		do {
			renamed = try GroupFolders.rename(folder, to: raw)
		} catch {
			present(Notice(title: "Could not rename", message: error.message))
			return nil
		}
		let followed = follow([(folder, renamed)])
		reload()
		return followed ? renamed : nil
	}

	/// moveSkills moves the skills' folders into `group`, or to the top of the store when `group` is nil, and points the slates at them. It returns the folders it moved.
	func moveSkills(_ skills: [Skill], to group: String?) -> [URL] {
		if let configError {
			present(Notice(title: "Could not move", message: configError))
			return []
		}
		var moves: [(from: URL, to: URL)] = []
		var failures: [String] = []
		for skill in skills {
			do throws(GroupFailure) {
				moves.append((skill.path, try GroupFolders.move(skill.path, into: group, in: paths.store)))
			} catch {
				failures.append(error.message)
			}
		}
		let followed = follow(moves)
		reload()
		if !failures.isEmpty {
			present(Notice(title: "Could not move", message: failures.joined(separator: "\n")))
		}
		return followed ? moves.map(\.to) : []
	}

	/// follow points the slates at folders already moved in the store, and moves the folders back when the slates cannot be saved. It returns whether the moves stand.
	private func follow(_ moves: [(from: URL, to: URL)]) -> Bool {
		var updated = slates
		for move in moves where move.from != move.to {
			updated = SlateRules.movingFolder(
				FilePaths.subpath(of: move.from, in: paths.store),
				to: FilePaths.subpath(of: move.to, in: paths.store),
				in: updated
			)
		}
		guard updated == slates || save(updated) else {
			for move in moves.reversed() {
				try? FileManager.default.moveItem(at: move.to, to: move.from)
			}
			return false
		}
		return true
	}

	@discardableResult
	private func save(_ updated: [Slate]) -> Bool {
		do {
			try config.save(updated)
			configState = .loaded(updated)
			return true
		} catch {
			present(Notice(title: "Could not save slates", message: "\(paths.config.path): \(error.localizedDescription)"))
			reload()
			return false
		}
	}

	func beginImport(from sources: [URL], group: String?) {
		beginImport(sources, group: group, staging: nil)
	}

	/// cloneRepository clones the repository into a new temporary folder and returns the clone.
	func cloneRepository(_ repository: Repository) async throws(GitFailure) -> URL {
		let staging = FileManager.default.temporaryDirectory.appendingPathComponent("Slate-\(UUID().uuidString)", isDirectory: true)
		let clone = staging.appendingPathComponent(repository.name, isDirectory: true)
		do {
			try await Git.clone(repository, into: clone)
		} catch {
			try? FileManager.default.removeItem(at: staging)
			throw error
		}
		return clone
	}

	func beginImport(cloned clone: URL, group: String?) {
		beginImport([clone], group: group, staging: clone.deletingLastPathComponent())
	}

	private func beginImport(_ sources: [URL], group: String?, staging: URL?) {
		reload()
		switch Importer(paths: paths).check(sources: sources, group: group, store: store) {
		case .refused(let problems):
			discard(staging)
			present(Notice(title: "Import refused", message: problems.joined(separator: "\n")))
		case .nothingToImport(let leftOut):
			discard(staging)
			present(Notice(title: "Nothing to import", message: leftOut.isEmpty
				? "No skill was found in the chosen folders."
				: "No skill with a usable name was found. Left out:\n" + leftOut.map(\.path).joined(separator: "\n")))
		case .ready(let plan):
			let pending = PendingImport(plan: plan, staging: staging)
			if plan.conflicts.isEmpty {
				finishImport(pending, choice: .skip)
			} else {
				pendingImport = pending
			}
		}
	}

	func cancelImport() {
		discard(pendingImport?.staging)
		pendingImport = nil
	}

	private func discard(_ staging: URL?) {
		if let staging {
			try? FileManager.default.removeItem(at: staging)
		}
	}

	func finishImport(_ pending: PendingImport, choice: ImportChoice) {
		pendingImport = nil
		defer {
			discard(pending.staging)
		}
		let outcome: Notice
		do {
			let result = try Importer(paths: paths).write(pending.plan, choice: choice)
			var lines = ["Imported \(result.imported.count) skill\(result.imported.count == 1 ? "" : "s") into \(paths.store.path)."]
			if !result.skipped.isEmpty {
				lines.append("Skipped: \(result.skipped.joined(separator: ", ")).")
			}
			if !result.leftOut.isEmpty {
				lines.append("Left out, no usable name:\n" + result.leftOut.map(\.path).joined(separator: "\n"))
			}
			outcome = Notice(title: "Import finished", message: lines.joined(separator: "\n\n"))
		} catch {
			let place = error.skill.map { "at \($0)" } ?? "creating a folder in \(paths.store.path)"
			var message = "Stopped \(place): \(error.reason)"
			if !error.imported.isEmpty {
				message += "\n\nAlready imported: \(error.imported.joined(separator: ", "))."
			}
			outcome = Notice(title: "Import failed", message: message)
		}
		reload()
		present(outcome)
	}

	func beginExport(slateKey: String, project: URL, mode: ExportMode) {
		reload()
		guard let slate = slate(withKey: slateKey) else {
			return
		}
		switch Exporter(paths: paths, home: home).check(slate: slate, store: store, project: project, mode: mode) {
		case .refused(let problems):
			present(Notice(title: "Export refused", message: problems.joined(separator: "\n")))
		case .nothingToExport:
			present(Notice(title: "Nothing to export", message: "The slate \"\(slate.name)\" has no skills."))
		case .ready(let plan):
			if plan.existingTargets.isEmpty {
				finishExport(plan, choice: .append, slateName: slate.name)
			} else {
				pendingExport = PendingExport(plan: plan, slateName: slate.name)
			}
		}
	}

	func finishExport(_ plan: ExportPlan, choice: ExportChoice, slateName: String) {
		pendingExport = nil
		let outcome: Notice
		do {
			try Exporter(paths: paths, home: home).write(plan, choice: choice)
			let count = plan.skills.count
			outcome = Notice(
				title: "Export finished",
				message: "Wrote \(count) skill\(count == 1 ? "" : "s") from \"\(slateName)\" into \(plan.project.path)."
			)
		} catch {
			let place = error.entry.map { "\(error.directory.path) at \($0)" } ?? error.directory.path
			outcome = Notice(title: "Export failed", message: "Stopped in \(place): \(error.reason)")
		}
		present(outcome)
	}

	/// backupRemote returns the repository backups push to, or nil when none is set up yet.
	func backupRemote() async -> String? {
		await Backup.remote(of: paths.suites)
	}

	/// startBackup lists the changes a backup would commit for review.
	func startBackup() {
		guard !backingUp else {
			return
		}
		backingUp = true
		Task {
			defer {
				backingUp = false
			}
			guard let remote = await Backup.remote(of: paths.suites) else {
				present(Notice(title: "Backup failed", message: "No repository is connected."), to: \.backupNotice)
				return
			}
			reload()
			let skills = store.skills.map { FilePaths.subpath(of: $0.path, in: paths.suites) }
			do throws(GitFailure) {
				pendingBackup = PendingBackup(remote: remote, changes: try await Backup.changes(in: paths.suites, skills: skills))
			} catch {
				present(Notice(title: "Backup failed", message: error.message), to: \.backupNotice)
			}
		}
	}

	func finishBackup() {
		pendingBackup = nil
		guard !backingUp else {
			return
		}
		backingUp = true
		Task {
			defer {
				backingUp = false
			}
			let outcome: Notice
			do throws(GitFailure) {
				let committed = try await Backup.backUp(paths.suites, at: .now)
				outcome = Notice(
					title: "Backup finished",
					message: committed
						? "Committed the changes in \(paths.suites.path) and pushed them."
						: "Nothing changed since the last backup. Pushed \(paths.suites.path)."
				)
			} catch {
				outcome = Notice(title: "Backup failed", message: error.message)
			}
			present(outcome, to: \.backupNotice)
		}
	}

	func connectBackup(to url: String) async throws(GitFailure) {
		try await Backup.connect(paths.suites, to: url)
	}

	/// present shows a notice after the current update, so it is not lost while a sheet or another alert is closing.
	private func present(_ value: Notice, to keyPath: ReferenceWritableKeyPath<AppModel, Notice?> = \.notice) {
		Task {
			self[keyPath: keyPath] = value
		}
	}
}
