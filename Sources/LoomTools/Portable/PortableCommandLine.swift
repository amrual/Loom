#if canImport(Darwin)
import Darwin
#elseif canImport(Glibc)
import Glibc
#elseif canImport(Musl)
import Musl
#elseif canImport(ucrt)
import ucrt
#endif
import Foundation
import LoomCompiler
import LoomCore
import LoomUI

public struct LoomPortableCommandLine {
    public struct Result: Equatable, Decodable {
        public let exitCode: Int32
        public let stdout: String
        public let stderr: String

        public init(exitCode: Int32, stdout: String = "", stderr: String = "") {
            self.exitCode = exitCode
            self.stdout = stdout
            self.stderr = stderr
        }
    }

    package struct ParsedArguments: Decodable {
        package let positionals: [String]
        package let values: [String: String]
        let libraries: [String]
        package let flags: Set<String>
        private let integers: [String: Int], doubleBits: [String: Int64], issues: [String: String]

        package func integer(_ name: String) throws -> Int? {
            if let issue = issues[name] { throw LoomToolError(issue) }
            return integers[name]
        }

        package func number(_ name: String) throws -> Double? {
            if let issue = issues[name] { throw LoomToolError(issue) }
            return doubleBits[name].map { Double(bitPattern: UInt64(bitPattern: $0)) }
        }
    }

    package struct ResolvedEnvironment {
        package let profile: LoomHostProfile
        package let libraries: [LoomLibrary]
        package let trust: LoomTrust
        package let root: URL?

        var theme: LoomThemeVocabulary? { LoomDeveloperTools.themeVocabulary(root: root, profile: profile) }
    }

    public struct CommandOutcome {
        public let ok: Bool
        public let message: String
        public let payload: [String: Any]
        package let exitCode: Int32
        package let plainOutput: String?
        package let isStderr: Bool

        init(report: Data) throws {
            guard var payload = try JSONSerialization.jsonObject(with: report) as? [String: Any],
                  let ok = payload.removeValue(forKey: "ok") as? Bool else { throw LoomToolError("Invalid command report") }
            let text = payload.removeValue(forKey: "message") as? String ?? LoomPortableCommandLine.jsonString(payload["changes"] ?? payload)
            let code = (payload.removeValue(forKey: "exitCode") as? NSNumber)?.int32Value
            self.init(ok: ok, message: text, payload: payload, exitCode: code, isStderr: code == 2)
        }

        package init(ok: Bool = true, message: String, payload: [String: Any], exitCode: Int32? = nil, plainOutput: String? = nil, isStderr: Bool = false) {
            self.ok = ok
            self.message = message
            self.payload = payload
            self.exitCode = exitCode ?? (ok ? 0 : 1)
            self.plainOutput = plainOutput
            self.isStderr = isStderr
        }
    }

    public static func option(_ name: String, in args: [String]) -> String? {
        args.firstIndex(of: name).flatMap { $0 + 1 < args.count ? args[$0 + 1] : nil }
    }

    public static func options(_ name: String, in args: [String]) -> [String] {
        args.indices.compactMap { args[$0] == name && $0 + 1 < args.count ? args[$0 + 1] : nil }
    }

    public static func docsWords(in args: [String]) -> [String] {
        let valueOptions = ["--repo", "--overrides", "--out", "--profile", "--prelude", "--library"]
        return args.indices.dropFirst(2).filter { !args[$0].hasPrefix("--") && !valueOptions.contains(args[$0 - 1]) }.map { args[$0] }
    }

    private static func resolvePath(_ raw: String, relativeTo directory: URL) -> URL {
        URL(fileURLWithPath: raw, relativeTo: directory)
    }

    private static func mergedProfile(base: LoomHostProfile, prelude: String?, declared: [LoomLibrary] = []) -> LoomHostProfile {
        var merged = LoomHostProfile(
            name: base.name,
            prelude: { prelude },
            preludeDocs: { base.preludeDocs },
            docs: base.docs,
            libraries: { LoomPortableCheck.buildRegistry(profile: base, libraries: declared) },
            tooling: base.tooling,
            iconTable: base.iconTable
        )
        merged.isLoaded = base.isLoaded || prelude != nil
        merged.contractNames = base.contractNames
        merged.previewContracts = base.previewContracts
        merged.referencePrelude = base.referencePrelude
        return merged
    }

