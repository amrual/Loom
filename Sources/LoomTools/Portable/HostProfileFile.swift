import Foundation
import LoomCore

public struct LoomHostProfileFile {
    public static let fileName = "profile.json"

    private struct Contents: Decodable {
        let name: String
        let prelude, preludeDocs, referencePrelude: String?
        let docs: [String: String]
        let libraries: [LoomLibraryManifest]
        let icons: Data?
        let contracts: [String: LoomComponentContract]
    }

    public static func load(_ directory: URL) throws -> LoomHostProfile {
        let data = try LoomToolRequest.run("hostProfile", ["path": directory.standardizedFile.path])
        let file = try JSONDecoder().decode(Contents.self, from: data)
        let declared = try file.libraries.map { try $0.library() }
        var profile = LoomHostProfile(name: file.name, prelude: { file.prelude }, preludeDocs: { file.preludeDocs }, docs: file.docs.mapValues { text in { text } }, libraries: {
            LoomLibraries.standard.merged(with: LoomLibraries(declared))
        }, iconTable: file.icons)
        profile.previewContracts = file.contracts
        profile.contractNames = Set(file.contracts.keys)
        profile.referencePrelude = file.referencePrelude.map { text in { text } }
        return profile
    }

    public static func write(_ profile: LoomHostProfile, to directory: URL) throws {
        let standard = Set(LoomLibraries.standard.libraries.keys)
        let libraries = try profile.libraries().libraries.values.filter { !standard.contains($0.name) }
            .map { try JSONSerialization.jsonObject(with: LoomLibraryManifest.data($0)) }
        var request: [String: Any] = ["path": directory.standardizedFile.path, "name": profile.name, "libraries": libraries]
        request["icons"] = profile.iconTable?.base64EncodedString()
        request["prelude"] = profile.prelude
        request["preludeDocs"] = profile.preludeDocs
        request["referencePrelude"] = profile.referencePrelude?()
        let docs = Dictionary(uniqueKeysWithValues: profile.docTopics.compactMap { topic in profile.doc(topic).map { (topic, $0) } })
        if !docs.isEmpty { request["docs"] = docs }
        if !profile.previewContracts.isEmpty {
            request["contracts"] = try JSONSerialization.jsonObject(with: JSONEncoder().encode(profile.previewContracts))
        }
        _ = try LoomToolRequest.run("hostProfileWrite", request)
    }
}
