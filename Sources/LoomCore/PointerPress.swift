import Foundation

public struct LoomPointerPress {
    public static let holdDelay = 0.35

    public let checksWindowHit: Bool
    private var travel: LoomPressTravel

    public init(on _: Element, from start: CGPoint, checksWindowHit: Bool) {
        self.checksWindowHit = checksWindowHit
        travel = LoomPressTravel(from: start)
    }

    public static func takesHold(_ element: Element) -> Bool {
        element.kind == .toggle || LoomPressFeedback.applies(to: element)
    }

    public static func canActivate(_ element: Element, isBusy: Bool) -> Bool {
        !(element.kind == .button && element.style.disabled) && !isBusy
    }

    public var isDrag: Bool { travel.isDrag }
    package var start: CGPoint { travel.start }

    public mutating func move(to point: CGPoint, threshold: CGFloat) {
        travel.move(to: point, threshold: threshold)
    }
}
