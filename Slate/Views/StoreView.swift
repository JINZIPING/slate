import SwiftUI

struct StoreView: View {
	@Environment(AppModel.self) private var model
	@Binding var selection: Set<String>
	@State private var expanded = Set<String>()
	@State private var renamingGroup: String?
	@State private var draftName = ""
	@State private var creatingGroup = false
	@State private var trashingGroup: StoreGroup?

	var body: some View {
		content
			.navigationTitle("Store")
			.toolbar {
				ToolbarItemGroup {
					Button("Import", systemImage: "square.and.arrow.down") {
						model.importing = true
					}
					.help("Import Skills")
				}
			}
			.alert(
				"Rename Group",
				isPresented: Binding(get: { renamingGroup != nil }, set: { if !$0 { renamingGroup = nil } }),
				presenting: renamingGroup
			) { group in
				TextField("Name", text: $draftName)
				Button("Rename") {
					renameGroup(group)
				}
				Button("Cancel", role: .cancel) {}
			} message: { _ in
				Text("Slates that use skills in this group follow the new name.")
			}
			.alert(
				"Move \"\(trashingGroup?.name ?? "")\" to the Trash?",
				isPresented: Binding(get: { trashingGroup != nil }, set: { if !$0 { trashingGroup = nil } }),
				presenting: trashingGroup
			) { group in
				Button("Move to Trash", role: .destructive) {
					trashGroup(group)
				}
				Button("Cancel", role: .cancel) {}
			} message: { group in
				Text("The group and the \(group.skills.count) skill\(group.skills.count == 1 ? "" : "s") in it go to the Trash. Slates that use them show them as missing.")
			}
			.alert("New Group", isPresented: $creatingGroup) {
				TextField("Name", text: $draftName)
				Button("Create") {
					if let name = model.createGroup(draftName) {
						expanded.insert(name)
					}
				}
				Button("Cancel", role: .cancel) {}
			} message: {
				Text("Import skills into the group, or place skill folders in it.")
			}
	}

	@ViewBuilder
	private var content: some View {
		switch model.store {
		case .missing:
			ContentUnavailableView {
				Label("The store is missing", systemImage: "folder.badge.questionmark")
			} description: {
				Text(model.paths.store.path)
					.textSelection(.enabled)
			} actions: {
				Button("Import Skills...") {
					model.importing = true
				}
			}
		case .loaded:
			skillList
		}
	}

	private var skillList: some View {
		List(selection: $selection) {
			ForEach(model.storeGroups) { group in
				if let name = group.name {
					GroupHeader(name: name, count: group.skills.count, expanded: $expanded)
						.contextMenu {
							Button("Rename Group...") {
								draftName = name
								renamingGroup = name
							}
							Button("Move to Trash...") {
								trashingGroup = group
							}
							Divider()
							Button("New Group...", action: startCreatingGroup)
						}
					if expanded.contains(name) {
						rows(group)
					}
				} else {
					rows(group)
				}
			}
		}
		.contextMenu(forSelectionType: String.self) { ids in
			let chosen = skills(ids)
			if ids.isEmpty {
				Button("New Group...", action: startCreatingGroup)
			}
			if chosen.count == 1 {
				Button("Reveal in Finder") {
					NSWorkspace.shared.activateFileViewerSelecting([chosen[0].path])
				}
			}
			if !chosen.isEmpty {
				Menu("Move to Group") {
					let current = Set(chosen.map { StoreGroup.place($0.storePath(in: model.paths.store)).group })
					ForEach(StoreGroup.orderedNames(model.groupNames).filter { current != [$0] }, id: \.self) { group in
						Button(group ?? "None") {
							move(chosen, to: group)
						}
					}
				}
				Button("Move to Trash") {
					trash(chosen)
				}
			}
		}
		.focusedValue(\.delete, selection.isEmpty ? nil : DeleteAction(title: "Move to Trash") { trash(skills(selection)) })
		.listFooter {
			Button(action: startCreatingGroup) {
				Label("New Group", systemImage: "folder.badge.plus")
			}
			.buttonStyle(.footer)
			.help("New Group")
		}
		.overlay {
			if model.storeGroups.isEmpty {
				ContentUnavailableView("No Skills", systemImage: "books.vertical", description: Text("Import skills, or place them in \(model.paths.store.path)."))
			}
		}
	}

