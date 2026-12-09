import SwiftUI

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
