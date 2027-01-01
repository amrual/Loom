import CLoomBridge

public enum LoomBridgeError: Error {
    case refused, failed
}

public enum LoomPageFailure: UInt32, Error {
    public var isLimit: Bool { rawValue >= Self.timerLimit.rawValue }
    case absent = 1, busy, stale, ambiguous, invalid, unavailable, pending, timerLimit, frameLimit, timeLimit, elementLimit, actionLimit, expressionLimit, arenaLimit, stateLimit
}

public final class LoomBridgeObject: Sendable {
    public let id: UInt64

    public init(_ answer: LoomBridgeAnswer) throws {
        if answer.state == LOOM_BRIDGE_REFUSED, let reason = LoomPageFailure(rawValue: answer.reason) { throw reason }
        guard answer.state == LOOM_BRIDGE_DONE else { throw answer.state == LOOM_BRIDGE_REFUSED ? LoomBridgeError.refused : .failed }
        guard answer.reason == 0, answer.length >= 0, answer.id != 0 || answer.length == 0 else { throw LoomBridgeError.failed }
        id = answer.id
    }

    deinit { _ = loom_bridge_free(id) }

    @inlinable
    public func use<R>(_ call: (UInt64) throws -> R) rethrows -> R { try withExtendedLifetime(self) { try call(id) } }
}

extension LoomBridgeAnswer {
    public init(id: UInt64, length: Int, state: UInt32) { self.init(id: id, length: length, state: state, reason: 0) }

    public func bytes() throws -> [UInt8] {
        if id == 0, length == 0, state == LOOM_BRIDGE_DONE, reason == 0 { return [] }
        let kept = try LoomBridgeObject(self)
        var bytes = [UInt8](repeating: 0, count: length)
        guard withExtendedLifetime(kept, { loom_bridge_read(kept.id, &bytes, bytes.count) }) else { throw LoomBridgeError.failed }
        return bytes
    }

    public func numbers() throws -> [UInt32] {
        let raw = try bytes()
        return stride(from: 0, to: raw.count / 4 * 4, by: 4).map { at in
            let low = UInt32(raw[at]) | UInt32(raw[at + 1]) << 8
            let high = UInt32(raw[at + 2]) | UInt32(raw[at + 3]) << 8
            return low | high << 16
        }
    }
}
