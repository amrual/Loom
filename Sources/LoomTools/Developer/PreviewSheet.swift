import Foundation
import LoomCore
import LoomCompiler
@_spi(LoomTools) import LoomUI

public struct LoomPreviewSheet {
    public typealias Row = [String: Any]
    public struct Candidate {
        public let source: String
        public let skin: String
        public let scenario: LoomScenario
        public let label: String
        public let scale: CGFloat
    }

    static func candidates(_ variants: [Row], source: String, file: URL?, skins: [String]) throws -> [Candidate] {
        struct Tile: Decodable {
            let row: Int
            let skin, theme, label: String
            let width, height: Double?
            let scale: Double
        }
        guard JSONSerialization.isValidJSONObject(variants) else { throw LoomToolError("Expected a JSON array of preview variants") }
        let scenarios = try file.map { try LoomScenarioFile.load(beside: $0) }
        var request: Row = ["variants": variants, "skins": skins]
        request["scenarios"] = scenarios?.previewSettings
        let data = try LoomToolRequest.run("sheet", request)
        var sources: [Int: String] = [:]
        return try JSONDecoder().decode([Tile].self, from: data).map { tile in
            let item = variants[tile.row]
            if sources[tile.row] == nil, let changes = item["edits"] as? [Row] { sources[tile.row] = try LoomPortableAST.apply(changes, to: source) }
            var scenario = try scenarios?.resolve(item["scenario"] as? String) ?? LoomScenario()
            scenario.width = tile.width
            scenario.height = tile.height
            scenario.theme = tile.theme
            return Candidate(source: sources[tile.row] ?? source, skin: tile.skin, scenario: scenario, label: tile.label, scale: tile.scale)
        }
    }
}

extension LoomAgentTools {
    func previews(_ input: [String: Any]) throws -> [String: Any] {
        let component = input["component"] as? String
        let id = input["screen"] as? String
        guard (component == nil) != (id == nil), let variants = input["variants"] as? [[String: Any]] else {
            throw LoomToolError("Supply variants and one screen or component")
        }
        let source: String
        if let component, let contract = previewContracts[component] { source = try LoomComponentContracts.probe(contract).0 }
        else if let id, host.screens().contains(where: { $0.id == id }), let text = host.source(of: id) { source = text }
        else { throw LoomToolError("Unknown screen or component") }
        let skins = previewSkins?() ?? LoomHostProfile.current.previewSkins.mapValues { load in
            { LoomPreviewSkin(prelude: try load().prelude ?? "") { $0 } }
        }
        let file = id.flatMap(host.screenURL)
        let candidates = try LoomPreviewSheet.candidates(variants, source: source, file: file, skins: Array(skins.keys))
        var loaded = [String: LoomPreviewSkin](), documents = [String: [String: Document]]()
        return try LoomPreviewSheet.render(candidates) { candidate in
            let key = candidate.skin
            if loaded[key] == nil { loaded[key] = try skins[key]?() }
            let document: Document
            if let cached = documents[key]?[candidate.source] { document = cached }
            else {
                document = try self.compile(candidate.source, id: id, useCurrentSource: false, prelude: loaded[key]?.prelude)
                documents[key, default: [:]][candidate.source] = document
            }
            let dark = candidate.scenario.theme == "dark"
            let theme = self.host.themes.first(where: { $0.theme.isDark == dark })?.theme ?? (dark ? .dark : .light)
            let base = LoomUIContext(theme: theme, localize: self.host.context.localize)
            return try LoomDeveloperSession(document, context: loaded[key]?.style(base) ?? base, registry: self.host.overrideLibraries,
                                            scenario: candidate.scenario, diagnostics: nil, recordCalls: false, trust: self.host.overrideTrust)
        }
    }
}

extension LoomDeveloperTools {
    private final class Job {
        let tools: LoomDeveloperTools
        var result: Result<Document, Error>?
        init(_ tools: LoomDeveloperTools) { self.tools = tools }
    }

    func previews(_ file: URL?, component: String?, variants: [[String: Any]], output: URL) throws -> [String: Any] {
        let source: String
        if let file { source = try String(contentsOf: file, encoding: .utf8) }
        else if let component, let contract = profile.previewContracts[component] { source = try LoomComponentContracts.probe(contract).0 }
        else { throw LoomToolError("Unknown contract sample") }
        let candidates = try LoomPreviewSheet.candidates(variants, source: source, file: file, skins: Array(profile.previewSkins.keys))
        let group = DispatchGroup()
        let workers = DispatchSemaphore(value: 3)
        var jobs = [String: [String: Job]]()
        for candidate in candidates where jobs[candidate.skin]?[candidate.source] == nil {
            let selected = try profile.previewSkins[candidate.skin]?() ?? profile
            let job = Job(LoomDeveloperTools(root: root, profile: selected, trust: trust))
            jobs[candidate.skin, default: [:]][candidate.source] = job
            workers.wait()
            group.enter()
            let thread = Thread {
                defer { workers.signal(); group.leave() }
                job.result = Result {
                    if let file { return try job.tools.compile(file, source: candidate.source) }
                    return try LoomCompiler.compile(candidate.source, prelude: selected.prelude, libraries: job.tools.registry, trust: job.tools.trust)
                }
            }
            thread.stackSize = 64 << 20
            thread.start()
        }
        group.wait()
        return try LoomPreviewSheet.render(candidates, output: output) { candidate in
            guard let job = jobs[candidate.skin]?[candidate.source], let result = job.result else { throw LoomToolError("Missing preview") }
            return try job.tools.makeSession(result.get(), scenario: candidate.scenario)
        }
    }
}
