import SwiftUI

/// BadgedPlusIcon draws a symbol with a circled plus at its upper right, cut out of the symbol the way SF Symbols draws its .badge.plus variants, for symbols that have none.
struct BadgedPlusIcon: View {
	let systemName: String

	var body: some View {
		Image(systemName: systemName)
			.overlay(alignment: .topTrailing) {
				Circle()
					.frame(width: 10, height: 10)
					.offset(x: 3.5, y: -2)
					.blendMode(.destinationOut)
			}
			.compositingGroup()
			.overlay(alignment: .topTrailing) {
				Image(systemName: "plus.circle.fill")
					.font(.system(size: 7.5, weight: .semibold))
					.offset(x: 3.5, y: -2)
			}
	}
}
