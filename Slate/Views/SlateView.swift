import SwiftUI

struct SlateView: View {
	private struct EntryGroup: Identifiable {
		let name: String?
		let entries: [(entry: String, remainder: String?)]

		var id: String { name ?? "" }
	}

	@Environment(AppModel.self) private var model
	let slate: Slate
	@Binding var selection: Set<String>
	@State private var addingSkills = false
	@State private var exporting = false
	@State private var expanded = Set<String>()

	var body: some View {
		List(selection: $selection) {
			ForEach(groups) { group in
				if let name = group.name {
					GroupHeader(name: name, count: group.entries.count, expanded: $expanded)
					if expanded.contains(name) {
						rows(group)
					}
				} else {
					rows(group)
				}
			}
		}
		.contextMenu(forSelectionType: String.self) { entries in
			if entries.count == 1, let entry = entries.first, let skill = model.skill(at: entry) {
				Button("Reveal in Finder") {
					NSWorkspace.shared.activateFileViewerSelecting([skill.path])
				}
			}
			Button("Remove from Slate") {
				remove(entries)
			}
			.disabled(entries.isEmpty || !model.canEditSlates)
		}
		.onDeleteCommand {
			remove(selection)
		}
		.overlay {
			if slate.skills.isEmpty {
				ContentUnavailableView {
					Label("No Skills", systemImage: "square.stack.3d.up")
				} description: {
					Text("Add skills from the store.")
				} actions: {
					Button("Add Skills...") {
						addingSkills = true
					}
					.disabled(!model.canEditSlates)
				}
			}
		}
		.navigationTitle(slate.name)
		.toolbar {
			ToolbarItemGroup {
				Button("Add Skills", systemImage: "plus") {
					addingSkills = true
				}
				.help("Add Skills")
				.disabled(!model.canEditSlates)
				Button("Remove", systemImage: "minus") {
					remove(selection)
				}
				.help("Remove from Slate")
				.disabled(selection.isEmpty || !model.canEditSlates)
				Button("Export", systemImage: "square.and.arrow.up") {
					exporting = true
				}
				.help("Export to Project")
			}
		}
		.sheet(isPresented: $addingSkills) {
			AddSkillsSheet(slate: slate)
		}
		.sheet(isPresented: $exporting) {
			ExportSheet(slate: slate)
		}
	}

	/// groups groups the slate's entries the way the store groups its skills, keeping the slate's order within a group.
	private var groups: [EntryGroup] {
		let placed = slate.skills.map { entry in
			let place = StoreGroup.place(entry)
			return (group: place.group, entry: (entry: entry, remainder: place.remainder))
		}
		let byGroup = Dictionary(grouping: placed, by: \.group)
		return StoreGroup.orderedNames(byGroup.keys).compactMap { name in
			byGroup[name].map { EntryGroup(name: name, entries: $0.map(\.entry)) }
		}
	}

	private func rows(_ group: EntryGroup) -> some View {
		ForEach(group.entries, id: \.entry) { item in
			row(item.entry, remainder: item.remainder)
				.tag(item.entry)
		}
	}

	@ViewBuilder
	private func row(_ entry: String, remainder: String?) -> some View {
		if let skill = model.skill(at: entry) {
			SkillRow(skill: skill, location: remainder)
		} else {
			HStack(spacing: 6) {
				Text(entry)
					.fontWeight(.medium)
				Marker(text: "Missing", color: .red)
			}
			.padding(.vertical, 2)
		}
	}

	private func remove(_ entries: Set<String>) {
		guard !entries.isEmpty else {
			return
		}
		model.removeSkills(entries, from: slate.key)
		selection.subtract(entries)
	}
}

struct AddSkillsSheet: View {
	@Environment(AppModel.self) private var model
	@Environment(\.dismiss) private var dismiss
	let slate: Slate
	/// isNew is true when the sheet names and creates a slate instead of adding to `slate`.
	private let isNew: Bool
	@State private var name: String
	@State private var nameError: String?
	@State private var chosen = Set<String>()
	@State private var expanded = Set<String>()

	init(slate: Slate) {
		self.slate = slate
		isNew = false
		_name = State(initialValue: slate.name)
	}

	init(newSlateNamed name: String) {
		slate = Slate(name: name, skills: [])
		isNew = true
		_name = State(initialValue: name)
	}

	private var candidates: [Skill] {
		model.skills.filter { !$0.isUnreadable }
	}

	private var memberEntries: Set<String> {
		Set(slate.skills.map { $0.lowercased() })
	}

	/// takenKeys holds the names already in the slate or chosen; the slate exports flat, so a second skill of a taken name cannot join.
	private var takenKeys: Set<String> {
		let members = slate.skills.compactMap { model.skill(at: $0)?.key }
		let picked = candidates.filter { chosen.contains(entry(of: $0)) }.compactMap(\.key)
		return Set(members + picked)
	}

	private func entry(of skill: Skill) -> String {
		skill.storePath(in: model.paths.store)
	}

	private func isMember(_ skill: Skill) -> Bool {
		memberEntries.contains(entry(of: skill).lowercased())
	}

