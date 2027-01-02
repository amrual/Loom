#if DEBUG
import Foundation

public enum DevInspectorCommand: String, CaseIterable {
    case ping, windows, record_start, record_stop, replay, step, shot, tree, screens, open, back, close, wait, click, key, type, scroll, fling, mock, stubs

    public var needsInput: Bool {
        switch self {
        case .click, .key, .type, .scroll, .fling: return true
        default: return false
        }
    }
}

public struct DevInspectorError: Error, Equatable {
    public let code: String
    public let message: String

    public init(_ code: String, _ message: String) {
        self.code = code
        self.message = message
    }

    public static let malformed = DevInspectorError("malformed", "The request is not a JSON object with a string \"cmd\".")
    public static let unauthorized = DevInspectorError("unauthorized", "Missing or wrong token.")
    public static let inputDisabled = DevInspectorError("input_disabled", "Input commands are off. Enable Developer > Dev Inspector > Allow Input.")
    public static let hiddenChat = DevInspectorError("hidden_chat", "A hidden chat is on screen.")
    public static func unknownCommand(_ name: String) -> DevInspectorError { DevInspectorError("unknown_command", "Unknown command \"\(name)\".") }
    public static func badArgument(_ name: String) -> DevInspectorError { DevInspectorError("bad_argument", "Missing or invalid \"\(name)\".") }
    public static func notFound(_ what: String) -> DevInspectorError { DevInspectorError("not_found", "\(what) not found.") }
}

public struct DevInspectorRequest {
    public static let maxSize = 1 << 20

    public let command: DevInspectorCommand
    public let args: [String: Any]

    public init(command: DevInspectorCommand, args: [String: Any] = [:]) {
        self.command = command
        self.args = args
    }

    public static func parse(_ data: Data, token: String, inputAllowed: Bool) -> Result<DevInspectorRequest, DevInspectorError> {
        guard data.count <= maxSize,
              let text = String(data: data, encoding: .utf8),
              let reply = try? LoomToolRequest.run("inspector", ["action": "parse", "data": text, "token": token, "inputAllowed": inputAllowed]),
              let object = (try? JSONSerialization.jsonObject(with: reply)) as? [String: Any] else {
            return .failure(.malformed)
        }
        if object["ok"] as? Bool == true,
           let name = object["cmd"] as? String,
           let command = DevInspectorCommand(rawValue: name) {
            return .success(DevInspectorRequest(command: command, args: object["args"] as? [String: Any] ?? [:]))
        }
        let code = object["code"] as? String ?? "malformed"
        let message = object["message"] as? String ?? DevInspectorError.malformed.message
        return .failure(DevInspectorError(code, message))
    }

    public func string(_ key: String) -> String? {
        switch args[key] {
        case let value as String: return value.isEmpty ? nil : value
        case let value as NSNumber: return value.stringValue
        case let value as Int: return String(value)
        case let value as Double: return String(value)
        case let value as Bool: return value ? "1" : "0"
        default: return nil
        }
    }

    public func int(_ key: String) -> Int? {
        switch args[key] {
        case let value as NSNumber: return value.intValue
        case let value as Int: return value
        case let value as Double: return value.isFinite ? Int(value) : nil
        case let value as Bool: return value ? 1 : 0
        case let value as String: return Int(value)
        default: return nil
        }
    }

    public func double(_ key: String) -> Double? {
        switch args[key] {
        case let value as NSNumber: return value.doubleValue
        case let value as Double: return value
        case let value as Int: return Double(value)
        case let value as Bool: return value ? 1 : 0
        case let value as String: return Double(value)
        default: return nil
        }
    }

    public func bool(_ key: String) -> Bool {
        switch args[key] {
        case let value as NSNumber: return value.boolValue
        case let value as Bool: return value
        case let value as Int: return value != 0
        case let value as Double: return value != 0
        case let value as String: return value == "1" || value == "true"
        default: return false
        }
    }

    public func point(_ key: String) -> CGPoint? {
        guard let values = args[key] as? [Any], values.count == 2 else { return nil }
        guard let x = Self.number(values[0]), let y = Self.number(values[1]) else { return nil }
        return CGPoint(x: x, y: y)
    }

    private static func number(_ value: Any) -> Double? {
        switch value {
        case let number as NSNumber: return number.doubleValue
        case let number as Double: return number
        case let number as Int: return Double(number)
        case let number as Bool: return number ? 1 : 0
        default: return nil
        }
    }
}

public enum DevInspectorToken {
    public static func generate() -> String {
        guard let data = try? LoomToolRequest.run("inspector", ["action": "generateToken"]) else {
            return ""
        }
        return String(decoding: data, as: UTF8.self)
    }

    public static func matches(_ sent: String, _ expected: String) -> Bool {
        (try? LoomToolRequest.run("inspector", ["action": "matchesToken", "sent": sent, "expected": expected])) == Data("true".utf8)
    }
}

public enum DevInspectorResponse {
    public static func ok(_ payload: [String: Any] = [:]) -> Data {
        var body = payload
        body["ok"] = true
        return encode(body)
    }

    public static func failure(_ error: DevInspectorError) -> Data {
        encode(["ok": false, "error": error.code, "message": error.message])
    }

    private static func encode(_ body: [String: Any]) -> Data {
        var data = (try? JSONSerialization.data(withJSONObject: body, options: [.sortedKeys])) ?? Data("{\"ok\":false,\"error\":\"encoding\"}".utf8)
        data.append(0x0A)
        return data
    }
}
#endif