    public static func applyProfileOptions(args: [String], base: LoomHostProfile, preludeFlags: [String] = ["--host-prelude"], currentDirectory: URL = URL(fileURLWithPath: FileManager.default.currentDirectoryPath, isDirectory: true)) throws -> (profile: LoomHostProfile, usesPrelude: Bool) {
        let directory = option("--profile", in: args), preludeFile = option("--prelude", in: args), manifests = options("--library", in: args)
        let (profile, libraries) = try loadProfile(base, directory: directory, prelude: preludeFile, manifests: manifests, in: currentDirectory)
        return (libraries.isEmpty ? profile : mergedProfile(base: profile, prelude: profile.prelude, declared: libraries),
                directory != nil || preludeFile != nil || !manifests.isEmpty || preludeFlags.contains(where: args.contains))
    }

    private static func loadProfile(_ base: LoomHostProfile, directory: String?, prelude: String?, manifests: [String], in currentDirectory: URL) throws -> (LoomHostProfile, [LoomLibrary]) {
        func load<Value>(_ path: String, _ body: (URL) throws -> Value) throws -> Value {
            do { return try body(resolvePath(path, relativeTo: currentDirectory)) } catch { throw LoomToolError("\(path): \(error)") }
        }
        var profile = try directory.map { try load($0, LoomHostProfileFile.load).with(tooling: base.tooling) } ?? base
        if let prelude {
            guard let text = try? String(contentsOf: resolvePath(prelude, relativeTo: currentDirectory), encoding: .utf8) else { throw LoomToolError("\(prelude): cannot read the prelude") }
            profile = mergedProfile(base: profile, prelude: text)
        }
        return (profile, try manifests.map { try load($0, LoomLibraryManifest.load) })
    }

    public static func exportProfile(to directory: String, profile: LoomHostProfile, currentDirectory: URL = URL(fileURLWithPath: FileManager.default.currentDirectoryPath, isDirectory: true)) -> Result {
        do {
            try LoomHostProfileFile.write(profile, to: resolvePath(directory, relativeTo: currentDirectory))
            return Result(exitCode: 0, stdout: "\(directory): \(profile.name) profile\n")
        } catch {
            return Result(exitCode: 1, stderr: "\(directory): \(error)\n")
        }
    }

    package static func docsOutcome(topic: String?, profile: LoomHostProfile, repositoryRoot: URL?, components: String? = nil, vocabulary: LoomDocs.HostVocabulary = LoomDocs.HostVocabulary(), libraries: LoomLibraries? = nil, extraLibraries: [LoomLibrary] = []) throws -> CommandOutcome {
        let cliText = repositoryRoot.flatMap { root in profile.tooling.cliGuidePaths.lazy.compactMap { try? String(contentsOf: root.appendingPathComponent($0), encoding: .utf8) }.first }
        let topics = LoomDocs.topics(of: profile) + (cliText == nil ? [] : ["cli"])
        guard let topic, !topic.isEmpty else {
            return CommandOutcome(message: topics.joined(separator: "\n"), payload: ["topics": topics], plainOutput: "topics: \(topics.joined(separator: ", "))\n")
        }
        if topic == "cli", let cliText {
            return CommandOutcome(message: cliText, payload: ["topic": topic, "text": cliText])
        }
        let activeLibraries = libraries ?? LoomPortableCheck.buildRegistry(profile: profile, libraries: extraLibraries)
        guard let text = LoomDocs.answer(topic, profile: profile, root: repositoryRoot, prelude: profile.prelude, components: components,
                                         host: vocabulary, libraries: activeLibraries) else {
            throw LoomToolError("nothing named \(topic) in the docs; \"search \(topic)\" finds lines that mention it. Topics: \(topics.joined(separator: ", ")); also a view, modifier or function name, \"<topic> <heading>\" or \"search <words>\"")
        }
        return CommandOutcome(message: text, payload: ["topic": topic, "text": text])
    }

    public static func lookupDocs(topic: String?, profile: LoomHostProfile, repositoryRoot: URL?, components: String? = nil, vocabulary: LoomDocs.HostVocabulary = LoomDocs.HostVocabulary(), libraries: LoomLibraries? = nil, wantsJSON: Bool = false) -> Result {
        do {
            return format(try docsOutcome(topic: topic, profile: profile, repositoryRoot: repositoryRoot, components: components, vocabulary: vocabulary, libraries: libraries), wantsJSON: wantsJSON)
        } catch {
            return failureResult(error, wantsJSON: wantsJSON)
        }
    }

    private static func compileDocument(args: [String], profile: LoomHostProfile, usesPrelude: Bool, currentDirectory: URL = URL(fileURLWithPath: FileManager.default.currentDirectoryPath, isDirectory: true)) -> Result {
        do {
            let request = try LoomToolRequest.environment(usesPrelude ? profile.libraries() : .standard, prelude: usesPrelude ? profile.prelude : nil)
            let data = try LoomToolRequest.run("compile", request.merging(["arguments": Array(args.dropFirst()), "directory": currentDirectory.path]) { _, new in new })
            return try JSONDecoder().decode(Result.self, from: data)
        } catch {
            return Result(exitCode: 1, stderr: "\(error)\n")
        }
    }

