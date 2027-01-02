public struct LoomMediaSource: Equatable {
    public static let dataMarker = "data"

    public let kind: String
    public let name: String
    public let isData: Bool
    public let flags: [String]
    public let loop: Bool
    public let once: Bool
    public let still: Bool
    public let last: Bool
    public let playing: Bool
    public let autoplay: Bool
    public let from: Int?
    public let to: Int?
    public let replay: String?
    public let frameTriggers: [Int]

    public init?(_ source: String) {
        guard var reader = loomPageAsk([.string("mediaSource"), .string(source)]),
              reader.byte() == 1,
              let kind = reader.text(), let name = reader.text(), let bits = reader.byte(),
              let flags = reader.items({ $0.text() }),
              let hasFrom = reader.byte() else { return nil }
        let from = hasFrom == 1 ? reader.integer(8).map(Int.init) : nil
        guard let hasTo = reader.byte() else { return nil }
        let to = hasTo == 1 ? reader.integer(8).map(Int.init) : nil
        guard let hasReplay = reader.byte() else { return nil }
        let replay = hasReplay == 1 ? reader.text() : nil
        guard let triggers = reader.items({ $0.integer(8).map(Int.init) }) else { return nil }
        self.kind = kind
        self.name = name
        isData = bits & 1 != 0
        self.flags = flags
        loop = bits & 2 != 0
        once = bits & 4 != 0
        still = bits & 8 != 0
        last = bits & 16 != 0
        playing = bits & 32 != 0
        autoplay = bits & 64 != 0
        self.from = from
        self.to = to
        self.replay = replay
        frameTriggers = triggers
    }

    public var dataID: String? { isData ? name : nil }

    public var identity: String { isData ? "\(kind):\(Self.dataMarker):\(name)" : "\(kind):\(name)" }
}

public enum LoomMediaPlaybackEvent {
    public static func ended(frame: Int) -> Value { .record(["event": .string("end"), "frame": .int(frame)]) }
    public static func looped(frame: Int) -> Value { .record(["event": .string("loop"), "frame": .int(frame)]) }
    public static func reached(frame: Int) -> Value { .record(["event": .string("frame"), "frame": .int(frame)]) }
    public static func failed() -> Value { .record(["event": .string("failed")]) }
    public static func loaded(frames: Int) -> Value { .record(["event": .string("load"), "frames": .int(frames)]) }
}
