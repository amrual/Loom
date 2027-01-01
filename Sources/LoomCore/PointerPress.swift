import Foundation

public struct LoomPointerPress {
    public static let holdDelay = 0.35

    public let checksWindowHit: Bool
    public let activatesOnPress: Bool
    public private(set) var isHeld = false
    private var travel: LoomPressTravel

    public init(on element: Element, from start: CGPoint, checksWindowHit: Bool) {
        self.checksWindowHit = checksWindowHit
        activatesOnPress = element.style.tapOnPress
        travel = LoomPressTravel(from: start)
    }

    public static func takesHold(_ element: Element) -> Bool {
        element.kind == .toggle || LoomPressFeedback.applies(to: element)
    }

    public static func keepsDoubleClick(_ element: Element) -> Bool {
        element.kind == .textField || element.kind.isFieldInput
            || [.segments, .stepSlider, .chart, .chartPreview, .chartLegend].contains(element.kind)
    }

    public static func canActivate(_ element: Element, isBusy: Bool) -> Bool {
        !(element.kind == .button && element.style.disabled) && !isBusy
    }

    public static func holdAction(of element: Element) -> Int32? {
        takesHold(element) && !element.style.disabled ? element.style.onLongPress : nil
    }

    public static func holdDelay(of element: Element, otherwise delay: Double = holdDelay) -> Double? {
        holdAction(of: element) != nil ? element.style.longPressDelay ?? delay : nil
    }

    public var isDrag: Bool { travel.isDrag }
    package var start: CGPoint { travel.start }

    public mutating func move(to point: CGPoint, threshold: CGFloat) {
        travel.move(to: point, threshold: threshold)
    }

    public func allowsHold(at point: CGPoint) -> Bool {
        travel.allowsLongPress(at: point)
    }

    public mutating func hold(_ element: Element, isBusy: Bool, isShown: Bool = true) -> Int32? {
        guard !isHeld, !isDrag, isShown, !isBusy, let action = Self.holdAction(of: element) else { return nil }
        isHeld = true
        return action
    }
}
