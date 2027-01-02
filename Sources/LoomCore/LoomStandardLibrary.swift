import CLoomBridge
import Foundation
import LoomBridge

public enum LoomStandardLibrary {
    static let manifest: (libraries: [LoomLibrary], unknown: String, decisions: [UInt8], reasons: [String]) = {
        var input = LoomRustReader((try? loom_cli_request(2, [], 0).bytes()) ?? [])
        guard input.byte() == 0, let libraries = input.items(minimum: 16, LoomLibrary.init),
              let unknown = input.text(), let count = input.count(), let decisions = input.take(count),
              count == LoomTrust.allCases.count * LoomAccess.allCases.count * (LoomSensitivity.allCases.count + 1),
              let reasons = input.items({ $0.text() }), reasons.first == "", input.isAtEnd,
              decisions.allSatisfy({ Int($0) < reasons.count }) else { fatalError("Invalid Loom library manifest") }
        return (libraries, unknown, decisions, reasons)
    }()
    static let all = manifest.libraries
    static func declared(_ name: String) -> LoomLibrary { all.first { $0.name == name } ?? LoomLibrary(name: name, summary: "", functions: []) }

    public static let format = declared("format")
    public static let text = declared("text")
    public static let time = declared("time")
    public static let motion = declared("motion")
    public static let p2d = declared("p2d")
    public static let g3d = declared("g3d")
    public static let audio = declared("audio")
    public static let scroll = declared("scroll")
    public static let haptic = declared("haptic")
    public static let effects = declared("effects")
    public static let theme = declared("theme")

    public static var pluginActions: [String: ([Value], LoomCall) -> Void] = [:]
    public static var scopedPluginQueries: [String: ([Value], AnyObject?) -> Value] = [:]
    public static var environmentQueries: [String: ([Value], LoomEnvironment?) -> Value] = {
        var queries: [String: ([Value], LoomEnvironment?) -> Value] = [:]
        #if canImport(AppKit) && canImport(CoreText)
        for name in LoomTextMeasure.environmentQueryNames {
            queries[name] = { LoomTextMeasure.query(name, $0, environment: $1) }
        }
        #endif
        return queries
    }()

    public static var reduceMotionOverride: Bool?

    public static var reduceMotionSource: (current: () -> Bool, observe: (@escaping () -> Void) -> () -> Void)?

    public static var reduceMotion: Bool { reduceMotionOverride ?? reduceMotionSource?.current() ?? false }

    package static var wallTime: (() -> Double)?

    static func implement(_ l: LoomLibraries) {
        for f in p2d.functions + g3d.functions + audio.functions + scroll.functions + haptic.functions + effects.functions {
            let name = f.name
            switch f.kind {
            case .action: l.implementAction(name) { args, call in pluginActions[name]?(args, call) }
            case .pure: l.implement(name) { _ in .null }
            case .source: l.implementSource(name) { _, _, _ in {} }
            case .async: break
            }
        }
        l.implementSource("theme.key") { _, call, emit in
            guard let reader = call.renderer as? LoomThemeReader else {
                emit(.null)
                return {}
            }
            let cancel = reader.loomObserveTheme { [weak reader] in
                guard let reader else { return }
                emit(reader.loomThemeKey)
            }
            emit(reader.loomThemeKey)
            return cancel
        }
        l.implementSource("theme.scale") { _, call, emit in
            guard let reader = call.renderer as? LoomThemeReader else { return {} }
            let cancel = reader.loomObserveTheme { [weak reader] in
                guard let reader else { return }
                emit(reader.loomBackingScale)
            }
            emit(reader.loomBackingScale)
            return cancel
        }
        l.implementSource("theme.components") { args, call, emit in
            let color = args.first ?? .null
            guard let reader = call.renderer as? LoomThemeReader else {
                emit(.null)
                return {}
            }
            let cancel = reader.loomObserveTheme { [weak reader] in
                guard let reader else { return }
                emit(reader.loomColorComponents(color))
            }
            emit(reader.loomColorComponents(color))
            return cancel
        }
        l.implementSource("motion.reduced") { _, _, emit in
            emit(.bool(reduceMotion))
            return reduceMotionSource?.observe { emit(.bool(reduceMotion)) } ?? {}
        }
        l.implementAction("time.cancelAwaits") { _, call in call.cancelPendingAwaits() }
        l.implement("time.media") { _ in .double(LoomTraceClock.uptime()) }
        for name in LoomTextMeasure.standardQueryNames {
            l.implement(name) { LoomTextMeasure.query(name, $0) }
        }
        #if canImport(AppKit) && canImport(CoreText)
        l.implement("text.glyphCount") { args in LoomTextMeasure.glyphCount(args.first?.text ?? "").map(Value.int) ?? .null }
        l.implement("text.rightToLeft") { args in .bool(LoomTextMeasure.rightToLeft(args.first?.text ?? "")) }
        #endif
    }
}
