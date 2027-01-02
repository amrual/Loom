import Foundation
import LoomCompiler
import LoomCore
@_spi(LoomTools) import LoomUI

extension LoomCompilation {
    private static let editorPreludeCache = LoomCompiler.PreludeCache()

    static func inProcess(_ source: String, prelude: String?, libraries: LoomLibraries?, trust: LoomTrust, modules: LoomModuleResolver?, sourceID: String?, shaderError: (Document) -> (message: String, line: Int, column: Int)?) throws -> (document: Document, sourceMap: [Int32: Range<Int>]) {
        do {
            var warnings: [Failure] = []
            let (document, map) = try LoomCompiler.compileWithSourceMap(source, prelude: prelude, preludeCache: editorPreludeCache, libraries: libraries, trust: trust, modules: modules, sourceID: sourceID, performanceChecks: requestsPerformanceChecks, warnings: { warnings.append($0.failure) })
            lastWarnings = warnings
            if trust == .app, let e = shaderError(document) { throw Failure(message: e.message, line: e.line, column: e.column) }
            return (document, map)
        } catch let e as CompileError {
            if let file = e.file, file != sourceID {
                throw Failure(message: "\(file):\(e)")
            }
            throw Failure(message: e.message, line: e.line, column: e.column)
        }
    }

    static func useCompiler(shaderError: @escaping (Document) -> (message: String, line: Int, column: Int)?) {
        compile = { try inProcess($0, prelude: $1, libraries: $2, trust: $3, modules: nil, sourceID: nil, shaderError: shaderError) }
        compileWithModules = { try inProcess($0, prelude: $1 ?? "", libraries: $2, trust: $3, modules: $4, sourceID: $5, shaderError: shaderError) }
    }
}
