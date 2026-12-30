import Foundation
import LoomCore

extension LoomSyntax {

    public static func diagnose(_ source: String, prelude: String?, libraries: LoomLibraries? = nil, trust: LoomTrust = .app) -> LoomDiagnostic? {
        do {
            _ = try LoomCompiler.compile(source, prelude: prelude, libraries: libraries, trust: trust)
            return nil
        } catch let e as CompileError {
            return LoomDiagnostic(message: e.message, line: e.line, column: e.column, range: range(source, line: e.line, column: e.column))
        } catch {
            return LoomDiagnostic(message: "\(error)", line: 0, column: 0, range: NSRange(location: 0, length: 0))
        }
    }
}
