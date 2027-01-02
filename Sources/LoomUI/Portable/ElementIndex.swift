import CLoomBridge
import Foundation
import LoomBridge

public struct LoomElementIndex {
    public typealias Row = [String: Any]
    private let rows: [Row]

    public init(_ rows: [Row]) { self.rows = rows }

    public func validate(safeArea: CGRect, dark: Bool = false, spacing: Set<Int> = [0, 4, 6, 8, 10, 12, 14, 16, 20, 30]) -> [Row] {
        let area = [safeArea.minX, safeArea.minY, safeArea.width, safeArea.height].map(Double.init)
        let request: [String: Any] = ["operation": "validate", "rows": rows, "safeArea": area, "dark": dark, "spacing": Array(spacing)]
        guard let input = try? [UInt8](JSONSerialization.data(withJSONObject: request)),
              let result = try? loom_cli_request(1, input, input.count).bytes(), result.first == 0 else { return [] }
        return (try? JSONSerialization.jsonObject(with: Data(result.dropFirst()))) as? [Row] ?? []
    }
}
