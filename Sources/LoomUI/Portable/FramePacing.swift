import Foundation
import LoomCoreAnimation
@_exported import enum LoomCoreAnimation.LoomFrameRateMode

enum LoomFramePacing {
    static let topRate: Float = 120
    static let pacedScreenRate: Float = 80

    static var mode: LoomFrameRateMode = LoomFrameRateMode(setting: ProcessInfo.processInfo.environment["LOOM_FRAME_RATE"]) ?? .auto {
        didSet { if mode != oldValue { generation &+= 1 } }
    }

    static var systemCapped = false {
        didSet { if systemCapped != oldValue { generation &+= 1 } }
    }

    private(set) static var generation = 0
    static var lowPower: Bool {
        #if canImport(Darwin)
        if #available(macOS 12.0, *) { return ProcessInfo.processInfo.isLowPowerModeEnabled }
        #endif
        return false
    }

    #if canImport(Darwin)
    private static var observers: [NSObjectProtocol] = []

    static func observeSystem() {
        guard observers.isEmpty else { return }
        let center = NotificationCenter.default
        observers.append(center.addObserver(forName: ProcessInfo.thermalStateDidChangeNotification, object: nil, queue: .main) { _ in readSystem() })
        if #available(macOS 12.0, *) {
            observers.append(center.addObserver(forName: Notification.Name.NSProcessInfoPowerStateDidChange, object: nil, queue: .main) { _ in readSystem() })
        }
        readSystem()
    }

    static func readSystem() {
        let state = ProcessInfo.processInfo.thermalState
        systemCapped = state == .serious || state == .critical || lowPower
    }
    #else
    static func observeSystem() {}
    #endif
}
