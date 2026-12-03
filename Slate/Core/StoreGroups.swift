import Foundation

struct GroupedSkill: Identifiable, Equatable, Sendable {
	let skill: Skill
	/// remainder holds the folders between the group and the skill, for a skill placed deeper than one group.
	let remainder: String?

	var id: String { skill.id }
}

struct StoreGroup: Identifiable, Equatable, Sendable {
	/// name is nil for the skills at the top of the store.
	let name: String?
	let skills: [GroupedSkill]

	var id: String { name ?? "" }

	/// place splits a skill's path in the store into its group, the first of its folders, and the folders between the group and the skill.
	static func place(_ storePath: String) -> (group: String?, remainder: String?) {
		let folders = storePath.split(separator: "/").map(String.init).dropLast()
		let rest = folders.dropFirst()
		return (folders.first, rest.isEmpty ? nil : rest.joined(separator: "/"))
	}

	/// orderedNames sorts group names the way the store lists them, with nil, the top of the store, first.
	static func orderedNames(_ names: some Sequence<String?>) -> [String?] {
		[nil] + Set(names.compactMap { $0 }).sorted { $0.localizedStandardCompare($1) == .orderedAscending }
	}

	/// groups lists the skills at the top of the store first, then one group per top folder, each sorted by name. `folders` names group folders to list even when they hold no skill.
	static func groups(of skills: [Skill], folders: [String] = [], in store: URL) -> [StoreGroup] {
		let placed = skills.map { skill in
			let place = place(skill.storePath(in: store))
			return (group: place.group, entry: GroupedSkill(skill: skill, remainder: place.remainder))
		}
		var byGroup = Dictionary(grouping: placed, by: \.group)
		for folder in folders where byGroup[folder] == nil {
			byGroup[folder] = []
		}
		return orderedNames(byGroup.keys).compactMap { name in
			byGroup[name].map { members in
				let sorted = members.map(\.entry).sorted {
					$0.skill.displayName.localizedCaseInsensitiveCompare($1.skill.displayName) == .orderedAscending
				}
				return StoreGroup(name: name, skills: sorted)
			}
		}
	}
}
