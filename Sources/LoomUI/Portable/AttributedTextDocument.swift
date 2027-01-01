import Foundation
import LoomCore

enum LoomAttributedTextDocument {
    enum Slot {
        static let content = "content"
        static let smooth = "smooth"
        static let role = "role"
    }

    static let linkEvent = "attributedTextLink"
    static let inkInset = CGSize(width: 2, height: 3)

    static let document = LoomPlans.attributedText

    static func frame(in bounds: CGRect) -> CGRect {
        bounds.insetBy(dx: -inkInset.width, dy: -inkInset.height)
    }

    static func link(event: String, arguments: [Value], count: Int) -> Int? {
        guard event == linkEvent, case let .string(target)? = arguments.first, let index = Int(target), (0 ..< count).contains(index) else { return nil }
        return index
    }

    static func hasLinks(isHandled: Bool, count: Int) -> Bool { isHandled && count > 0 }

    static func role(hasLinks: Bool) -> Value { .string(hasLinks ? "" : "none") }

    static func smoothing(scale: CGFloat) -> Value { .bool(scale == 1) }
}
