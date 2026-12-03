import Foundation
import Yams

struct Skill: Identifiable, Hashable, Sendable {
	let path: URL
	let declaredName: String?
	let description: String?

	var id: String { path.path }
	var directoryName: String { path.lastPathComponent }
	var displayName: String { declaredName ?? directoryName }
	var isUnreadable: Bool { declaredName == nil }
	/// key is the declared name lowercased, used wherever declared names are compared.
	var key: String? { declaredName?.lowercased() }

	/// storePath returns the skill's path relative to the store, which is how a slate refers to it.
	func storePath(in store: URL) -> String {
		FilePaths.subpath(of: path, in: store)
	}
}

struct FileNode: Identifiable, Hashable, Sendable {
	let path: String
	let name: String
	let children: [FileNode]?

	var id: String { path }
}

enum StoreState: Equatable, Sendable {
	case missing
	case loaded([Skill])

	var skills: [Skill] {
		if case .loaded(let skills) = self { skills } else { [] }
	}

	/// sharedKeys holds the declared names, lowercased, that more than one skill in the store has.
	var sharedKeys: Set<String> {
		Set(Dictionary(grouping: skills.compactMap(\.key), by: { $0 }).filter { $0.value.count > 1 }.keys)
	}

	/// skill resolves a slate entry, a path relative to the store compared ignoring case, to the skill there.
	func skill(at entry: String, in store: URL) -> Skill? {
		skills.first { $0.storePath(in: store).lowercased() == entry.lowercased() }
	}
}

enum StoreScanner {
	static let skillFileName = "SKILL.md"

	static func scanStore(at store: URL) -> StoreState {
		guard FilePaths.isDirectory(store) else {
			return .missing
		}
		return .loaded(findSkills(under: store))
	}

	static func findSkills(under root: URL) -> [Skill] {
		var visited = Set<String>()
		var skills: [Skill] = []
		walk(root, visited: &visited, skills: &skills)
		return skills
	}

	private static func walk(_ directory: URL, visited: inout Set<String>, skills: inout [Skill]) {
		guard visited.insert(FilePaths.resolved(directory)).inserted else {
			return
		}
		let fileManager = FileManager.default
		if fileManager.fileExists(atPath: directory.appendingPathComponent(skillFileName).path) {
			skills.append(readSkill(at: directory))
			return
		}
		guard let names = try? fileManager.contentsOfDirectory(atPath: directory.path) else {
			return
		}
		for name in names.sorted() where !name.hasPrefix(".") {
			let entry = directory.appendingPathComponent(name, isDirectory: true)
			if FilePaths.isDirectory(entry) {
				walk(entry, visited: &visited, skills: &skills)
			}
		}
	}

	static func readSkill(at directory: URL) -> Skill {
		guard let data = FileManager.default.contents(atPath: directory.appendingPathComponent(skillFileName).path),
			let text = String(data: data, encoding: .utf8),
			let fields = frontMatterFields(of: text)
		else {
			return Skill(path: directory, declaredName: nil, description: nil)
		}
		return Skill(
			path: directory,
			declaredName: (fields["name"] as? String).flatMap(usableName),
			description: (fields["description"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines)
		)
	}

	static func usableName(_ raw: String) -> String? {
		let name = raw.trimmingCharacters(in: .whitespacesAndNewlines)
		if name.isEmpty || name == "." || name == ".." || name.contains("/") || name.contains("\\") {
			return nil
		}
		return name
	}

	/// usableFolderName is a usable name that does not start with a dot, since the store hides folders that do.
	static func usableFolderName(_ raw: String) -> String? {
		usableName(raw).flatMap { $0.hasPrefix(".") ? nil : $0 }
	}

	/// splitFrontMatter separates the YAML between the leading `---` lines from the Markdown body, or returns nil when the text has no front matter.
	static func splitFrontMatter(_ text: String) -> (yaml: String, body: String)? {
		let content = text.hasPrefix("\u{FEFF}") ? String(text.dropFirst()) : text
		let lines = content.split(omittingEmptySubsequences: false, whereSeparator: \.isNewline)
		guard let first = lines.first, first.trimmingCharacters(in: .whitespaces) == "---" else {
			return nil
		}
		guard let end = lines.indices.dropFirst().first(where: {
			let line = lines[$0].trimmingCharacters(in: .whitespaces)
			return line == "---" || line == "..."
		}) else {
			return nil
		}
		return (
			lines[1..<end].joined(separator: "\n"),
			lines[(end + 1)...].joined(separator: "\n")
		)
	}

	static func frontMatterFields(of text: String) -> [String: Any]? {
		guard let yaml = splitFrontMatter(text)?.yaml else {
			return nil
		}
		return (try? Yams.load(yaml: yaml)) as? [String: Any]
	}

	static func markdownBody(of text: String) -> String {
		splitFrontMatter(text)?.body ?? text
	}

	static func fileTree(of directory: URL) -> [FileNode] {
		var visited: Set<String> = [FilePaths.resolved(directory)]
		return children(of: directory, visited: &visited)
	}

	private static func children(of directory: URL, visited: inout Set<String>) -> [FileNode] {
		guard let names = try? FileManager.default.contentsOfDirectory(atPath: directory.path) else {
			return []
		}
		var nodes: [FileNode] = []
		for name in names.sorted(by: { $0.localizedStandardCompare($1) == .orderedAscending }) where !name.hasPrefix(".") {
			let url = directory.appendingPathComponent(name)
			if FilePaths.isDirectory(url) {
				let inner = visited.insert(FilePaths.resolved(url)).inserted ? children(of: url, visited: &visited) : []
				nodes.append(FileNode(path: url.path, name: name, children: inner))
			} else {
				nodes.append(FileNode(path: url.path, name: name, children: nil))
			}
		}
		return nodes
	}
}
