import Foundation
import LoomAssetClient
import LoomAssetWire
import LoomCompiler
@_spi(LoomTools) import LoomUI
import LoomCore

public final class LoomDirectoryHost {
    public let resolver: LoomScreenResolver
    public var vocabulary: LoomDocs.HostVocabulary
    public let renderDirectory: URL
    public var drafts: (read: (String) -> String?, write: (String, String) -> Bool)?
    let bundled: () -> [String: URL]
    let table: () -> [String: String]
    let overrides: URL
    let makeContext: () -> LoomUIContext
    private let makeThemes: () -> [(name: String, theme: LoomTheme)]

    public init(bundled: @escaping () -> [String: URL], overrides: URL, renderDirectory: URL, prelude: String?, vocabulary: LoomDocs.HostVocabulary = LoomDocs.HostVocabulary(), context: @escaping () -> LoomUIContext, themes: @escaping () -> [(name: String, theme: LoomTheme)] = { [] }, strings: @escaping () -> [String: String] = { [:] }, signer: LoomOverrideSigner? = nil, requireSignatures: Bool = false, grantsAppAccess: Bool = false, userPrelude: LoomUserPrelude? = nil) {
        self.renderDirectory = renderDirectory
        self.makeThemes = themes
        var resolver = LoomScreenResolver(directory: overrides, prelude: prelude, signer: signer, requireSignatures: requireSignatures)
        resolver.grantsAppAccess = grantsAppAccess
        resolver.userPrelude = userPrelude
        resolver.libraries = context().libraries
        resolver.baselineSource = { bundled()[$0] }
        self.resolver = resolver
        self.bundled = bundled
        self.overrides = overrides
        self.vocabulary = vocabulary
        self.makeContext = context
        self.table = strings
    }

    public func draft(of id: String) -> String? {
        drafts?.read(id)
    }

    public func writeDraft(id: String, source: String) -> Bool {
        drafts?.write(id, source) ?? false
    }

    public var themes: [(name: String, theme: LoomTheme)] { makeThemes() }

    func bundledOrigin(_ id: String) -> String {
        switch resolver.userPrelude?.status(id: id) ?? .inactive {
        case .inactive: return "bundled"
        case .applied: return "bundled, with the user's components"
        case let .waiting(reason): return "bundled, the user's components are not applied yet: \(reason)"
        case let .fallback(reason): return "bundled, the user's components can't apply: \(reason)"
        }
    }

    func screenURL(_ id: String) -> URL? { bundled()[id] }

    public lazy var reconciler = LoomOverrideReconciler(resolver: resolver, baseSource: { [weak self] in self?.bundledSource(of: $0) },
                                                        bundledDocument: { [weak self] in self?.bundledDocument(of: $0) })

    public func versionReport() -> [String: Any]? {
        guard resolver.tracksVersions, let versioning = LoomScreenResolver.versioning else { return nil }
        let changes = reconciler.overrideIDs().map { id -> [String: Any] in
            var entry = resolver.record(id: id)?.report ?? ["id": id, "state": LoomOverrideRecord.State.pending.rawValue, "base": "unknown", "reason": "made before versions were recorded"]
            entry["baseNow"] = resolver.currentBase(id: id)
            entry["shown"] = resolver.activeOverrideSource(id: id) != nil
            return entry
        }
        return ["flavour": versioning.flavour, "build": versioning.build, "loomRevision": NSNumber(value: versioning.revision()), "abi": versioning.abi, "changes": changes]
    }

    func pendingChanges() throws -> [[String: Any]] {
        let answer = try resolver.edit("pending", id: LoomOverrideHistory.componentsID, signs: resolver.requireSignatures)
        return (answer["changes"] as? [[String: Any]] ?? []).map { change in
            change.merging((change["id"] as? String).flatMap(resolver.currentBase).map { ["baseNow": $0] } ?? [:]) { $1 }
        }
    }

    public func demo(source: String, title: String, id: String?) {
        let completion = LoomCompletionData(prelude: prelude, colorTokens: vocabulary.colors, fontStyles: vocabulary.fonts, images: vocabulary.images, localizationKeys: Array(table().keys))
        if let id = id, let url = bundled()[id], var config = LoomEditorConfiguration.bundledScreen(id: id, bundledURL: url, resolver: resolver, context: context, completion: completion, themes: themes) {
            config.source = source
            config.title = title
            LoomPreviewWindow.run(config)
            return
        }
        LoomPreviewWindow.run(LoomEditorConfiguration(title: title, source: source, context: context, prelude: [prelude, components()].compactMap { $0 }.joined(separator: "\n"), completion: completion, themes: themes))
    }

    public static func loadStrings(_ url: URL) -> [String: String] {
        (NSDictionary(contentsOf: url) as? [String: String]) ?? [:]
    }

    public static func loadCheckoutStrings(_ url: URL) throws -> [String: String] {
        let operation = LoomAssetServiceInterface.Operation.localization
        let bytes = try LoomToolRequest.run("readBytes", ["path": url.path, "limit": operation.maxInputBytes])
        let result = try LoomAssetClient.shared.value(bytes, operation: operation)
        return try LoomAssetMetadataDecoder.decode([String: String].self, from: result)
    }
}