    package static func compileOrExport(_ arguments: [String], host: LoomHostProfile = .current, command: String = "loomc", preludeFlags: [String] = ["--host-prelude"], currentDirectory: URL = URL(fileURLWithPath: FileManager.default.currentDirectoryPath, isDirectory: true)) -> Result {
        let wantsJSON = arguments.contains("--json")
        let tail = Array(arguments.dropFirst(2))
        let subcommand = arguments.dropFirst().first ?? ""
        do {
            let launch = try LoomToolRequest.run("launch", ["command": command, "flags": preludeFlags, "arguments": arguments, "directory": currentDirectory.path])
            if let result = try JSONDecoder().decode(Result?.self, from: launch) { return result }
        } catch {
            return failureResult(error, wantsJSON: wantsJSON)
        }
        do {
            let selection = try applyProfileOptions(args: arguments, base: host, preludeFlags: preludeFlags, currentDirectory: currentDirectory)
            if subcommand == "export-profile", let directory = tail.first {
                return exportProfile(to: directory, profile: selection.profile, currentDirectory: currentDirectory)
            }
            let previous = LoomHostProfile.current
            LoomHostProfile.current = selection.profile
            defer { LoomHostProfile.current = previous }
            return compileDocument(args: arguments, profile: selection.profile, usesPrelude: selection.usesPrelude, currentDirectory: currentDirectory)
        } catch {
            return Result(exitCode: 1, stderr: "\(error)\n")
        }
    }

    package static func parseSubcommand(
        _ subcommand: String,
        arguments: [String],
        flags: Set<String> = [],
        command: String
    ) throws -> ParsedArguments {
        let fields: [String: Any] = ["command": subcommand, "program": command, "arguments": arguments, "flags": Array(flags)]
        return try JSONDecoder().decode(ParsedArguments.self, from: LoomToolRequest.run("arguments", fields))
    }

    package static func resolveEnvironment(
        _ parsed: ParsedArguments,
        host: LoomHostProfile,
        currentDirectory: URL
    ) throws -> ResolvedEnvironment {
        guard let raw = try parsed.integer("--trust"), let trust = LoomTrust(rawValue: UInt8(clamping: raw)) else {
            throw LoomToolError("Invalid trust level")
        }
        let (profile, libraries) = try loadProfile(host, directory: parsed.values["--profile"], prelude: parsed.values["--prelude"], manifests: parsed.libraries, in: currentDirectory)
        let root = parsed.values["--repo"].map { resolvePath($0, relativeTo: currentDirectory).standardizedFile }
            ?? profile.tooling.repositoryRoot(from: currentDirectory)
        return ResolvedEnvironment(profile: profile, libraries: libraries, trust: trust, root: root)
    }

    package static let sharedCommands: Set<String> = ["new", "check", "contract-test", "graph", "diff", "find", "ast", "docs"]

