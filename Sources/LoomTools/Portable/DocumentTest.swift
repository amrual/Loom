import CLoomBridge
import LoomBridge
import Foundation
import LoomCompiler
@_spi(LoomTools) import LoomCore
@_spi(LoomTools) import LoomUI

final class LoomTestState {
    let scenario: LoomScenario
    let mocks: LoomMockSession
    private(set) var events: [LoomMockSession.Call] = []

    init(_ scenario: LoomScenario, for document: Document, registry: LoomLibraries, recordCalls: Bool = true) throws {
        self.scenario = scenario
        mocks = LoomMockSession(recordCalls: recordCalls)
        try scenario.validate(document: document, registry: registry)
    }

    func libraries(_ registry: LoomLibraries, for document: Document) -> LoomLibraries {
        mocks.libraries(registry, document: document, responses: scenario.libraries)
    }

    func size(for document: Document) -> CGSize {
        func dimension(_ name: String, _ override: Double?, fallback: Double) -> Double {
            if let override { return override }
            if let value = document.meta[name]?.asDouble, (1...2048).contains(value) { return value }
            return fallback
        }
        return CGSize(width: dimension("width", scenario.width, fallback: 400), height: dimension("height", scenario.height, fallback: 700))
    }

    func installClocks(on runtime: LoomRustSession) {
        runtime.developerTimerClock = { [weak self] kind, seconds, fire in
            self?.mocks.scheduleTimer(kind, seconds: seconds, fire: fire)
        }
        runtime.developerAwaitClock = { [weak self] seconds, expire in
            self?.mocks.scheduleTimer(.after, seconds: seconds, fire: expire)
        }
    }

    static func disableTimers(on runtime: LoomRustSession) {
        runtime.developerTimerClock = { _, _, _ in nil }
        runtime.developerAwaitClock = { _, _ in nil }
    }

    static func stubActions(in libraries: LoomLibraries, for document: Document, registry: LoomLibraries) {
        for name in document.functions where registry.functions(named: name).contains(where: { $0.kind == .action }) {
            libraries.implementAction(name) { _, _ in }
        }
    }

    func record(_ event: String, _ arguments: [Value]) {
        events.append((event, arguments))
    }
}

extension LoomDeveloperSession {
    func playScenario() throws {
        try test.mocks.advance(0, settle: settle)
        for action in test.scenario.actions { try execute(action) }
        try checkRuntime()
    }

    private var functionNames: Set<String> {
        Set((runtime.document.symbols?.documentFunctions ?? [:]).keys)
    }

    private func expectationValue(_ expression: LoomFixtureExpression) throws -> Value {
        let functions = functionNames
        let value = try expression.evaluate(functions: functions, resolve: resolve)
        if !value.isTruthy {
            let reason = (try? expression.failure(functions: functions, resolve: resolve)) ?? "\(expression.source) is \(value.text)"
            throw LoomToolError("expectation failed: \(reason)")
        }
        return value
    }

    func execute(_ action: Value) throws {
        let data = try LoomToolRequest.send(3, LoomRustPacket(.list([.string("action"), action])).bytes)
        guard case let .record(plan)? = LoomJSON.decodeUTF8(data, maxBytes: 1 << 24, maxNodes: 1 << 20, maxDepth: 48),
              let command = plan["command"]?.asString else { throw LoomBridgeError.failed }
        let id = plan["id"]?.asString ?? ""
        let text = plan["text"]?.asString ?? ""
        let number = plan["number"]?.asDouble ?? 0
        let issue = plan["issue"]?.asString
        let point = plan["point"]?.asList.flatMap { $0.count == 2 ? CGPoint(x: $0[0].asDouble ?? 0, y: $0[1].asDouble ?? 0) : nil }
        func existing() throws -> Element {
            let target = element(id)
            let reason: String?
            switch command {
            case "tap": reason = target.flatMap(tapProblem)
            case "type", "menu", "focus", "select": reason = target.flatMap(hiddenReason)
            default: reason = nil
            }
            let repeats = reason != nil && (command == "tap" || command == "type") ? try listed(id).count : 0
            let packet = LoomRustPacket(.list([
                .string(command), .string(id), .int(target.map { Int($0.kind.rawValue) } ?? -1),
                .bool(target?.style.secretField.isEmpty == false), .bool(target?.style.disabled == true),
                reason.map(Value.string) ?? .null, .int(repeats), issue.map(Value.string) ?? .null,
                .double(number), .int(target?.style.steps.asList?.count ?? 0),
                .string(plan["selectText"]?.asString ?? "")
            ]))
            _ = try LoomToolRequest.send(3, packet.bytes)
            guard let target else { throw LoomBridgeError.failed }
            return target
        }
        switch command {
        case "set":
            try set(plan["set"]?.fixtureFields ?? [:])
        case "tap":
            let element = try existing()
            guard view.automationTap(element, at: point) else { throw LoomToolError("cannot tap #\(id)") }
        case "type":
            let element = try existing()
            guard view.automationType(text, into: element) else {
                throw LoomToolError("cannot type into #\(id): it has no text: $binding or onChange, or its secret field is not on screen")
            }
        case "menu":
            let element = try existing()
            guard try openMenu(of: element, at: point) else { throw LoomToolError("cannot open the menu of #\(id): neither it nor a view around it has .onMenu { … }") }
        case "focus":
            try focus(on: existing())
        case "key":
            guard try press(id) else { throw LoomToolError("unsupported key \(id)") }
        case "scroll":
            guard let scroll = try plan["first"] == .bool(true) ? listed().first : element(id), scroll.kind.isScroll else {
                throw LoomToolError("no matching scroll element")
            }
            if let issue { throw LoomToolError(issue) }
            self.scroll(scroll, by: number - (plan["absolute"] == .bool(true) ? Double(scroll.scrollPosition) : 0))
        case "swipe":
            let element = try existing()
            let rows: [UInt64] = try planned(id, .string(text), on: element)
            let row = projected(rows).first ?? element
            guard let action = row.style.onReveal else { throw LoomBridgeError.failed }
            runtime.perform(action: action, on: row, arguments: [.string(text)])
        case "select":
            let element = try existing()
            guard try select(Int(number), in: element) else { throw LoomToolError("cannot select in #\(id): it is disabled or busy") }
        case "move":
            let event: [Int] = try planned(id, .int(Int(number)), on: existing())
            if !event.isEmpty, runtime.deliver(event.map(Value.int)) == nil { throw LoomToolError("cannot move #\(id): the loop refused the move") }
        case "handle":
            guard runtime.handle(id, plan["args"]?.asList ?? []) else { throw LoomToolError("unknown handler \(id)") }
        case "advance":
            try test.mocks.advance(number, settle: settle)
        case "expect":
            if let source = plan["expression"]?.asString { _ = try expectationValue(LoomFixtureExpression.parse(source)) }
        case "expectEvent", "expectCall":
            let source = command == "expectEvent" ? test.events : test.mocks.calls
            let arguments = plan["expectArgs"]?.asList
            let matched = source.filter { $0.name == id && (arguments == nil || $0.arguments == arguments) }
            var request: [String: Any] = ["name": id, "expectation": command, "count": matched.count]
            if let expected = plan["expected"]?.asInt { request["expected"] = expected }
            _ = try LoomToolRequest.run("step", request)
        default:
            throw LoomToolError("unhandled test command \(command)")
        }
        settle()
        try test.mocks.advance(0, settle: settle)
        try checkRuntime()
    }

