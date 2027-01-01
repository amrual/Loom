import CLoomBridge
import Foundation
import LoomBridge

public struct LoomElementIndex {
    public typealias Row = [String: Any]
    private let rows: [Row]

    public init(_ rows: [Row]) { self.rows = rows }

    struct Invalid: Error, CustomStringConvertible { let description: String }

    private static func call(_ request: [String: Any]) throws -> Any {
        let input = try [UInt8](JSONSerialization.data(withJSONObject: request))
        let result = try loom_cli_request(1, input, input.count).bytes()
        let text = Data(result.dropFirst())
        guard result.first == 0 else { throw Invalid(description: String(decoding: text, as: UTF8.self)) }
        return try JSONSerialization.jsonObject(with: text)
    }

    public func query(_ selector: String, tokens: Int = 2000) throws -> Row {
        try Self.call(["operation": "query", "rows": rows, "selector": selector, "tokens": tokens]) as? Row ?? [:]
    }

    public func validate(safeArea: CGRect, dark: Bool = false, spacing: Set<Int> = [0, 4, 6, 8, 10, 12, 14, 16, 20, 30]) -> [Row] {
        let area = [safeArea.minX, safeArea.minY, safeArea.width, safeArea.height].map(Double.init)
        let request: [String: Any] = ["operation": "validate", "rows": rows, "safeArea": area, "dark": dark, "spacing": Array(spacing)]
        return (try? Self.call(request)) as? [Row] ?? []
    }
}
