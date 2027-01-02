import Foundation

public struct LoomCodeCells: Equatable {
    public static let side: CGFloat = 40
    public static let gap: CGFloat = 8
    public static let inset: CGFloat = 10

    public let count: Int
    public let origin: CGPoint

    public init(count: Int, in size: CGSize) {
        self.count = count
        if var reader = loomPageAsk([.string("codeCells"), .int(count), .double(Double(size.width)), .double(Double(size.height))]),
           let x = reader.double(), let y = reader.double() {
            origin = CGPoint(x: x, y: y)
        } else {
            origin = .zero
        }
    }

    public func frame(_ index: Int) -> CGRect {
        CGRect(x: origin.x + CGFloat(index) * (Self.side + Self.gap), y: origin.y, width: Self.side, height: Self.side)
    }

    public func index(at point: CGPoint) -> Int? {
        guard var reader = loomPageAsk([.string("codeCellAt"), .int(count), .double(Double(origin.x)), .double(Double(origin.y)), .double(Double(point.x)), .double(Double(point.y))]),
              reader.byte() == 1, let index = reader.count() else { return nil }
        return index
    }
}

public struct LoomCodeEntry: Equatable {
    public static func digits(in text: String) -> [Int] {
        guard var reader = loomPageAsk([.string("codeDigits"), .string(text)]),
              let count = reader.count(), let bytes = reader.take(count) else { return [] }
        return bytes.map(Int.init)
    }

    public static func sanitized(_ text: String, limit: Int) -> String {
        var reader = loomPageAsk([.string("codeSanitize"), .string(text), .int(limit)])
        return reader?.text() ?? ""
    }
}
