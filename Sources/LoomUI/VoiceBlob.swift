import LoomCore

@_spi(LoomBench) public enum SnapshotReplay {
    static let queue = ReplayQueue()
    static var time: Double? { queue.time }
    static var now: Double { time ?? LoomHostClock.now }

    public static func begin(_ seed: UInt64) { queue.begin() }

    public static func advance(_ now: Double) { queue.advance(to: now) }

    public static func end() { queue.end() }
}
