import SwiftUI

struct SidebarView: View {
	@Environment(AppModel.self) private var model
	@State private var editingKey: String?
	@State private var draftName = ""
	@State private var nameError: String?
	@FocusState private var focusedKey: String?
	@State private var creatingSlate = false

	var body: some View {
		@Bindable var model = model
		List(selection: $model.selection) {
			Label("Store", systemImage: "tray.full")
				.tag(SidebarItem.store)
			Section("Slates") {
				ForEach(model.slates, id: \.key) { slate in
					row(slate)
						.tag(SidebarItem.slate(slate.key))
				}
			}
		}
		.contextMenu(forSelectionType: SidebarItem.self) { items in
			if let slate = editableSlate(items) {
				Button("Rename") {
					startRenaming(slate)
				}
				Button("Delete", role: .destructive) {
					model.deleteSlate(slate.key)
				}
				.keyboardShortcut(.delete, modifiers: .command)
			}
		} primaryAction: { items in
			if let slate = editableSlate(items) {
				startRenaming(slate)
			}
		}
		.focusedValue(\.delete, deleteSelectedSlate)
		.safeAreaInset(edge: .bottom, spacing: 0) {
			footer
		}
		.onChange(of: focusedKey) { previous, _ in
			if previous != nil, previous == editingKey {
				commitRename()
			}
		}
	}

	private func row(_ slate: Slate) -> some View {
		HStack {
			if editingKey == slate.key {
				Label {
					TextField("Name", text: $draftName)
						.textFieldStyle(.plain)
						.focused($focusedKey, equals: slate.key)
						.onSubmit(commitRename)
						.onExitCommand {
							editingKey = nil
						}
				} icon: {
					Image(systemName: "square.stack.3d.up")
				}
			} else {
				Label(slate.name, systemImage: "square.stack.3d.up")
			}
			Spacer()
			if model.hasProblems(slate) {
				Image(systemName: "exclamationmark.triangle.fill")
					.foregroundStyle(.yellow)
					.help("Some skills in this slate are missing or ambiguous")
			}
		}
	}

	private var deleteSelectedSlate: DeleteAction? {
		guard editingKey == nil, model.canEditSlates, case .slate(let key)? = model.selection else {
			return nil
		}
		return DeleteAction(title: "Delete Slate") { model.deleteSlate(key) }
	}

	private func editableSlate(_ items: Set<SidebarItem>) -> Slate? {
		guard model.canEditSlates, items.count == 1, case .slate(let key) = items.first else {
			return nil
		}
		return model.slate(withKey: key)
	}

	private var footer: some View {
		VStack(alignment: .leading, spacing: 6) {
			if let error = model.configError {
				Text(error)
					.font(.caption)
					.foregroundStyle(.red)
					.textSelection(.enabled)
			}
			if let nameError {
				Text(nameError)
					.font(.caption)
					.foregroundStyle(.red)
			}
			if !model.hasUsableSkill {
				Text("Import skills to create a slate.")
					.font(.caption)
					.foregroundStyle(.secondary)
			}
			Button {
				creatingSlate = true
			} label: {
				Label("New Slate", systemImage: "plus")
			}
			.buttonStyle(.borderless)
			.disabled(!model.canCreateSlate)
			.help("New Slate")
			.sheet(isPresented: $creatingSlate) {
				AddSkillsSheet(newSlateNamed: SlateRules.untitledName(in: model.slates))
			}
		}
		.frame(maxWidth: .infinity, alignment: .leading)
		.padding(10)
	}

	private func startRenaming(_ slate: Slate) {
		guard model.canEditSlates else {
			return
		}
		commitRename()
		nameError = nil
		draftName = slate.name
		editingKey = slate.key
		DispatchQueue.main.async {
			focusedKey = slate.key
		}
	}

	private func commitRename() {
		guard let key = editingKey else {
			return
		}
		editingKey = nil
		nameError = model.rename(key, to: draftName)
	}
}
