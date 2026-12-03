import Foundation
@testable import Slate

final class Sandbox {
	let root: URL

	init() throws {
		let base = URL(fileURLWithPath: FilePaths.resolved(FileManager.default.temporaryDirectory))
		root = base.appendingPathComponent("SlateTests-\(UUID().uuidString)", isDirectory: true)
		try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
	}

	deinit {
		try? FileManager.default.removeItem(at: root)
	}

	var paths: SuitePaths { SuitePaths(suites: url("suites")) }
	var store: URL { paths.store }

	func url(_ relative: String) -> URL {
		root.appendingPathComponent(relative)
	}

	@discardableResult
	func write(_ relative: String, _ content: String) throws -> URL {
		let file = url(relative)
		try FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
		try content.write(to: file, atomically: true, encoding: .utf8)
		return file
	}

	@discardableResult
	func skill(_ relative: String, name: String?, description: String = "A skill.") throws -> URL {
		let front = name.map { "name: \($0)\n" } ?? ""
		try write("\(relative)/SKILL.md", "---\n\(front)description: \(description)\n---\n# Body\n")
		return url(relative)
	}

	func mkdir(_ relative: String) throws {
		try FileManager.default.createDirectory(at: url(relative), withIntermediateDirectories: true)
	}

	func link(_ relative: String, to destination: String) throws {
		let at = url(relative)
		try FileManager.default.createDirectory(at: at.deletingLastPathComponent(), withIntermediateDirectories: true)
		try FileManager.default.createSymbolicLink(atPath: at.path, withDestinationPath: destination)
	}

	func read(_ relative: String) -> String? {
		try? String(contentsOf: url(relative), encoding: .utf8)
	}

	func entries(_ relative: String) -> [String] {
		((try? FileManager.default.contentsOfDirectory(atPath: url(relative).path)) ?? []).sorted()
	}

	func type(_ relative: String) -> FileAttributeType? {
		FilePaths.entryType(url(relative))
	}

	func linkDestination(_ relative: String) -> String? {
		try? FileManager.default.destinationOfSymbolicLink(atPath: url(relative).path)
	}

	/// snapshot lists every path under the folder, with file contents and link destinations, to compare a tree before and after an operation.
	func snapshot(_ relative: String) -> [String: String] {
		let base = url(relative)
		var result: [String: String] = [:]
		guard let enumerator = FileManager.default.enumerator(atPath: base.path) else {
			return result
		}
		while let item = enumerator.nextObject() as? String {
			let full = base.appendingPathComponent(item)
			switch FilePaths.entryType(full) {
			case .typeSymbolicLink?:
				result[item] = "link:" + ((try? FileManager.default.destinationOfSymbolicLink(atPath: full.path)) ?? "")
			case .typeDirectory?:
				result[item] = "dir"
			default:
				result[item] = "file:" + ((try? String(contentsOf: full, encoding: .utf8)) ?? "?")
			}
		}
		return result
	}
}
