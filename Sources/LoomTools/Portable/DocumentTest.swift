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
        events.append((event, arguments, .int(mocks.calls.filter { $0.kind == "action" || $0.kind == "async" }.count), "event"))
    }
}

struct FixtureArgs {
    let name: String
    let positional: [Value]
    let named: [String: Value]

    init(_ name: String, _ positional: [Value] = [], named: [String: Value] = [:]) {
        self.name = name
        self.positional = positional
        self.named = named
    }

    func identifier(setup: Bool = false) throws -> String {
        let packet = LoomRustPacket(.list([.bool(setup), .string(name), .list(positional), .record(named)]))
        return String(decoding: try LoomToolRequest.send(3, packet.bytes), as: UTF8.self)
    }

    struct Plan: Decodable {
        let id, text: String
        let first, absolute: Bool
        let number: Double
        let point: CGPoint?
        let issue: String?

        func checkTarget() throws {
            if let issue { throw LoomToolError(issue) }
        }
    }

    func plan() throws -> Plan {
        let packet = LoomRustPacket(.list([.string(name), .list(positional), .record(named)]))
        return try JSONDecoder().decode(Plan.self, from: LoomToolRequest.send(3, packet.bytes))
    }
}

extension LoomDeveloperSession {
    func playScenario() throws {
        try test.mocks.advance(0, settle: settle)
        for action in test.scenario.actions { try execute(action) }
        try checkRuntime()
    }

    func execute(_ action: Value) throws {
        guard let fields = action.fixtureFields, fields.count == 1, let (name, value) = fields.first else {
            throw LoomToolError("each scenario action must contain one command")
        }
        let args: FixtureArgs
        if name == "expect", case let .string(source) = value {
            args = FixtureArgs(name, [try expectationValue(LoomFixtureExpression.parse(source))])
        } else if name == "set", let values = value.fixtureFields {
            args = FixtureArgs(name, named: values)
        } else if name == "handle", let fields = value.fixtureFields {
            guard let handler = fields["name"], Set(fields.keys).isSubset(of: ["name", "args"]) else {
                throw LoomToolError("a handle action is {\"handle\": \"name\"} or {\"handle\": {\"name\": \"name\", \"args\": […]}}")
            }
            args = FixtureArgs(name, [handler], named: fields["args"].map { ["args": $0] } ?? [:])
        } else {
            args = FixtureArgs(name, value.asList ?? [value])
        }
        try execute(args)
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

    func execute(_ args: FixtureArgs) throws {
        let plan = try args.plan()
        let id = plan.id
        func existing() throws -> Element {
            let target = element(id)
            let reason: String?
            switch args.name {
            case "tap": reason = target.flatMap(view.automationTapProblem)
            case "type", "menu", "focus", "select": reason = target.flatMap(view.automationHiddenReason)
            default: reason = nil
            }
            let repeats = reason != nil && (args.name == "tap" || args.name == "type") ? try listed(id).count : 0
            let packet = LoomRustPacket(.list([
                .string(args.name), .string(id), .int(target.map { Int($0.kind.rawValue) } ?? -1),
                .bool(target?.style.secretField.isEmpty == false), .bool(target?.style.disabled == true),
                reason.map(Value.string) ?? .null, .int(repeats), plan.issue.map(Value.string) ?? .null,
                .double(plan.number), .int(target?.style.steps.asList?.count ?? 0),
                .string(args.name == "select" ? args.positional[1].text : "")
            ]))
            _ = try LoomToolRequest.send(3, packet.bytes)
            guard let target else { throw LoomBridgeError.failed }
            return target
        }
        switch args.name {
        case "set":
            try set(args.named)
        case "tap":
            let element = try existing()
            guard view.automationTap(element, at: plan.point) else { throw LoomToolError("cannot tap #\(id)") }
        case "type":
            let element = try existing()
            guard view.automationType(plan.text, into: element) else {
                throw LoomToolError("cannot type into #\(id): it has no text: $binding or onChange, or its secret field is not on screen")
            }
        case "menu":
            let element = try existing()
            guard try openMenu(of: element, at: plan.point) else { throw LoomToolError("cannot open the menu of #\(id): neither it nor a view around it has .onMenu { … }") }
        case "focus":
            try focus(on: existing())
        case "key":
            guard try press(id) else { throw LoomToolError("unsupported key \(id)") }
        case "scroll":
            guard let scroll = try plan.first ? listed().first : element(id), scroll.kind.isScroll else {
                throw LoomToolError("no matching scroll element")
            }
            try plan.checkTarget()
            self.scroll(scroll, by: plan.number - (plan.absolute ? Double(scroll.scrollPosition) : 0))
        case "swipe":
            let option = plan.text
            let element = try existing()
            let rows: [UInt64] = try planned(id, .string(option), on: element)
            let row = rows.first.flatMap { runtime.projectedElement(instance: $0) } ?? element
            guard let action = row.style.onReveal else { throw LoomBridgeError.failed }
            runtime.perform(action: action, on: row, arguments: [.string(option)])
        case "select":
            let element = try existing()
            guard try select(Int(plan.number), in: element) else { throw LoomToolError("cannot select in #\(id): it is disabled or busy") }
        case "move":
            let event: [Int] = try planned(id, .int(Int(plan.number)), on: existing())
            if !event.isEmpty, runtime.deliver(event.map(Value.int)) == nil { throw LoomToolError("cannot move #\(id): the loop refused the move") }
        case "handle":
            guard runtime.handle(id, args.named["args"]?.asList ?? []) else { throw LoomToolError("unknown handler \(id)") }
        case "advance":
            try test.mocks.advance(plan.number, settle: settle)
        case "expect":
            guard args.positional[0].isTruthy else { throw LoomToolError("expectation failed (got \(args.positional[0].text))") }
        case "expectEvent", "expectCall":
            let source = args.name == "expectEvent" ? test.events : test.mocks.calls
            let arguments = args.named["args"]?.asList
            let matched = source.filter { $0.name == id && (arguments == nil || $0.arguments == arguments) }
            var request: [String: Any] = ["name": id, "expectation": args.name, "count": matched.count]
            if case let .int(expected) = args.named["count"] ?? .int(1) { request["expected"] = expected }
            _ = try LoomToolRequest.run("step", request)
        default:
            throw LoomToolError("unhandled test command \(args.name)")
        }
        settle()
        try test.mocks.advance(0, settle: settle)
        try checkRuntime()
    }

    private func planned<Reply: Decodable>(_ id: String, _ argument: Value, on element: Element?) throws -> [Reply] {
        guard let page = runtime.handle else { throw LoomBridgeError.failed }
        let instance = element.flatMap(runtime.projectedInstance).map { Value.int(Int(truncatingIfNeeded: $0)) } ?? .null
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
        return instances.compactMap { runtime.projectedElement(instance: $0) }
    }

    func firstScrollable() -> Element? {
        (try? listed())?.first { $0.kind == .scroll && $0.furthestScrollOffset > 0 && view.automationVisible($0) }
    }

    private func frame(of element: Element) -> CGRect {
        var paths: [ObjectIdentifier: [Value]] = [:]
        guard let path = runtime.pagePath(to: element, &paths), var reply = runtime.handle?.observe([.string("frame"), .list(path)]),
              let frame = reply.rect(), reply.isAtEnd else { return LoomFocusTraversal.absoluteFrame(element) }
        return frame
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
        let id = try FixtureArgs(name, values).identifier()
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
