import SwiftUI

@main
struct SlateApp: App {
	@NSApplicationDelegateAdaptor(AppDelegate.self) private var appDelegate
	@State private var model = AppModel()
	@StateObject private var updater = Updater()

	var body: some Scene {
		Window("Slate", id: "main") {
			ContentView()
				.environment(model)
		}
		.commands {
			SlateCommands()
			UpdateCommands(updater: updater)
		}
		Settings {
			SettingsView()
				.environment(model)
		}
	}
}

struct SlateCommands: Commands {
	@FocusedValue(\.delete) private var delete

	var body: some Commands {
		CommandGroup(after: .pasteboard) {
			Button(delete?.title ?? "Delete") {
				delete?.perform()
			}
			.keyboardShortcut(.delete, modifiers: .command)
			.disabled(delete == nil)
		}
	}
}

struct DeleteAction {
	let title: String
	let perform: () -> Void
}

/// DeleteKey carries what Command-Delete does in the focused list: delete the slate selected in the sidebar, or move the skills selected in the store to the Trash. It is absent while nothing there can be deleted.
struct DeleteKey: FocusedValueKey {
	typealias Value = DeleteAction
}

extension FocusedValues {
	var delete: DeleteKey.Value? {
		get { self[DeleteKey.self] }
		set { self[DeleteKey.self] = newValue }
	}
}

final class AppDelegate: NSObject, NSApplicationDelegate {
	func applicationWillFinishLaunching(_ notification: Notification) {
		// NSInitialToolTipDelay is how long, in milliseconds, AppKit waits before showing a tooltip.
		UserDefaults.standard.register(defaults: ["NSInitialToolTipDelay": 300])
	}

	func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
		true
	}
}
