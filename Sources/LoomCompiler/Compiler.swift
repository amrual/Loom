import Foundation
import LoomCore

public enum LoomCompiler {
    public static func compile(_ source: String, prelude: String? = nil, preludeCache: PreludeCache? = nil, libraries: LoomLibraries? = nil, trust: LoomTrust = .app, resources: ((String) -> String?)? = nil, modules: LoomModuleResolver? = nil, sourceID: String? = nil, theme: LoomThemeVocabulary? = nil, performanceChecks: Bool = false, prune: Bool = false, warnings: ((CompileError) -> Void)? = nil) throws -> Document {
        try compileDocument(source, preparePrelude: { try prelude.map { try preludeCache?.prepare($0) ?? PreparedPrelude($0) } }, libraries: libraries, trust: trust,
                            resources: resources, modules: modules, sourceID: sourceID, theme: theme, performanceChecks: performanceChecks, warnings: warnings, includesSourceMap: false, prune: prune).document
    }

    public struct PreparedPrelude {
        let text: String
    }

    static func identicalSource(_ cached: String, _ source: String) -> Bool {
        #if canImport(ObjectiveC)
        return (cached as NSString).isEqual(to: source)
        #else
        return cached.utf8.elementsEqual(source.utf8)
        #endif
    }

    public final class PreludeCache {
        private let lock = NSLock()
        private let capacity: Int
        private var entries: [(source: String, prelude: PreparedPrelude)] = []

        public init(capacity: Int = 1) {
            self.capacity = max(1, capacity)
        }

        fileprivate func prepare(_ source: String) throws -> PreparedPrelude {
            lock.lock()
            defer { lock.unlock() }
            if let index = entries.firstIndex(where: { identicalSource($0.source, source) }) {
                let entry = entries.remove(at: index)
                entries.insert(entry, at: 0)
                return entry.prelude
            }
            let prelude = try PreparedPrelude(source)
            entries.insert((source, prelude), at: 0)
            if entries.count > capacity { entries.removeLast(entries.count - capacity) }
            return prelude
        }
    }

    public static func compile(_ source: String, prelude: PreparedPrelude, libraries: LoomLibraries? = nil, trust: LoomTrust = .app, resources: ((String) -> String?)? = nil, modules: LoomModuleResolver? = nil, sourceID: String? = nil, theme: LoomThemeVocabulary? = nil, performanceChecks: Bool = false, warnings: ((CompileError) -> Void)? = nil) throws -> Document {
        try compileDocument(source, preparePrelude: { prelude }, libraries: libraries, trust: trust, resources: resources, modules: modules, sourceID: sourceID, theme: theme, performanceChecks: performanceChecks, warnings: warnings, includesSourceMap: false).document
    }

    public static func compileWithSourceMap(_ source: String, prelude: String? = nil, preludeCache: PreludeCache? = nil, libraries: LoomLibraries? = nil, trust: LoomTrust = .app, resources: ((String) -> String?)? = nil, modules: LoomModuleResolver? = nil, sourceID: String? = nil, performanceChecks: Bool = false, warnings: ((CompileError) -> Void)? = nil) throws -> (document: Document, sourceMap: [Int32: Range<Int>]) {
        try compileDocument(source, preparePrelude: { try prelude.map { try preludeCache?.prepare($0) ?? PreparedPrelude($0) } }, libraries: libraries, trust: trust,
                            resources: resources, modules: modules, sourceID: sourceID, performanceChecks: performanceChecks, warnings: warnings, includesSourceMap: true)
    }

    package static func compileForBuild(_ source: String, prelude: PreparedPrelude?, libraries: LoomLibraries?, resources: ((String) -> String?)?, modules: LoomModuleResolver?, sourceID: String, theme: LoomThemeVocabulary? = nil, warnings: ((CompileError) -> Void)? = nil) throws -> Document {
        try compileDocument(source, preparePrelude: { prelude }, libraries: libraries, trust: .app, resources: resources, modules: modules, sourceID: sourceID, theme: theme, warnings: warnings, includesSourceMap: false, prune: true).document
    }
}
