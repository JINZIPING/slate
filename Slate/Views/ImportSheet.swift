import SwiftUI

struct ImportSheet: View {
	private enum Source {
		case folders
		case gitHub
	}

	private enum GroupChoice: Hashable {
		case none
		case existing(String)
		case new
	}

	@Environment(AppModel.self) private var model
	@Environment(\.dismiss) private var dismiss
	@State private var source = Source.folders
	@State private var folders: [URL] = []
	@State private var repositoryInput = ""
	@State private var groupChoice = GroupChoice.none
	@State private var newGroup = ""
	@State private var cloning = false
	@State private var failure: String?

	private var repository: Repository? {
		Repository(repositoryInput)
	}

	private var group: String? {
		switch groupChoice {
		case .none: nil
		case .existing(let name): name
		case .new: StoreScanner.usableFolderName(newGroup)
		}
	}

	private var canImport: Bool {
		let hasSource = source == .folders ? !folders.isEmpty : repository != nil
		return hasSource && (groupChoice != .new || group != nil) && !cloning
	}

	var body: some View {
		VStack(alignment: .leading, spacing: 16) {
			Text("Import Skills")
				.font(.headline)
			Form {
				Picker("From", selection: $source) {
					Text("Folders").tag(Source.folders)
					Text("GitHub").tag(Source.gitHub)
				}
				.pickerStyle(.segmented)
				switch source {
				case .folders:
					LabeledContent("Folders") {
						HStack {
							Text(folders.isEmpty ? "None chosen" : folders.map(\.lastPathComponent).joined(separator: ", "))
								.foregroundStyle(folders.isEmpty ? .secondary : .primary)
								.truncationMode(.middle)
								.lineLimit(2)
							Button("Choose...") {
								let chosen = FolderPanel.chooseImportSources()
								if !chosen.isEmpty {
									folders = chosen
								}
							}
						}
					}
				case .gitHub:
					TextField("Repository", text: $repositoryInput, prompt: Text("owner/repo, or a clone URL"))
						.onSubmit(start)
				}
				Picker("Group", selection: $groupChoice) {
					Text("None").tag(GroupChoice.none)
					ForEach(model.groupNames, id: \.self) { name in
						Text(name).tag(GroupChoice.existing(name))
					}
					Divider()
					Text("New Group...").tag(GroupChoice.new)
				}
				if groupChoice == .new {
					TextField("Name", text: $newGroup, prompt: Text("New group name"))
						.onSubmit(start)
				}
			}
			.disabled(cloning)
			Text("Every skill found in the source, at any depth, is copied side by side into the group.")
				.font(.caption)
				.foregroundStyle(.secondary)
			if let failure {
				Text(failure)
					.font(.caption)
					.foregroundStyle(.red)
					.textSelection(.enabled)
			}
			HStack {
				if cloning {
					ProgressView()
						.controlSize(.small)
					Text("Cloning \(repository?.name ?? "")...")
						.foregroundStyle(.secondary)
				}
				Spacer()
				Button("Cancel", role: .cancel) {
					dismiss()
				}
				.keyboardShortcut(.cancelAction)
				.disabled(cloning)
				Button("Import", action: start)
					.keyboardShortcut(.defaultAction)
					.disabled(!canImport)
			}
		}
		.padding()
		.frame(width: 480)
	}

	private func start() {
		guard canImport else {
			return
		}
		let group = group
		switch source {
		case .folders:
			let folders = folders
			dismiss()
			DispatchQueue.main.async {
				model.beginImport(from: folders, group: group)
			}
		case .gitHub:
			guard let repository else {
				return
			}
			cloning = true
			failure = nil
			Task {
				do throws(GitFailure) {
					let clone = try await model.cloneRepository(repository)
					dismiss()
					DispatchQueue.main.async {
						model.beginImport(cloned: clone, group: group)
					}
				} catch {
					cloning = false
					failure = error.message
				}
			}
		}
	}
}
