import SwiftUI

struct ContentView: View {
	@Environment(AppModel.self) private var model
	@State private var storeSelection = Set<String>()
	@State private var slateSelection = Set<String>()

	var body: some View {
		NavigationSplitView {
			SidebarView()
				.navigationSplitViewColumnWidth(min: 180, ideal: 210, max: 300)
		} content: {
			content
				.navigationSplitViewColumnWidth(min: 220, ideal: 270, max: 480)
		} detail: {
			detail
				.navigationSplitViewColumnWidth(min: 460, ideal: 720)
		}
		.onChange(of: model.selection) {
			slateSelection = []
		}
		.toolbar {
			ToolbarItem(placement: .primaryAction) {
				Button("Refresh", systemImage: "arrow.clockwise") {
					model.reload()
				}
				.help("Refresh")
			}
			ToolbarItem(placement: .primaryAction) {
				Button("Back Up", systemImage: "icloud.and.arrow.up") {
					model.startBackup()
				}
				.help("Back Up Skills Suites")
				.disabled(model.backingUp)
			}
		}
		.onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
			model.reload()
		}
		.alert(
			model.notice?.title ?? "",
			isPresented: presence(\.notice),
			presenting: model.notice
		) { _ in
			Button("OK") {}
		} message: { notice in
			Text(notice.message)
		}
		.alert(
			"Skills already in the store",
			isPresented: presence(\.pendingImport),
			presenting: model.pendingImport
		) { pending in
			Button("Replace", role: .destructive) {
				model.finishImport(pending, choice: .replace)
			}
			Button("Skip") {
				model.finishImport(pending, choice: .skip)
			}
			Button("Cancel", role: .cancel) {
				model.cancelImport()
			}
		} message: { pending in
			Text(importWarning(pending.plan))
		}
		.alert(
			"The project already has skills",
			isPresented: presence(\.pendingExport),
			presenting: model.pendingExport
		) { pending in
			Button("Overwrite", role: .destructive) {
				model.finishExport(pending.plan, choice: .overwrite, slateName: pending.slateName)
			}
			if pending.plan.appendBlockers.isEmpty {
				Button("Append") {
					model.finishExport(pending.plan, choice: .append, slateName: pending.slateName)
				}
			}
			Button("Cancel", role: .cancel) {}
		} message: { pending in
			Text(exportWarning(pending.plan))
		}
		.sheet(isPresented: Binding(get: { model.importing }, set: { model.importing = $0 })) {
			ImportSheet()
		}
		.sheet(isPresented: Binding(get: { model.settingUpBackup }, set: { model.settingUpBackup = $0 })) {
			BackupSheet()
		}
		.sheet(isPresented: Binding(get: { model.pendingBackup != nil }, set: { if !$0 { model.pendingBackup = nil } })) {
			if let pending = model.pendingBackup {
				BackupReviewSheet(pending: pending)
			}
		}
		.frame(minWidth: 940, minHeight: 560)
	}

	@ViewBuilder
	private var content: some View {
		switch model.selection {
		case .slate(let key):
			if let slate = model.slate(withKey: key) {
				SlateView(slate: slate, selection: $slateSelection)
			} else {
				ContentUnavailableView("No Slate Selected", systemImage: "square.stack.3d.up")
			}
		case .store, nil:
			StoreView(selection: $storeSelection)
		}
	}

	@ViewBuilder
	private var detail: some View {
		if let skill = selectedSkill {
			SkillDetailView(skill: skill)
				.id(skill.id)
		} else {
			ContentUnavailableView("No Skill Selected", systemImage: "doc.text")
		}
	}

	private var selectedSkill: Skill? {
		switch model.selection {
		case .slate:
			guard slateSelection.count == 1, let entry = slateSelection.first else {
				return nil
			}
			return model.skill(at: entry)
		case .store, nil:
			guard storeSelection.count == 1, let id = storeSelection.first else {
				return nil
			}
			return model.skills.first { $0.id == id }
		}
	}

	private func presence<Value>(_ keyPath: ReferenceWritableKeyPath<AppModel, Value?>) -> Binding<Bool> {
		Binding(
			get: { model[keyPath: keyPath] != nil },
			set: { if !$0 { model[keyPath: keyPath] = nil } }
		)
	}

	private func importWarning(_ plan: ImportPlan) -> String {
		"""
		Already in the store: \(plan.conflictingNames.joined(separator: ", ")).

		Replace permanently deletes those folders in the store, files inside included. Skip leaves them and imports the rest.
		"""
	}

	private func exportWarning(_ plan: ExportPlan) -> String {
		let prefix = plan.project.path + "/"
		let directories = plan.existingTargets.map { $0.path.replacingOccurrences(of: prefix, with: "") }.joined(separator: ", ")
		let names = plan.skills.compactMap(\.declaredName).joined(separator: ", ")
		var lines = [
			"\(plan.project.path) already has \(directories).",
			"Overwrite deletes every existing entry in both directories, files inside those entries included.",
			"Append replaces every existing entry named \(names), and keeps the rest.",
		]
		if plan.mode == .copy, plan.existingTargets.contains(plan.claude) {
			lines.append(plan.appendBlockers.isEmpty
				? ".claude/skills becomes a link to .agents/skills; Append moves the entries it keeps there into .agents/skills."
				: "Append is unavailable: .claude/skills and .agents/skills both have \(plan.appendBlockers.joined(separator: ", ")), and .claude/skills becomes a link to .agents/skills.")
		}
		return lines.joined(separator: "\n\n")
	}
}
