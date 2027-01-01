import Foundation
import LoomCompiler
import LoomCore

public final class Environment: LoomEnvironment {
    var fallback: LoomEnvironment?
    weak var type: Typesetter?
    var symbols: (String) -> Bool = { _ in false }

    public func localized(_ key: String) -> String {
        if let fallback { return fallback.localized(key) }
        if key.contains(".") { Log.missing("string", key) }
        return key
    }

    public var loomLocale: Locale { fallback?.loomLocale ?? LoomEnvironmentDefaults.locale }
    public var loomTimeZone: TimeZone { fallback?.loomTimeZone ?? LoomEnvironmentDefaults.timeZone }

    public func formatted(_ key: String, _ args: [Value]) -> String? { fallback?.formatted(key, args) }

    public func imageSize(_ name: String) -> CGSize? { type?.size(name, for: nil) }

    public func drawsSymbol(_ name: String) -> Bool? { symbols(name) }

    public var textFontsKey: Int? { type?.generation }
    public var textFonts: Value? { type?.palette.textFonts }

    private static let clusters = try? LoomCompiler.compile("""
    import text
    state found = []
    on find(words, font, width, lines) { found = text.clusters(words, font, width, lines) }
    Rect()
    """)

    static let answersClusters: Void = {
        #if os(Linux) || os(Windows)
        LoomStandardLibrary.environmentQueries["text.clusters"] = { args, environment in
            clusters.flatMap { LoomRules(document: $0, environment: environment, libraries: .standard, trust: .app).run("find", args, reading: "found") } ?? .null
        }
        #endif
    }()
}
