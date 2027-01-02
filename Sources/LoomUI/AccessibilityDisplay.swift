import Foundation
import LoomCore

public enum LoomAccessibilityDisplay {
    public static var reduceMotion = { LoomPlatformView.input.reducesMotion }
    public static var reduceTransparency = { LoomPlatformView.input.reducesTransparency }
    private static let settings = LoomDisplaySettings(reduceMotion: { reduceMotion() },
                                                      reduceTransparency: { reduceTransparency() })
    private static let observer = LoomPlatformView.input.onAccessibilityChange { refresh() }

    private static let motionSource: Void = {
        LoomStandardLibrary.reduceMotionSource = (
            current: { LoomPlatformView.input.reducesMotion },
            observe: { LoomPlatformView.input.onAccessibilityChange($0).cancel })
    }()

    static func installMotionSource() {
        _ = motionSource
    }

    static func seeded(_ state: [String: Value], for document: Document) -> [String: Value] {
        installMotionSource()
        return settings.seeded(state, for: document)
    }

    static func adopt(_ runtime: LoomRustSession) {
        _ = settings.adopt(runtime)
        _ = observer
    }

    public static func refresh() {
        settings.refresh()
        let reduced = reduceMotion()
        let opaque = reduceTransparency()
        for case let owner as LoomMacPageView in LoomRustSession.owners {
            owner.reducedMotion = reduced
            owner.reducedTransparency = opaque
        }
    }
}
