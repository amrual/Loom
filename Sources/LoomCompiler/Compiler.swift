import Foundation
import LoomCore

public enum LoomCompiler {
    public static func compile(_ source: String, prelude: String? = nil, libraries: LoomLibraries? = nil, trust: LoomTrust = .app, resources: ((String) -> String?)? = nil, modules: LoomModuleResolver? = nil, sourceID: String? = nil, theme: LoomThemeVocabulary? = nil, performanceChecks: Bool = false, prune: Bool = false, warnings: ((CompileError) -> Void)? = nil) throws -> Document {
        try compileDocument(source, prelude: prelude, libraries: libraries, trust: trust,
                            resources: resources, modules: modules, sourceID: sourceID, theme: theme, performanceChecks: performanceChecks, warnings: warnings, includesSourceMap: false, prune: prune).document
    }

    public struct PreparedPrelude {
        let text: String
    }

    public static func compile(_ source: String, prelude: PreparedPrelude, libraries: LoomLibraries? = nil, trust: LoomTrust = .app, resources: ((String) -> String?)? = nil, modules: LoomModuleResolver? = nil, sourceID: String? = nil, theme: LoomThemeVocabulary? = nil, performanceChecks: Bool = false, warnings: ((CompileError) -> Void)? = nil) throws -> Document {
        try compileDocument(source, prelude: prelude.text, libraries: libraries, trust: trust, resources: resources, modules: modules, sourceID: sourceID, theme: theme, performanceChecks: performanceChecks, warnings: warnings, includesSourceMap: false).document
    }

    public static func compileWithSourceMap(_ source: String, prelude: String? = nil, libraries: LoomLibraries? = nil, trust: LoomTrust = .app, resources: ((String) -> String?)? = nil, modules: LoomModuleResolver? = nil, sourceID: String? = nil, performanceChecks: Bool = false, warnings: ((CompileError) -> Void)? = nil) throws -> (document: Document, sourceMap: [Int32: Range<Int>]) {
        try compileDocument(source, prelude: prelude, libraries: libraries, trust: trust,
                            resources: resources, modules: modules, sourceID: sourceID, performanceChecks: performanceChecks, warnings: warnings, includesSourceMap: true)
    }

    package static func compileForBuild(_ source: String, prelude: PreparedPrelude?, libraries: LoomLibraries?, resources: ((String) -> String?)?, modules: LoomModuleResolver?, sourceID: String, theme: LoomThemeVocabulary? = nil, warnings: ((CompileError) -> Void)? = nil) throws -> Document {
        try compileDocument(source, prelude: prelude?.text, libraries: libraries, trust: .app, resources: resources, modules: modules, sourceID: sourceID, theme: theme, warnings: warnings, includesSourceMap: false, prune: true).document
    }
}
