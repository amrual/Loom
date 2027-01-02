import CLoomBridge
import Foundation
import LoomBridge
import LoomCore

public final class LoomMockSession {
    @_spi(LoomDesktop) public var delivery: ((Double, @escaping () -> Void) -> () -> Void)?
    @_spi(LoomDesktop) public var missing: ((String) -> Void)?

    typealias Call = (name: String, arguments: [Value])

    private final class Subscription {
        var cancelled = false
        var cancel: [() -> Void] = []
    }

    private(set) var calls: [Call] = []
    private(set) var errors: [String] = []
    private(set) var time: Double = 0
    private let recordCalls: Bool
    private let handle = try? openHandle()
    private var callbacks: [UInt64: () -> Void] = [:]

    public init(recordCalls: Bool = true) { self.recordCalls = recordCalls }

    private static func openHandle() throws -> LoomBridgeObject {
        let body = Array(#"{"action":"mockOpen"}"#.utf8)
        return try LoomBridgeObject(loom_cli_request(5, body, body.count))
    }

    @_spi(LoomDesktop) public func libraries(_ registry: LoomLibraries, document: Document, responses: [String: Value]) -> LoomLibraries {
        let libraries = LoomLibraries().merged(with: registry)
        let scripts: [String: Script]
        do { scripts = try Script.bind(responses, live: false) } catch {
            errors.append(String(describing: error))
            return libraries
        }
        for name in document.functions {
            let scripted = scripts[name]
            let missing = registry.isUnimplemented(name)
            for kind in registry.functions(named: name).map(\.kind) {
                switch kind {
                case .pure where scripted != nil || missing:
                    libraries.implement(name) { [weak self] arguments in
                        self?.response(name, arguments, scripted)?.value ?? .null
                    }
                case .pure where recordCalls:
                    libraries.implement(name) { [weak self] arguments in
                        let result = registry.callPure(name, arguments)
                        self?.record(name, arguments)
                        return result
                    }
                case .action where scripted != nil || missing:
                    libraries.implementAction(name) { [weak self] arguments, call in
                        guard let self, let response = self.response(name, arguments, scripted) else { return }
                        response.messages(arguments, issue: { self.errors.append("\(name): \($0)") }) { delay, event, payload in
                            self.schedule(delay) { call.send(event, payload.asList ?? []) }
                        }
                    }
                case .action where recordCalls:
                    libraries.implementAction(name) { [weak self] arguments, call in
                        self?.record(name, arguments)
                        registry.callAction(name, arguments, call)
                    }
                case .source where scripted != nil || missing || (delivery == nil && (name.hasPrefix("time.") || name == "motion.reduced")):
                    libraries.implementSource(name) { [weak self] arguments, _, emit in
                        let subscription = Subscription()
                        guard let self, let response = self.response(name, arguments, scripted) else { return {} }
                        if let value = response.value { emit(value) }
                        response.messages(nil, issue: { self.errors.append("\(name): \($0)") }) { delay, _, value in
                            subscription.cancel.append(self.schedule(delay) { [weak subscription] in if subscription?.cancelled == false { emit(value) } })
                        }
                        return {
                            subscription.cancelled = true
                            subscription.cancel.forEach { $0() }
                        }
                    }
                case .async where delivery == nil && scripted == nil && name == "time.sleep":
                    libraries.implementAsync(name) { [weak self] arguments, call in
                        guard let self else { return }
                        self.record(name, arguments)
                        call.onCancel { [weak self] in self?.record("await.cancel", [.string(name)] + arguments) }
                        let reply = try? LoomToolRequest.run("mock", ["action": "sleep", "ms": Value.double(arguments.first?.asDouble ?? 0).json])
                        let milliseconds = reply.flatMap { Double(String(decoding: $0, as: UTF8.self)) } ?? 0
                        guard milliseconds > 0 else { return call.reply(.bool(true)) }
                        self.schedule(milliseconds) { call.reply(.bool(true)) }
                    }
                case .async where scripted != nil || missing:
                    libraries.implementAsync(name) { [weak self] arguments, call in
                        guard let self else { return }
                        let response = self.response(name, arguments, scripted)
                        call.onCancel { [weak self] in self?.record("await.cancel", [.string(name)] + arguments) }
                        if let response, response.delay == nil { self.errors.append("\(name): delayMs is out of range") }
                        self.schedule(response?.delay ?? 0) {
                            if let failure = response?.failure { call.fail(failure) } else { call.reply(response?.value ?? .null) }
                        }
                    }
                default:
                    break
                }
            }
        }
        return libraries
    }

    struct Response {
        let record: LoomRecord
        var value: Value? { record["value"] }
        var failure: Value? { record["failure"] }
        var delay: Double? { record["delay"]?.asDouble }

        func messages(_ arguments: [Value]?, issue: ((String) -> Void)? = nil, send: (Double, String, Value) -> Void) {
            for case let .record(item) in (record[arguments == nil ? "publish" : "replies"]?.asList ?? []) {
                if let issues = item["issues"]?.asList {
                    issues.forEach { issue?($0.text) }
                    continue
                }
                send(item["delay"]?.asDouble ?? 0, item["handler"]?.asString ?? arguments?.first?.text ?? "", item["payload"] ?? .null)
            }
        }
    }

    struct Script {
        let bank: LoomBridgeObject
        let name: String

        static func bind(_ values: [String: Value], live: Bool) throws -> [String: Script] {
            guard !values.isEmpty else { return [:] }
            let bank = try LoomMockSession.openHandle()
            _ = try LoomToolRequest.run("mock", ["handle": bank.id, "action": "bind", "live": live, "scripts": values.mapValues(\.json)])
            return Dictionary(uniqueKeysWithValues: values.keys.map { ($0, Script(bank: bank, name: $0)) })
        }

        func outcome(key: String, repeatLast: Bool, advance: Bool = true, arguments: [Value] = []) -> LoomRecord? {
            let request: [String: Any] = ["handle": bank.id, "action": "reply", "name": name, "key": key, "arguments": arguments.map(\.json), "repeatLast": repeatLast, "advance": advance]
            guard let data = try? LoomToolRequest.run("mock", request),
                  case let .record(record)? = LoomJSON.decodeUTF8(data, maxBytes: 128 << 20, maxNodes: 2_000_000, maxDepth: 48) else { return nil }
            return record
        }

        func reply(key: String, cursors: inout [String: Int], repeatLast: Bool, advance: Bool = true, arguments: [Value] = []) -> Response? {
            outcome(key: key, repeatLast: repeatLast, advance: advance, arguments: arguments)
                .flatMap { $0["matched"] == .bool(true) ? Response(record: $0) : nil }
        }
    }

    private func record(_ name: String, _ arguments: [Value]) {
        if recordCalls { calls.append((name, arguments)) }
    }

    private func response(_ name: String, _ arguments: [Value], _ script: Script?) -> Response? {
        guard let script else {
            missing?(name)
            record(name, arguments)
            return nil
        }
        let result = script.outcome(key: name, repeatLast: delivery != nil, arguments: arguments)
        if let exhausted = result?["exhausted"]?.asString { errors.append(exhausted) }
        record(name, arguments)
        guard let result, result["matched"] == .bool(true) else { return nil }
        return Response(record: result)
    }

    @discardableResult
    private func schedule(_ delay: Double, _ work: @escaping () -> Void) -> () -> Void {
        if let delivery { return delivery(delay, work) }
        _ = enqueue("schedule", ["delay": Value.double(delay).json], work: work)
        return {}
    }

    func scheduleTimer(_ kind: LoomTimerKind, seconds: Double, fire: @escaping () -> Void) -> (() -> Void)? {
        guard let token = enqueue("scheduleTimer", ["every": kind == .every, "seconds": Value.double(seconds).json], work: fire) else { return nil }
        return { [weak self] in
            self?.callbacks.removeValue(forKey: token)
            guard let handle = self?.handle else { return }
            _ = try? LoomToolRequest.run("mock", ["handle": handle.id, "action": "cancel", "token": token])
        }
    }

    private func enqueue(_ action: String, _ fields: [String: Any], work: @escaping () -> Void) -> UInt64? {
        guard let handle else { return nil }
        let request = fields.merging(["handle": handle.id, "action": action]) { _, new in new }
        guard let data = try? LoomToolRequest.run("mock", request),
              let token = UInt64(String(decoding: data, as: UTF8.self)) else { return nil }
        callbacks[token] = work
        return token
    }

    func advance(_ milliseconds: Double, settle: () -> Void) throws {
        guard let handle else { throw LoomBridgeError.failed }
        _ = try LoomToolRequest.run("mock", ["handle": handle.id, "action": "advanceStart", "ms": Value.double(milliseconds).json])
        while true {
            let data = try LoomToolRequest.run("mock", ["handle": handle.id, "action": "advanceNext"])
            guard case let .record(step)? = LoomJSON.decodeUTF8(data, maxBytes: 4096, maxNodes: 32, maxDepth: 4) else { throw LoomBridgeError.failed }
            time = step["time"]?.asDouble ?? time
            if step["done"] == .bool(true) { break }
            guard let token = step["token"]?.asInt else { throw LoomBridgeError.failed }
            let key = UInt64(bitPattern: Int64(token))
            let work = step["repeating"] == .bool(true) ? callbacks[key] : callbacks.removeValue(forKey: key)
            work?()
            settle()
        }
    }
}
