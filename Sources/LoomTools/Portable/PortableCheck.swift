import Foundation
import LoomCompiler
@_spi(LoomTools) import LoomCore
@_spi(LoomTools) import LoomUI

public struct LoomCheckIssue: Equatable {
    public let file: String
    public let line: Int?
    public let column: Int?
    public let severity: String
    public let message: String
    public let fix: LoomSourceFix?

    public init(file: String, line: Int? = nil, column: Int? = nil, severity: String, message: String, fix: LoomSourceFix? = nil) {
        self.file = file
        self.line = line
        self.column = column
        self.severity = severity
        self.message = message
        self.fix = fix
    }

    public init(_ failure: LoomCompilationFailure, file: String, severity: String) {
        self.init(file: failure.file ?? file, line: failure.line, column: failure.column, severity: severity,
                  message: failure.message.split(whereSeparator: \.isNewline).joined(separator: " "), fix: failure.fix)
    }

    public var isError: Bool { severity == "error" }

    public var dictionary: [String: Any] {
        var dict: [String: Any] = ["file": file, "severity": severity, "message": message]
        if let line { dict["line"] = line }
        if let column { dict["column"] = column }
        if fix != nil { dict["repairable"] = true }
        return dict
    }
}

public enum LoomCheckFix {
    public static func repair(_ source: String, file: String, compile: (String) throws -> Void) -> (text: String, report: [LoomCheckIssue], repaired: [LoomCheckIssue]) {
        struct Candidate: Decodable { let text: String; let applied: [Int] }
        var text = source, report = findings(source, file: file, compile: compile), repaired: [LoomCheckIssue] = []
        for _ in 0..<20 {
            let issues: [[String: Any]] = report.map { ["error": $0.isError, "edits": $0.fix?.edits.map { [$0.offset, $0.old, $0.new] as [Any] } ?? []] }
            guard let data = try? LoomToolRequest.run("repair", ["source": text, "issues": issues]),
                  let candidates = try? JSONDecoder().decode([Candidate].self, from: data) else { break }
            var advanced = false
            for candidate in candidates {
                let checked = findings(candidate.text, file: file, compile: compile)
                guard checked.count < report.count, !checked.contains(where: \.isError) else { continue }
                repaired += candidate.applied.map { report[$0] }
                (text, report, advanced) = (candidate.text, checked, true)
                break
            }
            guard advanced else { break }
        }
        return (text, report, repaired)
    }

    public static func findings(_ source: String, file: String, compile: (String) throws -> Void) -> [LoomCheckIssue] {
        do {
            return try LoomCompilation.capturingWarnings { try compile(source) }.1.map { LoomCheckIssue($0, file: file, severity: "warning") }
        } catch {
            return [LoomCheckIssue(error as? LoomCompilation.Failure ?? LoomCompilation.Failure(message: "\(error)"), file: file, severity: "error")]
        }
    }
}

public enum LoomPortableCheck {
    public static func repositoryScreens(root: URL) -> [String: URL] {
        guard let data = try? LoomToolRequest.run("screens", ["root": root.path]),
              let paths = try? JSONDecoder().decode([String: String].self, from: data) else { return [:] }
        return paths.mapValues { URL(fileURLWithPath: $0) }
    }

    public static func resolveScreen(_ value: String, root: URL?, currentDirectory: URL) throws -> URL {
        let path = URL(fileURLWithPath: value, relativeTo: currentDirectory).standardizedFile
        if FileManager.default.fileExists(atPath: path.path) { return path }
        if let root, let file = repositoryScreens(root: root)[value] { return file }
        throw LoomToolError("screen or path not found: \(value)")
    }

    public static func fixtureRegistry(for screen: URL, base: LoomLibraries) throws -> LoomLibraries {
        let manifest = screen.deletingPathExtension().appendingPathExtension("libraries.json")
        guard FileManager.default.fileExists(atPath: manifest.path) else { return base }
        let library = try LoomLibraryManifest.load(manifest)
        guard base.libraries[library.name] == nil else { return base }
        let local = LoomLibraries().merged(with: base)
        local.declare(library)
        return local
    }

    public static func loadStrings(_ url: URL) -> [String: String] {
        (NSDictionary(contentsOf: url) as? [String: String]) ?? [:]
    }

    public static func buildRegistry(profile: LoomHostProfile, libraries: [LoomLibrary]) -> LoomLibraries {
        let built = profile.libraries()
        for library in libraries where built.libraries[library.name] == nil {
            built.declare(library)
        }
        return built
    }

    public static func compileScreen(
        _ file: URL,
        source: String? = nil,
        prelude: LoomCompiler.PreparedPrelude,
        registry: LoomLibraries,
        trust: LoomTrust = .app,
        theme: LoomThemeVocabulary? = nil,
        performanceChecks: Bool = true,
        localizationReferences: (([(key: String, line: Int)]) -> Void)? = nil,
        warnings: ((CompileError) -> Void)? = nil
    ) throws -> Document {
        let text = try source ?? String(contentsOf: file, encoding: .utf8)
        let folder = file.deletingLastPathComponent()
        let resolvedFolder = folder.resolvedFile
        let document = try LoomCompiler.compile(
            text,
            prelude: prelude,
            libraries: registry,
            trust: trust,
            resources: LoomSVG.fileResolver(base: folder),
            modules: LoomModules.fileResolver(root: LoomScreenBuild.moduleRoot(from: resolvedFolder)),
            sourceID: resolvedFolder.appendingPathComponent(file.lastPathComponent).path,
            theme: theme,
            performanceChecks: performanceChecks,
            warnings: warnings,
            localizationReferences: localizationReferences
        )
        document.symbols?.assignRootFile(file.lastPathComponent, directories: [folder.path, resolvedFolder.path])
        return document
    }
}
