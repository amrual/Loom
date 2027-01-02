import LoomCore
import LoomNavigation

public extension LoomNavigationStage {
    static func turnPages(rightToLeft on: Bool) {
        guard rightToLeft != on else { return }
        rightToLeft = on
        #if LOOM_PORTABLE
        for view in LoomView.liveViews.live { view.applyLayoutDirection() }
        #else
        for owner in LoomRustSession.owners { (owner as? LoomMacPageView)?.userInterfaceLayoutDirection = on ? .rightToLeft : .leftToRight }
        #endif
        for split in LoomPlatformView.liveSplits.live { split.needsLayout = true }
        for section in LoomPlatformView.liveSections.live { section.view.needsLayout = true }
    }
}

extension LoomPlatformView {
    static var liveSplits = LoomWeakSet<LoomSplit>()
    static var liveSections = LoomWeakSet<LoomSections>()

    public static var interfaceRightToLeft: Bool { LoomNavigationStage.rightToLeft }

    public static func setInterfaceRightToLeft(_ on: Bool) { LoomNavigationStage.turnPages(rightToLeft: on) }
}

#if LOOM_PORTABLE
extension LoomView {
    private(set) static var liveViews = LoomWeakSet<LoomView>()

    @_spi(LoomDesktop) public static func flightViews(in window: LoomHostWindow) -> [LoomView] {
        liveViews.live.filter { $0.window === window && $0.runtime.document.hasFlights }
    }

    func registerLiveView() {
        LoomView.liveViews.insert(self)
        applyLayoutDirection()
    }

    func syncEnvironmentDirection() {
        guard layoutEngine.rightToLeft || runtime.value(of: LoomDisplaySettings.directionSlot) == .bool(true) else { return }
        runtime.set(LoomDisplaySettings.directionSlot, .bool(layoutEngine.rightToLeft))
    }

    func applyLayoutDirection() {
        if turnLayout(rightToLeft: isRightToLeftLayout), committed { updateNow() }
    }

    func turnLayout(rightToLeft: Bool) -> Bool {
        guard layoutEngine.rightToLeft != rightToLeft else { return false }
        layoutEngine.rightToLeft = rightToLeft
        syncEnvironmentDirection()
        runtime.root.invalidateSubtreeLayout()
        return true
    }
}
#endif
