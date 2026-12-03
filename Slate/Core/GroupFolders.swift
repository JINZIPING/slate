import Foundation

struct GroupFailure: Error, Equatable {
	let message: String
}

enum GroupFolders {
	/// names lists the folders at the top of the store that are not skills themselves, empty ones included.
	static func names(in store: URL) -> [String] {
		let entries = (try? FileManager.default.contentsOfDirectory(atPath: store.path)) ?? []
		return entries.filter { name in
			let folder = store.appendingPathComponent(name, isDirectory: true)
			return !name.hasPrefix(".") && FilePaths.isDirectory(folder)
				&& !FileManager.default.fileExists(atPath: folder.appendingPathComponent(StoreScanner.skillFileName).path)
		}
	}

	/// create makes an empty group folder in the store, creating the store if it is missing, and returns the group's name.
	static func create(_ raw: String, in store: URL) throws(GroupFailure) -> String {
		let name = try usableName(raw)
		let folder = store.appendingPathComponent(name, isDirectory: true)
		try ensureFree(folder, except: nil)
		do {
			try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
		} catch {
			throw GroupFailure(message: "\(folder.path): \(error.localizedDescription)")
		}
		return name
	}

	/// rename gives a group folder in the store a new name in the same place and returns the renamed folder.
	static func rename(_ folder: URL, to raw: String) throws(GroupFailure) -> URL {
		let name = try usableName(raw)
		if name == folder.lastPathComponent {
			return folder
		}
		let destination = folder.deletingLastPathComponent().appendingPathComponent(name, isDirectory: true)
		try ensureFree(destination, except: folder.lastPathComponent)
		do {
			try FileManager.default.moveItem(at: folder, to: destination)
		} catch {
			throw GroupFailure(message: "\(folder.path): \(error.localizedDescription)")
		}
		return destination
	}

	/// move moves a skill's folder, keeping its name, into `group`, or to the top of the store when `group` is nil, and returns where it went.
	static func move(_ skill: URL, into group: String?, in store: URL) throws(GroupFailure) -> URL {
		let base = group.map { store.appendingPathComponent($0, isDirectory: true) } ?? store
		let destination = base.appendingPathComponent(skill.lastPathComponent, isDirectory: true)
		if destination.standardizedFileURL.path == skill.standardizedFileURL.path {
			return skill
		}
		try ensureFree(destination, except: nil)
		do {
			try FileManager.default.createDirectory(at: base, withIntermediateDirectories: true)
			try FileManager.default.moveItem(at: skill, to: destination)
		} catch {
			throw GroupFailure(message: "\(skill.path): \(error.localizedDescription)")
		}
		return destination
	}

	private static func usableName(_ raw: String) throws(GroupFailure) -> String {
		guard let name = StoreScanner.usableFolderName(raw) else {
			throw GroupFailure(message: "\"\(raw)\" cannot be a folder name.")
		}
		return name
	}

	/// ensureFree refuses a destination that is already taken, unless it differs from `current` only in capital letters.
	private static func ensureFree(_ destination: URL, except current: String?) throws(GroupFailure) {
		if destination.lastPathComponent.lowercased() != current?.lowercased(), FilePaths.entryType(destination) != nil {
			throw GroupFailure(message: "\(destination.path) already exists.")
		}
	}
}
