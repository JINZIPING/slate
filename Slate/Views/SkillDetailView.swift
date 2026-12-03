import MarkdownUI
import SwiftUI

struct SkillDetailView: View {
	let skill: Skill
	@State private var tree: [FileNode] = []
	@State private var selectedFile: String?

	var body: some View {
		HSplitView {
			List(tree, children: \.children, selection: $selectedFile) { node in
				Label(node.name, systemImage: node.children == nil ? "doc" : "folder")
			}
			.frame(minWidth: 130, idealWidth: 160, maxWidth: 220)
			FileContentView(path: selectedFile)
				.frame(minWidth: 300, maxWidth: .infinity, maxHeight: .infinity)
		}
		.task {
			tree = StoreScanner.fileTree(of: skill.path)
			selectedFile = skill.path.appendingPathComponent(StoreScanner.skillFileName).path
		}
	}
}

struct FileContentView: View {
	let path: String?
	@State private var content: Content = .none
	@State private var showsText = false

	private enum Content: Equatable {
		case none
		case text(String)
		case binary
	}

	private var isMarkdown: Bool {
		guard let path else {
			return false
		}
		return ["md", "markdown"].contains((path as NSString).pathExtension.lowercased())
	}

	var body: some View {
		Group {
			switch content {
			case .none:
				ContentUnavailableView("No File Selected", systemImage: "doc")
			case .binary:
				ContentUnavailableView("Not a text file", systemImage: "doc.questionmark")
			case .text(let text):
				if isMarkdown {
					markdown(text)
				} else {
					plainText(text)
				}
			}
		}
		.task(id: path) {
			content = load()
		}
	}

	private func markdown(_ text: String) -> some View {
		VStack(spacing: 0) {
			Picker("View", selection: $showsText) {
				Text("Rendered").tag(false)
				Text("Text").tag(true)
			}
			.pickerStyle(.segmented)
			.labelsHidden()
			.fixedSize()
			.padding(8)
			Divider()
			if showsText {
				plainText(text)
			} else {
				ScrollView {
					Markdown(StoreScanner.markdownBody(of: text))
						.markdownTheme(.gitHub.text {
							ForegroundColor(.primary)
							FontSize(14)
						})
						.textSelection(.enabled)
						.frame(maxWidth: .infinity, alignment: .leading)
						.padding()
				}
			}
		}
	}

	private func plainText(_ text: String) -> some View {
		ScrollView([.vertical, .horizontal]) {
			Text(text)
				.font(.system(.body, design: .monospaced))
				.textSelection(.enabled)
				.frame(maxWidth: .infinity, alignment: .topLeading)
				.padding()
		}
	}

	private func load() -> Content {
		guard let path, !FilePaths.isDirectory(URL(fileURLWithPath: path)) else {
			return .none
		}
		guard let data = FileManager.default.contents(atPath: path) else {
			return .binary
		}
		guard let text = String(data: data, encoding: .utf8) else {
			return .binary
		}
		return .text(text)
	}
}
