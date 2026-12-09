import SwiftUI

extension View {
	/// listFooter pins a bar below a list, on the bar material, so rows scrolling under it stay hidden.
	func listFooter<Content: View>(@ViewBuilder _ content: () -> Content) -> some View {
		safeAreaInset(edge: .bottom, spacing: 0) {
			VStack(alignment: .leading, spacing: 6) {
				content()
			}
			.frame(maxWidth: .infinity, alignment: .leading)
			.padding(.horizontal, 10 - FooterButtonStyle.labelInset)
			.padding(.vertical, 7)
			.background(.bar)
		}
	}
}
