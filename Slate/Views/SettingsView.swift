import SwiftUI

struct SettingsView: View {
	var body: some View {
		Form {
			BackupSettings()
		}
		.formStyle(.grouped)
		.frame(width: 520)
		.fixedSize(horizontal: false, vertical: true)
	}
}

/// BackupSettings connects the suites folder to a repository when it has none, and backs it up to the repository it has.
struct BackupSettings: View {
	private enum Remote {
		case loading
		case notConnected
		case connected(String)
	}

	@Environment(AppModel.self) private var model
	@State private var remote = Remote.loading
	@State private var input = ""
	@State private var connecting = false
	@State private var failure: String?

	private var repository: Repository? {
		Repository(input, overSSH: true)
	}

	var body: some View {
		@Bindable var model = model
		Section {
			switch remote {
			case .loading:
				ProgressView()
					.controlSize(.small)
					.frame(maxWidth: .infinity)
			case .connected(let remote):
				LabeledContent("Repository") {
					Text(remote)
						.textSelection(.enabled)
						.truncationMode(.middle)
						.lineLimit(1)
				}
				LabeledContent("Back Up") {
					HStack {
						if model.backingUp {
							ProgressView()
								.controlSize(.small)
						}
						Button("Back Up Now...") {
							model.startBackup()
						}
						.disabled(model.backingUp)
					}
				}
			case .notConnected:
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
					Spacer()
					if connecting {
						ProgressView()
							.controlSize(.small)
					}
					Button("Connect and Back Up", action: connect)
						.disabled(repository == nil || connecting)
				}
			}
		} header: {
			Text("Backup")
		} footer: {
			Text("Slate commits \(model.paths.suites.path) with git and pushes it to the repository over SSH, using your SSH keys. Connect an empty private repository.")
				.font(.caption)
				.foregroundStyle(.secondary)
				.fixedSize(horizontal: false, vertical: true)
		}
		.task {
			await loadRemote()
		}
		.sheet(isPresented: $model.pendingBackup.isPresent()) {
			if let pending = model.pendingBackup {
				BackupReviewSheet(pending: pending)
			}
		}
		.noticeAlert($model.backupNotice)
	}

	private func loadRemote() async {
		remote = await model.backupRemote().map(Remote.connected) ?? .notConnected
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
				await loadRemote()
				connecting = false
				model.startBackup()
			} catch {
				connecting = false
				failure = error.message
			}
		}
	}
}
