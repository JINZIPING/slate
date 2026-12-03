import Foundation

/// Repository is a git repository given by the user: its URL, and the folder name a clone of it gets.
struct Repository: Equatable, Sendable {
	let url: String
	let name: String

	/// init reads `owner/repo` as a GitHub repository and any other text as a clone URL, and fails when no usable folder name ends it. With `overSSH`, the GitHub address is an SSH one and a URL that is not SSH fails.
	init?(_ input: String, overSSH: Bool = false) {
		let text = input.trimmingCharacters(in: .whitespacesAndNewlines)
		let parts = text.split(separator: "/", omittingEmptySubsequences: false)
		let shorthand = parts.count == 2 && !text.contains(":") && parts.allSatisfy { !$0.isEmpty }
		let ssh = text.hasPrefix("ssh://") || (!text.contains("://") && text.contains(":"))
		let last = text.split(whereSeparator: { $0 == "/" || $0 == ":" }).last.map(String.init) ?? ""
		guard let name = StoreScanner.usableName(last.hasSuffix(".git") ? String(last.dropLast(4)) : last), !overSSH || shorthand || ssh else {
			return nil
		}
		if shorthand {
			self.url = overSSH ? "git@github.com:\(text).git" : "https://github.com/\(text).git"
		} else {
			self.url = text
		}
		self.name = name
	}
}

struct GitFailure: Error, Equatable {
	let message: String
}

enum Git {
	/// clone runs `git clone` with the user's git and credentials.
	static func clone(_ repository: Repository, into folder: URL) async throws(GitFailure) {
		try await run(["clone", "--", repository.url, folder.path])
	}

	/// run runs git with the user's credentials and returns what it printed, untrimmed. Git may not prompt, so a remote that needs a password fails instead of waiting.
	@discardableResult
	static func run(_ arguments: [String]) async throws(GitFailure) -> String {
		let outcome = try await launch(arguments)
		if outcome.status != 0 {
			throw GitFailure(message: outcome.errors)
		}
		return outcome.output
	}

	/// succeeds runs git and returns whether it exited with status 0 or 1, for commands that answer a question with their status.
	static func succeeds(_ arguments: [String]) async throws(GitFailure) -> Bool {
		let outcome = try await launch(arguments)
		if outcome.status > 1 {
			throw GitFailure(message: outcome.errors)
		}
		return outcome.status == 0
	}

	/// launch returns git's exit status, its output as printed, and its errors trimmed.
	private static func launch(_ arguments: [String]) async throws(GitFailure) -> (status: Int32, output: String, errors: String) {
		let result = await withCheckedContinuation { continuation in
			DispatchQueue.global().async {
				continuation.resume(returning: Result { try runBlocking(arguments) })
			}
		}
		switch result {
		case .failure(let error):
			throw GitFailure(message: error.localizedDescription)
		case .success(let (status, output, errors)):
			return (
				status,
				String(decoding: output, as: UTF8.self),
				String(decoding: errors, as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines)
			)
		}
	}

	/// runBlocking reads the errors on another thread while it reads the output, so git never stalls on a full pipe.
	private static func runBlocking(_ arguments: [String]) throws -> (Int32, Data, Data) {
		let process = Process()
		process.executableURL = URL(fileURLWithPath: "/usr/bin/git")
		process.arguments = arguments
		var environment = ProcessInfo.processInfo.environment
		environment["GIT_TERMINAL_PROMPT"] = "0"
		process.environment = environment
		let output = Pipe()
		let errors = Pipe()
		process.standardOutput = output
		process.standardError = errors
		process.standardInput = FileHandle.nullDevice
		try process.run()

		let errorHandle = errors.fileHandleForReading
		let errorData = DataBox()
		let reading = DispatchGroup()
		DispatchQueue.global().async(group: reading) {
			errorData.data = errorHandle.readDataToEndOfFile()
		}
		let outputData = output.fileHandleForReading.readDataToEndOfFile()
		reading.wait()
		process.waitUntilExit()
		return (process.terminationStatus, outputData, errorData.data)
	}
}

private final class DataBox: @unchecked Sendable {
	var data = Data()
}
