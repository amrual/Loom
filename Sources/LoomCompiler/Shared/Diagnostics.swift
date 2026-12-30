import Foundation
import LoomCore

public struct CompileError: Error, CustomStringConvertible {
    public let message: String
    public let line, column: Int
    public var file: String? = nil
    public var strict = false
    public var fix: LoomSourceFix? = nil
    package internal(set) var isViewlessModule = false
    public var description: String { "\(line):\(column): \(message)" }
    public var failure: LoomCompilationFailure { LoomCompilationFailure(message: message, line: line, column: column, file: file, fix: fix) }
}

extension LoomSyntax {
    private static let editor = LoomCompletionData(libraries: [])

    public static func range(_ source: String, line: Int, column: Int) -> NSRange {
        diagnosticRanges(source, locations: [(line, column)]).first ?? NSRange(location: 0, length: 0)
    }

    package static func diagnosticRanges(_ source: String, locations: [(line: Int, column: Int)]) -> [NSRange] {
        locations.isEmpty ? [] : editor.ranges(source, locations)
    }
}

public struct ShaderLanguageError: Error, Equatable, CustomStringConvertible {
    public let message: String
    public let line: Int
    public let column: Int

    public var description: String { "\(line):\(column): \(message)" }
}
