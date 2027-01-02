public struct LoomControlKeyframeStep: Equatable {
    public var values: [String: Double]?
    public var events: [LoomKeyframeEvent] = []
}

public struct LoomControlKeyframeTimeline {
    public let keyframes: LoomKeyframes
    private let start: Double
    private let paramOrder: [(String, [Double])]
    private var fired = 0
    private var delivered: [Double]?
    public private(set) var finished = false

    public init(_ k: LoomKeyframes, start: Double) {
        keyframes = k
        self.start = start
        paramOrder = k.params.map { ($0.key, $0.value) }
    }

    public mutating func redeliver() {
        delivered = nil
    }

    public mutating func step(at now: Double, reduced: Bool) -> LoomControlKeyframeStep {
        let k = keyframes
        let flags = (k.autoreverse ? 1 : 0) | (reduced ? 2 : 0) | (finished ? 4 : 0)
        let params: [Value] = paramOrder.map { .list([.string($0.0), .list($0.1.map(Value.double))]) }
        let args: [Value] = [
            .string("controlStep"),
            .double(start), .double(now), .double(k.duration), .double(Double(k.repeatCount)), .double(k.offset),
            .int(flags), .int(fired),
            .list((k.times ?? []).map(Value.double)),
            k.timing.value,
            .list((k.curves ?? []).map(\.value)),
            .list(params),
            .list(k.events.map { .double($0.at) }),
            delivered.map { .list($0.map(Value.double)) } ?? .null,
        ]
        guard var reader = LoomRustReader.frames(.list(args)),
              let done = reader.byte(),
              let nextFired = reader.count(),
              let eventCount = reader.count(),
              let hasValues = reader.byte() else { return LoomControlKeyframeStep() }
        let startEvent = fired
        finished = done != 0
        fired = nextFired
        var result = LoomControlKeyframeStep()
        if eventCount > 0, startEvent + eventCount <= k.events.count {
            result.events = Array(k.events[startEvent ..< startEvent + eventCount])
        }
        if hasValues != 0, let values = reader.frameNumbers(), values.count == paramOrder.count {
            delivered = values
            result.values = Dictionary(uniqueKeysWithValues: zip(paramOrder.map(\.0), values))
        }
        return result
    }
}