	/// addable lists the group's skills that can still be chosen, leaving out a skill whose name an earlier one in the list takes.
	private func addable(_ group: StoreGroup) -> [String] {
		var taken = takenKeys
		return group.skills.map(\.skill).filter { skill in
			!isMember(skill) && !chosen.contains(entry(of: skill)) && taken.insert(skill.key ?? "").inserted
		}.map(entry(of:))
	}

	private func picked(_ group: StoreGroup) -> [String] {
		group.skills.map { entry(of: $0.skill) }.filter(chosen.contains)
	}

	var body: some View {
		VStack(alignment: .leading, spacing: 0) {
			if isNew {
				VStack(alignment: .leading, spacing: 8) {
					Text("New Slate")
						.font(.headline)
					TextField("Name", text: $name)
						.onSubmit(save)
					if let nameError {
						Text(nameError)
							.font(.caption)
							.foregroundStyle(.red)
					}
				}
				.padding()
			} else {
				Text("Add Skills to \"\(slate.name)\"")
					.font(.headline)
					.padding()
			}
			List {
				ForEach(StoreGroup.groups(of: candidates, in: model.paths.store)) { group in
					if let name = group.name {
						GroupHeader(name: name, count: group.skills.count, expanded: $expanded) {
							groupToggle(group, name: name)
						}
						if expanded.contains(name) {
							rows(group)
						}
					} else {
						rows(group)
					}
				}
			}
			.overlay {
				if candidates.isEmpty {
					ContentUnavailableView {
						Label("No Skills in the Store", systemImage: "books.vertical")
					} description: {
						Text("Import skills into the store, then add them to this slate.")
					} actions: {
						Button("Import Skills...") {
							dismiss()
							DispatchQueue.main.async {
								model.importing = true
							}
						}
					}
				}
			}
			Divider()
			HStack {
				Spacer()
				Button("Cancel", role: .cancel) {
					dismiss()
				}
				.keyboardShortcut(.cancelAction)
				Button(isNew ? "Create" : "Add", action: save)
					.keyboardShortcut(.defaultAction)
					.disabled(!isNew && chosen.isEmpty)
			}
			.padding()
		}
		.frame(width: 480, height: 520)
	}

	private func save() {
		let entries = candidates.map(entry(of:)).filter(chosen.contains)
		if isNew {
			nameError = model.createSlate(named: name, skills: entries)
			if nameError != nil {
				return
			}
		} else {
			model.addSkills(entries, to: slate.key)
		}
		dismiss()
	}

	private func groupToggle(_ group: StoreGroup, name: String) -> some View {
		let addable = addable(group)
		let picked = picked(group)
		let joined = !picked.isEmpty || group.skills.contains { isMember($0.skill) }
		return Toggle(name, isOn: Binding(
			get: { addable.isEmpty && joined },
			set: { if $0 { chosen.formUnion(addable) } else { chosen.subtract(picked) } }
		))
		.toggleStyle(.checkbox)
		.labelsHidden()
		.disabled(addable.isEmpty && picked.isEmpty)
		.help("Choose every skill in \(name) that can join this slate")
	}

	private func rows(_ group: StoreGroup) -> some View {
		ForEach(group.skills) { grouped in
			let skill = grouped.skill
			let path = entry(of: skill)
			let member = isMember(skill)
			let picked = chosen.contains(path)
			let clash = !member && !picked && takenKeys.contains(skill.key ?? "")
			Toggle(isOn: Binding(
				get: { member || picked },
				set: { if $0 { chosen.insert(path) } else { chosen.remove(path) } }
			)) {
				SkillRow(skill: skill, location: grouped.remainder)
			}
			.toggleStyle(.checkbox)
			.disabled(member || clash)
			.help(clash ? "This slate already has a skill named \(skill.displayName)." : "")
		}
	}
}

struct ExportSheet: View {
	@Environment(AppModel.self) private var model
	@Environment(\.dismiss) private var dismiss
	let slate: Slate
	@State private var mode: ExportMode = .link
	@State private var project: URL?

	var body: some View {
		VStack(alignment: .leading, spacing: 16) {
			Text("Export \"\(slate.name)\"")
				.font(.headline)
			Form {
				Picker("Write skills as", selection: $mode) {
					Text("Links into the store").tag(ExportMode.link)
					Text("Copies in .agents/skills, with .claude/skills linking to that folder").tag(ExportMode.copy)
				}
				.pickerStyle(.radioGroup)
				LabeledContent("Project") {
					HStack {
						Text(project?.path ?? "None chosen")
							.foregroundStyle(project == nil ? .secondary : .primary)
							.truncationMode(.middle)
							.lineLimit(2)
						Button("Choose Project...") {
							project = FolderPanel.choose(
								prompt: "Choose",
								message: "Choose the project to write .claude/skills and .agents/skills into.",
								multiple: false
							).first ?? project
						}
					}
				}
			}
			HStack {
				Spacer()
				Button("Cancel", role: .cancel) {
					dismiss()
				}
				.keyboardShortcut(.cancelAction)
				Button("Export") {
					guard let project else {
						return
					}
					dismiss()
					let key = slate.key
					let mode = mode
					DispatchQueue.main.async {
						model.beginExport(slateKey: key, project: project, mode: mode)
					}
				}
				.keyboardShortcut(.defaultAction)
				.disabled(project == nil)
			}
		}
		.padding()
		.frame(width: 520)
	}
}
