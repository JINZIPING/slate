import Foundation

struct Slate: Codable, Hashable, Sendable {
	var name: String
	var skills: [String]

	var key: String { name.lowercased() }
}

enum ConfigState: Equatable, Sendable {
	case missing
	case loaded([Slate])
	case invalid(String)
}

struct SlateConfig: Sendable {
	let url: URL

	private struct File: Codable {
		var slates: [Slate]
	}

	func load() -> ConfigState {
		guard FileManager.default.fileExists(atPath: url.path) else {
			return .missing
		}
		let data: Data
		do {
			data = try Data(contentsOf: url)
		} catch {
			return .invalid("\(url.path) cannot be read: \(error.localizedDescription)")
		}
		let file: File
		do {
			file = try JSONDecoder().decode(File.self, from: data)
		} catch {
			return .invalid("\(url.path) is not a valid slate configuration: \(error)")
		}
		let duplicates = Dictionary(grouping: file.slates, by: \.key).values
			.filter { $0.count > 1 }
			.map { "\"\($0[0].name)\"" }
			.sorted()
		if !duplicates.isEmpty {
			return .invalid("\(url.path) has more than one slate named \(duplicates.joined(separator: ", ")).")
		}
		return .loaded(file.slates)
	}

	func save(_ slates: [Slate]) throws {
		let encoder = JSONEncoder()
		encoder.outputFormatting = [.prettyPrinted, .withoutEscapingSlashes]
		try encoder.encode(File(slates: slates)).write(to: url, options: .atomic)
	}
}

enum SlateNameError: Error, Equatable {
	case empty
	case taken(String)

	var message: String {
		switch self {
		case .empty: "A slate name cannot be empty."
		case .taken(let name): "A slate named \"\(name)\" already exists."
		}
	}
}

enum SlateRules {
	/// validatedName trims the name and checks it against every slate except the one at `index`, so a rename that changes only capital letters is accepted.
	static func validatedName(_ raw: String, in slates: [Slate], excluding index: Int?) -> Result<String, SlateNameError> {
		let name = raw.trimmingCharacters(in: .whitespacesAndNewlines)
		if name.isEmpty {
			return .failure(.empty)
		}
		if let clash = slates.indices.first(where: { $0 != index && slates[$0].key == name.lowercased() }) {
			return .failure(.taken(slates[clash].name))
		}
		return .success(name)
	}

	static func untitledName(in slates: [Slate]) -> String {
		let keys = Set(slates.map(\.key))
		if !keys.contains("untitled") {
			return "Untitled"
		}
		var number = 2
		while keys.contains("untitled \(number)") {
			number += 1
		}
		return "Untitled \(number)"
	}

	/// movingFolder points every entry at or inside the store folder `old`, compared ignoring case, at the same place inside `new`.
	static func movingFolder(_ old: String, to new: String, in slates: [Slate]) -> [Slate] {
		let prefix = old.lowercased()
		return slates.map { slate in
			var slate = slate
			slate.skills = slate.skills.map { entry in
				FilePaths.isSameOrInside(entry.lowercased(), prefix) ? new + entry.dropFirst(old.count) : entry
			}
			return slate
		}
	}

	static func adding(_ names: [String], to slate: Slate) -> Slate {
		var slate = slate
		for name in names where !slate.skills.contains(where: { $0.lowercased() == name.lowercased() }) {
			slate.skills.append(name)
		}
		return slate
	}
}
