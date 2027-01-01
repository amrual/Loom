import Foundation

public struct LoomHoverTargets {
    public typealias Target = (element: Element, local: CGPoint)

    public struct Questions: OptionSet, Sendable {
        public let rawValue: UInt8
        public init(rawValue: UInt8) { self.rawValue = rawValue }
        public static let action = Questions(rawValue: 1)
        public static let color = Questions(rawValue: 2)

        public init(in _: LoomRustSession, color: Bool, content _: Bool, segments _: Bool) {
            self = color ? .color : []
        }
    }

    public private(set) var color: Target?
    private var open: Questions

    public init(_ questions: Questions = []) { open = questions }

    public var isComplete: Bool { open.isEmpty }

    public mutating func take(_ e: Element, at local: CGPoint, hasFeedback: (Element) -> Bool = { _ in false },
                              changesContent _: (Element) -> Bool = { _ in false }, hasGlass _: (Element) -> Bool = { _ in false }) {
        guard open.contains(.color), !e.style.disabled, e.style.hoverColor != nil || hasFeedback(e) else { return }
        open.remove(.color)
        color = (e, local)
    }

    public mutating func drop(where isBusy: (Element) -> Bool) {
        if let color, isBusy(color.element) { self.color = nil }
    }
}

public enum LoomPointerShape {
    public static let hand = "pointingHand"

    public static func textAction(_ name: String?) -> String? {
        name.map { LoomCursorName(named: $0) == nil ? hand : $0 }
    }

    public static func overText(isConcealed: Bool, action: @autoclosure () -> String?, isLink: @autoclosure () -> Bool,
                                isField: @autoclosure () -> Bool = false, isSelectable: @autoclosure () -> Bool) -> String? {
        if isConcealed { return hand }
        if let action = textAction(action()) { return action }
        if isLink() { return hand }
        return isField() || isSelectable() ? "iBeam" : nil
    }

    public static func belongs(to e: Element, pointsAtButtons: Bool = false, isInteractive: (Element) -> Bool) -> Bool {
        let style = e.style
        if !style.cursor.isEmpty || e.kind == .stepSlider && isInteractive(e) { return true }
        return pointsAtButtons && !style.disabled && (e.kind == .button || style.onTap != nil) && style.accessibilityRole != "none"
    }

    public static func name(of e: Element, isOverStep: @autoclosure () -> Bool) -> String? {
        if !e.style.cursor.isEmpty { return e.style.cursor }
        return e.kind != .stepSlider || isOverStep() ? hand : nil
    }
}