	private func rows(_ group: StoreGroup) -> some View {
		let shared = model.store.sharedKeys
		return ForEach(group.skills) { entry in
			SkillRow(skill: entry.skill, location: entry.remainder, sharesName: shared.contains(entry.skill.key ?? ""))
				.tag(entry.skill.id)
		}
	}

	private func startCreatingGroup() {
		draftName = ""
		creatingGroup = true
	}

	private func renameGroup(_ group: String) {
		let folder = model.paths.store.appendingPathComponent(group, isDirectory: true)
		guard let renamed = model.renameGroup(group, to: draftName), renamed != folder else {
			return
		}
		selection = Set(selection.map { selected in
			FilePaths.isSameOrInside(selected, folder.path) ? renamed.path + selected.dropFirst(folder.path.count) : selected
		})
		if expanded.remove(group) != nil {
			expanded.insert(renamed.lastPathComponent)
		}
	}

	private func skills(_ ids: Set<String>) -> [Skill] {
		model.skills.filter { ids.contains($0.id) }
	}

	private func trashGroup(_ group: StoreGroup) {
		guard let name = group.name else {
			return
		}
		model.trashGroup(name)
		selection.subtract(group.skills.map(\.skill.id))
		expanded.remove(name)
	}

	private func move(_ skills: [Skill], to group: String?) {
		let moved = model.moveSkills(skills, to: group)
		selection.subtract(skills.map(\.id))
		selection.formUnion(moved.map(\.path))
		if let group {
			expanded.insert(group)
		}
	}

	private func trash(_ skills: [Skill]) {
		model.trash(skills)
		selection.subtract(skills.map(\.id))
	}
}

/// GroupHeader is the row that starts a group in a skill list: a chevron that folds the group, an optional control, the group's name, and how many skills it holds. Groups start folded; `expanded` holds the names of the open ones.
struct GroupHeader<Control: View>: View {
	let name: String
	let count: Int
	@Binding var expanded: Set<String>
	@ViewBuilder var control: Control

	var body: some View {
		let isExpanded = expanded.contains(name)
		HStack(spacing: 6) {
			Image(systemName: "chevron.right")
				.font(.caption.weight(.semibold))
				.rotationEffect(.degrees(isExpanded ? 90 : 0))
			control
			Text(name)
				.fontWeight(.semibold)
			Text("\(count)")
				.foregroundStyle(.tertiary)
			Spacer()
		}
		.foregroundStyle(.secondary)
		.contentShape(Rectangle())
		.onTapGesture {
			if isExpanded {
				expanded.remove(name)
			} else {
				expanded.insert(name)
			}
		}
	}
}

extension GroupHeader where Control == EmptyView {
	init(name: String, count: Int, expanded: Binding<Set<String>>) {
		self.init(name: name, count: count, expanded: expanded) {}
	}
}

struct SkillRow: View {
	let skill: Skill
	var location: String?
	var sharesName = false

	var body: some View {
		VStack(alignment: .leading, spacing: 3) {
			HStack(spacing: 6) {
				Text(skill.displayName)
					.fontWeight(.medium)
				if skill.isUnreadable {
					Marker(text: "Unreadable", color: .orange)
				}
				if sharesName {
					Marker(text: "Same Name", color: .yellow)
						.help("Another skill in the store is named \(skill.displayName).")
				}
			}
			if let description = skill.description {
				Text(description)
					.font(.callout)
					.foregroundStyle(.secondary)
					.lineLimit(2)
					.help(description)
			}
			if let location {
				Text("in \(location)")
					.font(.caption)
					.foregroundStyle(.tertiary)
					.truncationMode(.middle)
					.lineLimit(1)
			}
		}
		.padding(.vertical, 2)
	}
}

struct Marker: View {
	let text: String
	let color: Color

	var body: some View {
		Text(text)
			.font(.caption2.weight(.semibold))
			.foregroundStyle(color)
			.padding(.horizontal, 5)
			.padding(.vertical, 1)
			.background(color.opacity(0.15), in: Capsule())
	}
}