    package static func runShared(
        _ subcommand: String,
        arguments: [String],
        host: LoomHostProfile = .current,
        command: String = "loomc",
        preludeFlags: [String] = ["--host-prelude"],
        currentDirectory: URL
    ) throws -> CommandOutcome? {
        guard sharedCommands.contains(subcommand) else { return nil }
        if subcommand == "new" || subcommand == "diff" {
            return try CommandOutcome(report: LoomToolRequest.run(subcommand, ["directory": currentDirectory.path, "arguments": arguments, "program": command]))
        }
        let parsed = try parseSubcommand(subcommand, arguments: arguments, flags: subcommand == "docs" ? Set(preludeFlags) : [], command: command)
        switch subcommand {
        case "check":
            let env = try resolveEnvironment(parsed, host: host, currentDirectory: currentDirectory)
            let path = try parsed.positionals.first.map { try LoomPortableCheck.resolveScreen($0, root: env.root, currentDirectory: currentDirectory) }
            let report = try LoomPortableCheck.check(path: path, root: env.root, currentDirectory: currentDirectory, profile: env.profile, libraries: env.libraries, trust: env.trust, theme: env.theme, fix: parsed.flags.contains("--fix"), dryRun: parsed.flags.contains("--dry-run"))
            return CommandOutcome(ok: report.ok, message: report.message, payload: report.payload)
        case "contract-test":
            let env = try resolveEnvironment(parsed, host: host, currentDirectory: currentDirectory)
            var catalog = try parsed.values["--contracts"].map { try LoomHostProfileFile.loadContracts(resolvePath($0, relativeTo: currentDirectory)) } ?? env.profile.previewContracts
            if let name = parsed.positionals.first {
                guard let contract = catalog[name] else { throw LoomToolError("Unknown component \(name)") }
                catalog = [name: contract]
            }
            let reference = try parsed.values["--reference"].map { try String(contentsOf: resolvePath($0, relativeTo: currentDirectory), encoding: .utf8) } ?? env.profile.referencePrelude?()
            let report = try LoomContractTests.run(catalog, prelude: env.profile.prelude ?? "", reference: reference)
            return CommandOutcome(ok: report["passed"] as? Bool == true, message: jsonString(report), payload: report)
        case "graph":
            let limit = try parsed.integer("--limit") ?? 80
            let offset = try parsed.integer("--offset") ?? 0
            let env = try resolveEnvironment(parsed, host: host, currentDirectory: currentDirectory)
            guard let root = env.root else { throw LoomToolError("A project root is required") }
            let graph = try LoomProjectGraph.graph(parsed.positionals[0], root: root, profile: env.profile, libraries: env.libraries, trust: env.trust, theme: env.theme, limit: limit, offset: offset)
            return CommandOutcome(message: jsonString(graph), payload: graph)
        case "find":
            let env = try resolveEnvironment(parsed, host: host, currentDirectory: currentDirectory)
            guard !parsed.positionals.isEmpty, let root = env.root else { throw LoomToolError("\(command) find requires visible text and a repository") }
            let strings = env.profile.tooling.stringsPath.map { LoomPortableCheck.loadStrings(root.appendingPathComponent($0)) } ?? [:]
            let data = try LoomToolRequest.run("find", ["directory": root.path, "query": parsed.positionals.joined(separator: " "),
                                                        "strings": strings, "sources": env.profile.tooling.hostSourceDirectories])
            return try CommandOutcome(report: data)
        case "ast":
            let env = try resolveEnvironment(parsed, host: host, currentDirectory: currentDirectory)
            let file = try LoomPortableCheck.resolveScreen(parsed.positionals[0], root: env.root, currentDirectory: currentDirectory)
            let edits = try JSONDecoder().decode([[String: String]].self, from: Data(parsed.positionals[1].utf8))
            let output = parsed.values["--output"].map { resolvePath($0, relativeTo: currentDirectory).standardizedFile }
            let edited = try LoomPortableAST.edit(file: file, edits: edits, output: output, profile: env.profile, libraries: env.libraries, trust: env.trust, theme: env.theme)
            return CommandOutcome(message: edited.diff, payload: ["diff": edited.diff, "source": edited.source])
        case "docs":
            let env = try resolveEnvironment(parsed, host: host, currentDirectory: currentDirectory)
            let topic = parsed.positionals.isEmpty ? nil : parsed.positionals.joined(separator: " ")
            return try docsOutcome(topic: topic, profile: env.profile, repositoryRoot: env.root, extraLibraries: env.libraries)
        default:
            return nil
        }
    }

    package static func jsonString(_ object: Any) -> String {
        let data = (try? JSONSerialization.data(withJSONObject: object, options: [.sortedKeys])) ?? Data()
        return String(decoding: data, as: UTF8.self)
    }

    package static func format(_ outcome: CommandOutcome, wantsJSON: Bool) -> Result {
        if wantsJSON {
            return Result(exitCode: outcome.exitCode, stdout: jsonString(outcome.payload.merging(["ok": outcome.ok]) { _, ok in ok }) + "\n")
        }
        let text = outcome.plainOutput ?? outcome.message
        let formatted = text.isEmpty || text.hasSuffix("\n") ? text : text + "\n"
        return outcome.isStderr ? Result(exitCode: outcome.exitCode, stderr: formatted) : Result(exitCode: outcome.exitCode, stdout: formatted)
    }

    private static func failureResult(_ error: Error, wantsJSON: Bool, exitCode: Int32 = 1) -> Result {
        let message = String(describing: error)
        if wantsJSON {
            return Result(exitCode: exitCode, stdout: jsonString(["ok": false, "error": message]) + "\n")
        }
        return Result(exitCode: exitCode, stderr: message + "\n")
    }

    public static func exitWith(_ result: Result) -> Never {
        if !result.stderr.isEmpty {
            FileHandle.standardError.write(Data(result.stderr.utf8))
        }
        if !result.stdout.isEmpty {
            FileHandle.standardOutput.write(Data(result.stdout.utf8))
        }
        exit(result.exitCode)
    }
}
