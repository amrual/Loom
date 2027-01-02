import Foundation

public enum LoomInactivePausePolicy {
    public static func repeatsForever(repeatCount: Float, repeatDuration: Double) -> Bool {
        repeatCount == .infinity || repeatDuration == .infinity || repeatCount >= 1_000
    }

    public static func restoredSpeed(_ stored: Float?) -> Float {
        let speed = stored ?? 1
        return speed == 0 ? 1 : speed
    }

    public static func resumedBeginTime(now: Double, pausedOffset: Double, speed: Float) -> Double {
        now - pausedOffset / Double(speed)
    }
}
