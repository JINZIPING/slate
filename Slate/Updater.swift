import Combine
import Sparkle
import SwiftUI

/// Updater checks the appcast of the GitHub releases for a newer Slate, daily and on demand, and installs it in place.
@MainActor
final class Updater: ObservableObject {
	/// The updater stays off while the app hosts the tests, so a test run makes no update check.
	private let controller = SPUStandardUpdaterController(
		startingUpdater: ProcessInfo.processInfo.environment["XCTestConfigurationFilePath"] == nil,
		updaterDelegate: nil,
		userDriverDelegate: nil
	)
	@Published private(set) var canCheckForUpdates = false

	init() {
		controller.updater.publisher(for: \.canCheckForUpdates).assign(to: &$canCheckForUpdates)
	}

	func checkForUpdates() {
		controller.checkForUpdates(nil)
	}
}

struct UpdateCommands: Commands {
	@ObservedObject var updater: Updater

	var body: some Commands {
		CommandGroup(after: .appInfo) {
			Button("Check for Updates…") {
				updater.checkForUpdates()
			}
			.disabled(!updater.canCheckForUpdates)
		}
	}
}
