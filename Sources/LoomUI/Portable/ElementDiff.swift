import Foundation

public enum LoomElementDiff {
    public typealias Row = [String: Any]

    public static func compare(_ before: [Row], _ after: [Row], points: Double = 0, color: Int = 0, limit: Int = 80) -> [Row] {
        func keyed(_ rows: [Row]) -> [(String, Row)] {
            var seen = [String: Int]()
            return rows.enumerated().map { index, row in
                let path = row["path"] as? String ?? "@\(index)"
                let key = row["id"] as? String ?? (row["kind"] as? String ?? "") + path
                let n = seen[key, default: 0]
                seen[key] = n + 1
                return (n == 0 ? key : key + "[\(n)]", row)
            }
        }
        let old = keyed(before), new = keyed(after)
        var remaining = Dictionary(old, uniquingKeysWith: { a, _ in a })
        var changes = [Row]()
        func add(_ change: Row) {
            if changes.count < limit { changes.append(change) }
            else if !changes.isEmpty { changes[changes.count - 1]["more"] = true }
        }
        for (key, row) in new {
            guard let prior = remaining.removeValue(forKey: key) else {
                add(["element": key, "added": row["frame"] ?? []])
                continue
            }
            var change: Row = ["element": key]
            if let a = numbers(prior["frame"]), let b = numbers(row["frame"]), a.count == 4, b.count == 4 {
                for (property, indices) in [("moved", 0..<2), ("resized", 2..<4)] where indices.contains(where: { abs(a[$0].doubleValue - b[$0].doubleValue) > points }) {
                    change[property] = [Array(a[indices]), Array(b[indices])]
                }
            }
            for property in ["kind", "visible", "text", "label", "role"] {
                let a = prior[property] ?? NSNull(), b = row[property] ?? NSNull()
                if !same(a, b) { change[property] = [a, b] }
            }
            let a = prior["style"] as? Row ?? [:], b = row["style"] as? Row ?? [:]
            var colors = Row()
            for k in Set(a.keys).union(b.keys) where !k.hasSuffix("From") {
                let x = a[k] ?? NSNull(), y = b[k] ?? NSNull()
                if same(x, y) { continue }
                if ["foreground", "tint", "background", "borderColor"].contains(k) {
                    if let l = channels(x), let r = channels(y), zip(l, r).allSatisfy({ abs($0 - $1) <= color }) { continue }
                    colors[k] = [x, y]
                } else { change[k] = [x, y] }
            }
            if !colors.isEmpty { change["recolored"] = colors }
            if change.count > 1 { add(change) }
        }
        for (key, row) in old where remaining[key] != nil { add(["element": key, "removed": row["frame"] ?? []]) }
        if before.last?["more"] as? Bool == true || after.last?["more"] as? Bool == true { add(["incomplete": true]) }
        return changes
    }

    private static func same(_ a: Any, _ b: Any) -> Bool {
        NSDictionary(dictionary: ["value": a]).isEqual(to: ["value": b])
    }

    static func number(_ value: Any?) -> NSNumber? {
        switch value {
        case let value as NSNumber: return value
        case let value as Double: return NSNumber(value: value)
        case let value as CGFloat: return NSNumber(value: Double(value))
        case let value as Int: return NSNumber(value: value)
        default: return nil
        }
    }

    static func numbers(_ value: Any?) -> [NSNumber]? {
        guard let values = value as? [Any] else { return nil }
        let numbers = values.compactMap(number)
        return numbers.count == values.count ? numbers : nil
    }

    static func channels(_ value: Any) -> [Int]? {
        guard let string = value as? String, string.hasPrefix("#"), [7, 9].contains(string.utf8.count),
              let hex = UInt32(string.dropFirst(), radix: 16) else { return nil }
        let rgba = string.utf8.count == 7 ? hex << 8 | 255 : hex
        return [24, 16, 8, 0].map { Int((rgba >> $0) & 255) }
    }
}