    private func planned<Reply: Decodable>(_ id: String, _ argument: Value, on element: Element?) throws -> [Reply] {
        guard let page = runtime.handle else { throw LoomBridgeError.failed }
        let instance = element.flatMap(instance).map { Value.int(Int(truncatingIfNeeded: $0)) } ?? .null
        let reply = try page.use { try LoomToolRequest.send(7, LoomRustPacket(.list([.int(Int(truncatingIfNeeded: $0)), .string(id), instance, argument])).bytes) }
        return try JSONDecoder().decode([Reply].self, from: reply)
    }

    func set(_ values: [String: Value]) throws {
        for (name, value) in values.sorted(by: { $0.key < $1.key }) {
            guard let slot = runtime.document.slot(named: name) else { throw LoomToolError("unknown state slot \(name)") }
            runtime.set(slot: slot, value)
        }
        update()
    }

    private func checkRuntime() throws {
        if let error = test.mocks.errors.first { throw LoomToolError(error) }
        if let exceeded = runtime.exceeded { throw LoomToolError(exceeded) }
    }

    private func listed(_ id: String? = nil) throws -> [Element] {
        let instances: [UInt64] = try planned(id ?? "", .bool(id == nil), on: nil)
        return projected(instances)
    }

    func firstScrollable() -> Element? {
        (try? listed())?.first { $0.kind == .scroll && $0.furthestScrollOffset > 0 && view.automationVisible($0) }
    }

    private func call(_ name: String, _ values: [Value]) throws -> Value {
        let document = runtime.document
        let function = document.symbols?.documentFunctions[name]
        var request: [String: Any] = ["name": name, "count": values.count]
        switch function {
        case let .pure(_, arity):
            request["function"] = "pure"
            request["arity"] = arity
        case let .action(async): request["function"] = async ? "async" : "action"
        case .higherOrder: request["function"] = "higherOrder"
        case nil: request["function"] = document.handlers.contains(where: { $0.name == name }) ? "handler" : "unknown"
        }
        _ = try LoomToolRequest.run("step", request)
        guard case let .pure(index, _) = function, let value = runtime.developerCall(function: index, arguments: values) else {
            throw LoomToolError("\(name) could not run in this test")
        }
        return value
    }

    private func resolve(_ name: String, _ values: [Value]) throws -> Value {
        if name == "imageSize", functionNames.contains(name) { return try call(name, values) }
        guard ["call", "imageSize", "state", "element"].contains(name) else { return try call(name, values) }
        let packet = LoomRustPacket(.list([.bool(false), .string(name), .list(values), .record([:])]))
        let id = String(decoding: try LoomToolRequest.send(3, packet.bytes), as: UTF8.self)
        switch name {
        case "call": return try call(id, values.last?.asList ?? [])
        case "imageSize": return values.first?.asString.map(runtime.imageSizeValue) ?? .null
        case "state":
            guard let value = runtime.value(of: id) else { throw LoomToolError("unknown state slot \(id)") }
            return value
        case "element":
            guard let element = element(id) else { return .record(["exists": .bool(false), "visible": .bool(false)]) }
            let frame = frame(of: element)
            var texts: [String] = []
            func text(_ element: Element) {
                if !element.style.hidden, !element.style.text.isEmpty { texts.append(element.style.text) }
            }
            text(element)
            if texts.isEmpty { element.forEachDescendant(text) }
            return .record(["exists": .bool(true), "visible": .bool(view.automationVisible(element)),
                            "disabled": .bool(element.style.disabled), "text": .string(texts.joined(separator: " ")),
                            "frame": .record(["x": .double(frame.minX), "y": .double(frame.minY),
                                              "width": .double(frame.width), "height": .double(frame.height)]),
                            "scrollOffset": .double(element.scrollPosition)])
        default:
            throw LoomToolError("unknown expectation function \(name)")
        }
    }
}
