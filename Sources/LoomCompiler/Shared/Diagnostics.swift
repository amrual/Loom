import Foundation
import LoomCore

public struct CompileError: Error, CustomStringConvertible {
    public let message: String
    public let line, column: Int
    public var file: String? = nil
    public var strict = false
    public var fix: LoomSourceFix? = nil
    public var description: String { "\(line):\(column): \(message)" }
    public var failure: LoomCompilationFailure { LoomCompilationFailure(message: message, line: line, column: column, file: file, fix: fix) }
}
