import SwiftUI

extension Binding {
	/// isPresent is true while the optional holds a value; setting it to false clears the value, as dismissing an alert or sheet does.
	func isPresent<Wrapped>() -> Binding<Bool> where Value == Wrapped? {
		Binding<Bool>(
			get: { wrappedValue != nil },
			set: { if !$0 { wrappedValue = nil } }
		)
	}
}

extension View {
	/// noticeAlert shows the notice while there is one, with an OK button that dismisses it.
	func noticeAlert(_ notice: Binding<Notice?>) -> some View {
		alert(
			notice.wrappedValue?.title ?? "",
			isPresented: notice.isPresent(),
			presenting: notice.wrappedValue
		) { _ in
			Button("OK") {}
		} message: { notice in
			Text(notice.message)
		}
	}
}
