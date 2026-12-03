import SwiftUI

struct BackupSheet: View {
	@Environment(AppModel.self) private var model
	@Environment(\.dismiss) private var dismiss
	@State private var input = ""
	@State private var connecting = false
	@State private var failure: String?

	private var repository: Repository? {
		Repository(input, overSSH: true)
	}

	var body: some View {
		VStack(alignment: .leading, spacing: 16) {
			Text("Set Up Backup")
				.font(.headline)
			Text("Slate commits \(model.paths.suites.path) with git and pushes it to this repository over SSH, using your SSH keys. Create an empty private repository for it first.")
				.foregroundStyle(.secondary)
				.fixedSize(horizontal: false, vertical: true)
			TextField("Repository", text: $input, prompt: Text("owner/repo, or an SSH URL"))
				.onSubmit(connect)
				.disabled(connecting)
			if let failure {
				Text(failure)
					.font(.caption)
					.foregroundStyle(.red)
					.textSelection(.enabled)
			}
			HStack {
				if connecting {
					ProgressView()
						.controlSize(.small)
				}
				Spacer()
				Button("Cancel", role: .cancel) {
					dismiss()
				}
				.keyboardShortcut(.cancelAction)
				.disabled(connecting)
				Button("Back Up", action: connect)
					.keyboardShortcut(.defaultAction)
					.disabled(repository == nil || connecting)
			}
		}
		.padding()
		.frame(width: 480)
	}

	private func connect() {
		guard let repository, !connecting else {
			return
		}
		connecting = true
		failure = nil
		Task {
			do throws(GitFailure) {
				try await model.connectBackup(to: repository.url)
				dismiss()
				DispatchQueue.main.async {
					model.startBackup()
				}
			} catch {
				connecting = false
				failure = error.message
			}
		}
	}
}

struct BackupReviewSheet: View {
	@Environment(AppModel.self) private var model
	@Environment(\.dismiss) private var dismiss
	let pending: PendingBackup

	var body: some View {
		VStack(alignment: .leading, spacing: 0) {
			VStack(alignment: .leading, spacing: 4) {
				Text("Back Up Changes")
					.font(.headline)
				Text("To \(pending.remote)")
					.foregroundStyle(.secondary)
					.truncationMode(.middle)
					.lineLimit(1)
			}
			.padding()
			List(pending.changes, id: \.path) { change in
				HStack(spacing: 8) {
					marker(change.kind)
					Text(change.path)
						.truncationMode(.middle)
						.lineLimit(1)
						.help(change.path)
				}
			}
			.overlay {
				if pending.changes.isEmpty {
					ContentUnavailableView("No Changes", systemImage: "checkmark.circle", description: Text("Nothing changed since the last backup. Back Up pushes the commits already made."))
				}
			}
			Divider()
			HStack {
				Text("\(pending.changes.count) change\(pending.changes.count == 1 ? "" : "s")")
					.foregroundStyle(.secondary)
				Spacer()
				Button("Cancel", role: .cancel) {
					dismiss()
				}
				.keyboardShortcut(.cancelAction)
				Button("Back Up") {
					model.finishBackup()
				}
				.keyboardShortcut(.defaultAction)
			}
			.padding()
		}
		.frame(width: 520, height: 440)
	}

	private func marker(_ kind: BackupChange.Kind) -> some View {
		switch kind {
		case .added: Marker(text: "Added", color: .green)
		case .modified: Marker(text: "Modified", color: .orange)
		case .deleted: Marker(text: "Deleted", color: .red)
		}
	}
}
