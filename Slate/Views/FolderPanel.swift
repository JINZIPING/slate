import AppKit

enum FolderPanel {
	@MainActor
	static func choose(prompt: String, message: String, multiple: Bool) -> [URL] {
		let panel = NSOpenPanel()
		panel.canChooseDirectories = true
		panel.canChooseFiles = false
		panel.allowsMultipleSelection = multiple
		panel.canCreateDirectories = false
		panel.showsHiddenFiles = true
		panel.prompt = prompt
		panel.message = message
		return panel.runModal() == .OK ? panel.urls : []
	}

	@MainActor
	static func chooseImportSources() -> [URL] {
		choose(prompt: "Import", message: "Choose skill folders, or folders that contain skills.", multiple: true)
	}
}
