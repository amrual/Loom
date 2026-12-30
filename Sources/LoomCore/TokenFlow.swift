import CLoomBridge
import Foundation

public enum LoomTokenFlow {
    public static let spacing = CGPoint(x: 5, y: 4)
    public static let tokenChrome: CGFloat = 34
    public static let minimumHeight: CGFloat = 30
    public static let maximumHeight: CGFloat = 108

    public static func layout<Widths: Collection>(widths: Widths, width: CGFloat, heightOnly: Bool = false)
        -> (origins: [CGPoint], end: CGPoint, contentHeight: CGFloat) where Widths.Element == CGFloat {
        var point = spacing, height = minimumHeight, origins: [CGPoint] = []
        var iterator = widths.makeIterator()
        var next = iterator.next()
        while let w = next {
            next = iterator.next()
            if !heightOnly { origins.append(point) }
            let step = loom_token_advance(point.x, point.y, w, Double(next ?? 0), next != nil, width)
            point = CGPoint(x: step.x, y: step.y)
            height = CGFloat(step.height)
            if heightOnly && height >= maximumHeight { break }
        }
        return (origins, point, height)
    }

    public static func read(_ value: Value) -> [(id: Int, title: String)] {
        (value.asList ?? []).enumerated().map { index, item in
            guard case let .record(record) = item else { return (index, item.text) }
            return (record["id"]?.asInt ?? index, record["title"]?.text ?? record["name"]?.text ?? "")
        }
    }
}

extension LoomControlRect {
    package var tokenRect: CGRect { CGRect(x: x, y: y, width: width, height: height) }
}

public struct LoomTokenHit<Token> {
    public let token: Token
    public let onClear: Bool

    public init?(at point: CGPoint, in tokens: [Token], frame: (Token) -> CGRect, clear: (Token) -> CGRect,
                 clearIsLocal: Bool = true, active: (Token) -> Bool = { _ in true }) {
        guard let token = tokens.last(where: { frame($0).contains(point) && active($0) }) else { return nil }
        let origin = frame(token).origin
        self.token = token
        onClear = clear(token).contains(clearIsLocal ? CGPoint(x: point.x - origin.x, y: point.y - origin.y) : point)
    }
}
