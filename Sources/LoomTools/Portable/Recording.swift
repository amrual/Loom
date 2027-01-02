import CLoomBridge
import Foundation
import LoomBridge
@_spi(LoomTools) import LoomCore

public final class LoomRecordingTrace<Scroll> {
    public struct Frame {
        public let size: CGSize
        public let slots: [Value]
        public let scroll: Scroll?
        public let events: [Value]
    }

    @_spi(LoomDesktop) public static var snapshotRowLimit: Int { 513 }
    @_spi(LoomDesktop) public static var detailTreeLimit: Int { 80 }
    @_spi(LoomDesktop) public static var detailTreeTokens: Int { 2400 }

    public let document: Document
    public let live: Bool
    private let clock: () -> Double
    private let handle: LoomBridgeObject
    private weak var runtime: LoomRustSession?
    private var scrolls = [Scroll?]()

    public var frames: [Frame] {
        guard let list = (try? decode("frames"))?.asList else { return [] }
        return list.enumerated().map { index, item in
            let fields = item.fixtureFields ?? [:]
            return Frame(size: CGSize(width: fields["width"]?.asDouble ?? 0, height: fields["height"]?.asDouble ?? 0),
                         slots: fields["slots"]?.asList ?? [], scroll: index < scrolls.count ? scrolls[index] : nil,
                         events: fields["events"]?.asList ?? [])
        }
    }

    public init(document: Document, seconds: Int, live: Bool, clock: @escaping () -> Double = { ProcessInfo.processInfo.systemUptime }) throws {
        let body = try Array(JSONSerialization.data(withJSONObject: [
            "action": "recordingOpen", "seconds": seconds, "sensitive": document.meta["sensitive"]?.isTruthy == true,
            "secretSlots": !document.secretSlots.isEmpty, "live": live, "slotNames": document.state.map(\.name),
        ]))
        guard let handle = try? LoomBridgeObject(loom_cli_request(5, body, body.count)) else {
            throw LoomToolError("Recording requires a non-sensitive screen and a duration of 1 to 60 seconds")
        }
        (self.document, self.live, self.clock, self.handle) = (document, live, clock, handle)
    }

    private func call(_ action: String, _ fields: [String: Any] = [:]) throws -> Data {
        var request = fields
        request["handle"] = handle.id
        request["action"] = action
        return try LoomToolRequest.run("recording", request)
    }

    private func decode(_ action: String, _ fields: [String: Any] = [:]) throws -> Value {
        guard let value = LoomJSON.decodeUTF8(try call(action, fields), maxBytes: 128 << 20, maxNodes: 2_000_000, maxDepth: 48) else {
            throw LoomToolError("Invalid recording response")
        }
        return value
    }

    public func attach(to runtime: LoomRustSession) throws {
        guard runtime.traceInput == nil, runtime.secretSlots.isEmpty, !runtime.hiddenFields.any else {
            throw LoomToolError("Cannot record a secure or already recorded view")
        }
        guard runtime.document == document else { throw LoomToolError("Recording document changed") }
        self.runtime = runtime
        runtime.traceInput = { [weak self] kind, name, arguments in
            _ = try? self?.call("event", ["kind": kind, "name": name, "arguments": arguments.map(\.json)])
        }
    }

    public func isAttached(to candidate: LoomRustSession) -> Bool { runtime === candidate }

    public func detach() {
        runtime?.traceInput = nil
        runtime = nil
        _ = try? call("detach")
    }

    public func reset() {
        detach()
        scrolls.removeAll()
        _ = try? call("reset")
    }

    deinit { detach() }

    public func capture(size: CGSize, slots: [Value], scroll: Scroll?, scrollKey: Value?, rows: [[String: Any]]) {
        if let runtime, runtime.hiddenFields.any { return reset() }
        let now = clock()
        let fields: [String: Any] = [
            "time": now.isFinite ? now : 0,
            "size": [size.width.isFinite ? Double(size.width) : 0, size.height.isFinite ? Double(size.height) : 0],
            "slots": slots.map(\.json), "scrollKey": scrollKey?.json ?? NSNull(), "rows": rows,
        ]
        guard let result = (try? decode("capture", fields))?.fixtureFields else { return }
        let evicted = min(scrolls.count, max(0, result["evicted"]?.asInt ?? 0))
        if evicted > 0 { scrolls.removeFirst(evicted) }
        if result["stored"]?.isTruthy == true { scrolls.append(scroll) }
    }

    public func summary(recording: Bool) -> [String: Any] {
        (try? JSONSerialization.jsonObject(with: call("summary", ["recording": recording])) as? [String: Any]) ?? [:]
    }

    public func export(to directory: URL? = nil) throws -> String {
        let folder = try directory ?? FileManager.default.url(for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
            .appendingPathComponent("Loom/Recordings", isDirectory: true)
        return try JSONDecoder().decode(String.self, from: call("export", ["directory": folder.path]))
    }

    public func replay(index: Int? = nil, direction: String? = nil, element: String? = nil, anonymize: Bool = false, recording: Bool,
                       render: (Frame, [String: Value]) throws -> (snapshotRows: [[String: Any]], detailTree: [[String: Any]])) throws -> [String: Any] {
        var beginFields: [String: Any] = [:]
        if let index { beginFields["index"] = index }
        if let direction { beginFields["direction"] = direction }
        let begin = try decode("replayBegin", beginFields).fixtureFields ?? [:]
        guard let step = begin["step"]?.asInt else { throw LoomToolError("Invalid recording step") }
        let frame = Frame(size: CGSize(width: begin["width"]?.asDouble ?? 0, height: begin["height"]?.asDouble ?? 0),
                          slots: begin["slots"]?.asList ?? [], scroll: step >= 0 && step < scrolls.count ? scrolls[step] : nil,
                          events: begin["events"]?.asList ?? [])
        let rendered = try render(frame, begin["state"]?.fixtureFields ?? [:])
        let data = try call("replayFinish", ["step": step, "anonymize": anonymize, "recording": recording,
                                             "snapshotRows": rendered.snapshotRows, "detailTree": rendered.detailTree])
        return (try JSONSerialization.jsonObject(with: data) as? [String: Any]) ?? [:]
    }
}
