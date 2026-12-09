import AppKit
import SwiftUI

extension View {
	/// iconOnlyToolbar keeps the window's toolbar showing icons only and removes the Icon and Text / Icon Only / Text Only menu from its context menu.
	func iconOnlyToolbar() -> some View {
		background(IconOnlyToolbar())
	}
}

/// IconOnlyToolbar reaches the window that hosts it and sets its toolbar, again on every update, since SwiftUI may install the toolbar after the view joins the window.
private struct IconOnlyToolbar: NSViewRepresentable {
	func makeNSView(context: Context) -> WindowView {
		WindowView()
	}

	func updateNSView(_ view: WindowView, context: Context) {
		Task {
			view.applyToToolbar()
		}
	}

	final class WindowView: NSView {
		override func viewDidMoveToWindow() {
			super.viewDidMoveToWindow()
			Task { [weak self] in
				self?.applyToToolbar()
			}
		}

		func applyToToolbar() {
			guard let toolbar = window?.toolbar else {
				return
			}
			if #available(macOS 15.0, *) {
				toolbar.allowsDisplayModeCustomization = false
			}
			toolbar.displayMode = .iconOnly
		}
	}
}
