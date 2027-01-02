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
        let trust: UInt8
    }

    package struct ResolvedEnvironment {
        package let profile: LoomHostProfile
        package let libraries: [LoomLibrary]
        package let trust: LoomTrust
        package let root: URL?
    }

    public struct CommandOutcome {
        public let ok: Bool
        public let message: String
        public let payload: [String: Any]
        package let exitCode: Int32
        package let isStderr: Bool

        package init(ok: Bool = true, message: String, payload: [String: Any], exitCode: Int32? = nil, isStderr: Bool = false) {
            self.ok = ok
            self.message = message
            self.payload = payload
            self.exitCode = exitCode ?? (ok ? 0 : 1)
            self.isStderr = isStderr
        }
    }

    public static func option(_ name: String, in args: [String]) -> String? {
        args.firstIndex(of: name).flatMap { $0 + 1 < args.count ? args[$0 + 1] : nil }
    }

    public static func options(_ name: String, in args: [String]) -> [String] {
        args.indices.compactMap { args[$0] == name && $0 + 1 < args.count ? args[$0 + 1] : nil }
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
        command: String
    ) throws -> ParsedArguments {
        let fields: [String: Any] = ["command": subcommand, "program": command, "arguments": arguments]
        return try JSONDecoder().decode(ParsedArguments.self, from: LoomToolRequest.run("arguments", fields))
    }

    package static func resolveEnvironment(
        _ parsed: ParsedArguments,
        host: LoomHostProfile,
        currentDirectory: URL
    ) throws -> ResolvedEnvironment {
        guard let trust = LoomTrust(rawValue: parsed.trust) else {
            throw LoomToolError("Invalid trust level")
        }
        let (profile, libraries) = try loadProfile(host, directory: parsed.values["--profile"], prelude: parsed.values["--prelude"], manifests: parsed.libraries, in: currentDirectory)
        let root = parsed.values["--repo"].map { resolvePath($0, relativeTo: currentDirectory).standardizedFile }
            ?? profile.tooling.repositoryRoot(from: currentDirectory)
        return ResolvedEnvironment(profile: profile, libraries: libraries, trust: trust, root: root)
    }

    package static func jsonString(_ object: Any) -> String {
        let data = (try? JSONSerialization.data(withJSONObject: object, options: [.sortedKeys])) ?? Data()
        return String(decoding: data, as: UTF8.self)
    }

    package static func format(_ outcome: CommandOutcome, wantsJSON: Bool) -> Result {
        if wantsJSON {
            return Result(exitCode: outcome.exitCode, stdout: jsonString(outcome.payload.merging(["ok": outcome.ok]) { _, ok in ok }) + "\n")
        }
        let text = outcome.message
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
