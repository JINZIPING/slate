import Foundation

struct SuitePaths: Sendable {
	let suites: URL

	/// store is the folder that holds the skills and group folders: the suites folder itself, beside slates.json.
	var store: URL { suites }
	var config: URL { suites.appendingPathComponent("slates.json", isDirectory: false) }

	static let standard = SuitePaths(
		suites: FileManager.default.homeDirectoryForCurrentUser
			.appendingPathComponent(".agents/skills-suites", isDirectory: true)
	)
}

enum FilePaths {
	/// resolved returns the path with every symbolic link resolved. A part that does not exist yet is appended to the resolved path of its nearest existing ancestor.
	static func resolved(_ url: URL) -> String {
		let path = url.standardizedFileURL.path
		if let real = realpath(path, nil) {
			defer { free(real) }
			return String(cString: real)
		}
		let parent = (path as NSString).deletingLastPathComponent
		if parent == path {
			return path
		}
		return (resolved(URL(fileURLWithPath: parent)) as NSString)
			.appendingPathComponent((path as NSString).lastPathComponent)
	}

	/// relativePath returns the path that leads from the absolute directory `directory` to the absolute path `path`.
	static func relativePath(from directory: String, to path: String) -> String {
		let start = (directory as NSString).pathComponents
		let end = (path as NSString).pathComponents
		let shared = zip(start, end).prefix { $0 == $1 }.count
		return (Array(repeating: "..", count: start.count - shared) + end[shared...]).joined(separator: "/")
	}

	/// subpath returns the path of `url` below the folder `base`, joined with "/".
	static func subpath(of url: URL, in base: URL) -> String {
		url.standardizedFileURL.pathComponents.dropFirst(base.standardizedFileURL.pathComponents.count).joined(separator: "/")
	}

	static func isSameOrInside(_ path: String, _ ancestor: String) -> Bool {
		path == ancestor || path.hasPrefix(ancestor.hasSuffix("/") ? ancestor : ancestor + "/")
	}

	/// entryType returns the type of the entry itself, without following a symbolic link at that path, or nil when nothing is there.
	static func entryType(_ url: URL) -> FileAttributeType? {
		(try? FileManager.default.attributesOfItem(atPath: url.path))?[.type] as? FileAttributeType
	}

	static func isDirectory(_ url: URL) -> Bool {
		var isDirectory: ObjCBool = false
		return FileManager.default.fileExists(atPath: url.path, isDirectory: &isDirectory) && isDirectory.boolValue
	}
}
