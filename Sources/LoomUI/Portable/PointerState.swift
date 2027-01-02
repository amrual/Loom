import Foundation
import LoomCore

public struct LoomPointerState: Equatable, Sendable {
    public var x: Double
    public var y: Double
    public var hover: Double
    public var roll: Double
    public var pitch: Double
    public var yaw: Double

    public init(x: Double = 0, y: Double = 0, hover: Double = 0, roll: Double = 0, pitch: Double = 0, yaw: Double = 0) {
        self.x = x
        self.y = y
        self.hover = hover
        self.roll = roll
        self.pitch = pitch
        self.yaw = yaw
    }
}

#if LOOM_PORTABLE
extension LoomView {
    public func observePointer(_ handler: @escaping () -> Void) -> () -> Void {
        let key = nextPointerObserver
        nextPointerObserver += 1
        pointerObservers[key] = handler
        return { [weak self] in
            self?.pointerObservers[key] = nil
        }
    }

    func callPointerObservers() {
        for handler in Array(pointerObservers.values) { handler() }
    }
}
#endif
