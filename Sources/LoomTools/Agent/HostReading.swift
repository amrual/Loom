import Foundation
import LoomCompiler
import LoomCore
import LoomUI

extension LoomDirectoryHost {
    public var context: LoomUIContext { makeContext() }
    public var libraries: LoomLibraries { context.libraries }
    public var overrideLibraries: LoomLibraries { resolver.overrideLibraries }
    public var overrideTrust: LoomTrust { resolver.documentTrust }

    public func changeRefusal(id: String) -> String? {
        if let problem = resolver.moduleLock(id) { return problem }
        return resolver.changeRefusal(id: id, bundled: bundledDocument(of: id))
    }

    public func moduleImporters(of id: String) -> [String]? {
        guard let catalog = LoomScreenResolver.sources, catalog.isModule(id) else { return nil }
        return catalog.importers(of: id)
    }

    public func checkModule(id: String, source: String) -> [String: Any] {
        var out: [String: Any] = [:]
        let compiled = resolver.compileImporters(module: id, source: source)
        guard !compiled.isEmpty else {
            return ["errors": [["line": 0, "column": 0, "message": "no screen imports \(id), so the change can't be checked"]]]
        }
        var checked: [String] = []
        for entry in compiled {
            switch entry.result {
            case let .success(document):
                if let problem = resolver.overrideLibraries.violation(document, trust: resolver.documentTrust) {
                    return ["errors": [["line": 0, "column": 0, "message": "\(entry.screen): \(problem)"]]]
                }
                if let bundled = bundledDocument(of: entry.screen), let problem = LoomScreenResolver.contractViolation(document, against: bundled) {
                    out["contract"] = "\(entry.screen): \(problem)"
                }
                checked.append(entry.screen)
            case let .failure(error as LoomCompilation.Failure):
                return ["errors": [LoomAgentTools.errorEntry(error, message: "\(entry.screen) does not compile with this change: \(error.message)", source: source)]]
            case let .failure(error):
                return ["errors": [["line": 0, "column": 0, "message": "\(entry.screen) does not compile with this change: \(error)"]]]
            }
        }
        out["checked"] = checked
        return out
    }

    public var prelude: String? { resolver.prelude }

    public func screens() -> [(id: String, origin: String)] {
        let overridden = Set(resolver.changedIDs())
        let ids = Set(bundled().keys).union(overridden)
        let refused = resolver.tracksVersions ? "bundled, change waiting to be redone" : "override, not used"
        return ids.sorted().map { id in
            guard overridden.contains(id) else { return (id, bundledOrigin(id)) }
            return (id, resolver.activeOverrideSource(id: id) == nil ? refused : "override")
        }
    }

    public func source(of id: String) -> String? {
        guard LoomScreenResolver.isValidScreenId(id) else { return nil }
        return resolver.activeOverrideSource(id: id) ?? bundledSource(of: id)
    }

    public func bundledSource(of id: String) -> String? {
        guard let url = bundled()[id], url.pathExtension == "loom" else { return nil }
        return try? resolver.baselineText(for: id, bundledURL: url)
    }

    public func bundledDocument(of id: String) -> Document? {
        guard let url = bundled()[id] else { return nil }
        if let active = LoomScreenResolver.versioning?.baselineDocument { return active(id) }
        if let doc = try? Document(data: Data(contentsOf: url.deletingPathExtension().appendingPathExtension("loomb")), limits: .bundled) { return doc }
        let file = url.standardizedFileURL.resolvingSymlinksInPath()
        return (try? String(contentsOf: file, encoding: .utf8)).flatMap { try? LoomCompilation.document($0, prelude: prelude, libraries: libraries, trust: .app, modules: LoomModules.fileResolver(root: file.deletingLastPathComponent()), sourceID: file.path) }
    }

    public func moduleContext(for id: String?, useCurrentSource: Bool) -> (resolver: LoomModuleResolver?, sourceID: String?) {
        let screenID = id.flatMap { LoomScreenResolver.isValidScreenId($0) ? $0 : nil }
        if useCurrentSource, let screenID, resolver.overrideURL(id: screenID)?.pathExtension != "loom", let url = bundled()[screenID] {
            let file = url.standardizedFileURL.resolvingSymlinksInPath()
            return (resolver.baselineModules(for: screenID, bundledURL: file), file.path)
        }
        let sourceID = screenID.map { overrides.standardizedFileURL.resolvingSymlinksInPath().appendingPathComponent($0 + ".loom").path }
        return (resolver.overrideModuleResolver(for: screenID), sourceID)
    }

    public func components() -> String {
        resolver.userComponents()?.source ?? ""
    }

    public func strings(matching query: String, limit: Int) -> [(key: String, value: String)] {
        LoomPortableFind.matchingStrings(query, in: table(), limit: limit)
    }
}
