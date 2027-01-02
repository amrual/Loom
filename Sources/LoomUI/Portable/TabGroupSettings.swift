import Foundation
import LoomCore

public enum LoomTabGroup {
    public static var lensEnabled: () -> Bool = { !LoomPlatformView.input.reducesTransparency }
    public static var reduceMotion: () -> Bool = { LoomPlatformView.input.reducesMotion }
    public static var now: () -> TimeInterval = { LoomHostClock.now }
    public static var eventTime: () -> TimeInterval = { LoomPlatformView.input.eventTime }
}
