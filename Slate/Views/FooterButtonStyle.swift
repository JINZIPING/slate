import SwiftUI

/// FooterButtonStyle is the borderless style of the buttons below a list, such as New Group and New Slate: secondary gray, with a light highlight while the pointer is over them.
struct FooterButtonStyle: ButtonStyle {
	/// labelInset is how far the label sits inside the highlight; text beside these buttons is inset as much to line up with their labels.
	static let labelInset: CGFloat = 6

	func makeBody(configuration: Configuration) -> some View {
		FooterButton(configuration: configuration)
	}

	private struct FooterButton: View {
		let configuration: ButtonStyleConfiguration
		@Environment(\.isEnabled) private var isEnabled
		@State private var hovering = false

		var body: some View {
			configuration.label
				.foregroundStyle(!isEnabled ? AnyShapeStyle(.tertiary) : hovering ? AnyShapeStyle(.primary) : AnyShapeStyle(.secondary))
				.padding(.horizontal, FooterButtonStyle.labelInset)
				.padding(.vertical, 3)
				.background {
					RoundedRectangle(cornerRadius: 5)
						.fill(.primary.opacity(configuration.isPressed ? 0.14 : hovering && isEnabled ? 0.07 : 0))
				}
				.contentShape(RoundedRectangle(cornerRadius: 5))
				.onHover { hovering = $0 }
				.animation(.easeOut(duration: 0.12), value: hovering)
		}
	}
}

extension ButtonStyle where Self == FooterButtonStyle {
	static var footer: FooterButtonStyle { FooterButtonStyle() }
}
