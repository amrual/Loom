import Foundation
import LoomCore

extension Value {
    public init(json: Any) {
        switch json {
        #if canImport(Darwin)
        case let n as NSNumber where CFGetTypeID(n) == CFBooleanGetTypeID(): self = .bool(n.boolValue)
        #else
        case let n as NSNumber where String(cString: n.objCType) == "c": self = .bool(n.boolValue)
        #endif
        case let n as NSNumber: self = n.doubleValue == n.doubleValue.rounded() && abs(n.doubleValue) < 1e15 ? .int(n.intValue) : .double(n.doubleValue)
        case let s as String: self = .string(s)
        case let a as [Any]: self = .list(a.map { Value(json: $0) })
        case let d as [String: Any]: self = .record(d.mapValues { Value(json: $0) })
        default: self = .null
        }
    }

    public var json: Any {
        switch self {
        case .null: return NSNull()
        case let .bool(b): return b
        case let .int(i): return i
        case let .double(d): return d.isFinite ? d : (d.isNaN ? "nan" : (d > 0 ? "infinity" : "-infinity"))
        case let .string(s): return s
        case let .list(l): return l.map { $0.json }
        case let .record(r): return r.dictionary.mapValues { $0.json }
        case let .spans(s): return s.asValueList().json
        }
    }
}
