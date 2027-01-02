import Foundation
import LoomCore
import LoomCoreAnimation

public final class Clock {
    private final class Entry {
        var due: Double
        let order: Int
        var work: (() -> Void)?

        init(_ due: Double, _ order: Int, _ work: @escaping () -> Void) {
            self.due = due
            self.order = order
            self.work = work
        }
    }

    private static let longestFrame = 0.1
    public var uptime: () -> Double = { Shot.uptime }
    public private(set) var advanced = 0.0
    private var advancedAt: Double?, origin: Double?, startedAt = 0.0
    @_spi(PixelProof) public func useRecordedTime() { (origin, uptime) = (0, { 0 }) }
    var usesRecordedTime: Bool { origin == 0 }
    var mediaOffset: Double { origin ?? max(1, uptime() - advanced) }
    var media: Double { mediaOffset + now }
    public var now: Double { advanced + (advancedAt.map { uptime() - $0 } ?? 0) }
    var elapsed: Double { now - startedAt }
    private var entries: [Entry] = []
    private var order = 0
    let frames = LoomFrameClockRegistry()
    var worked: (() -> Void)?

    public init(runs: Bool = false) {
        if runs { advance(to: 0) }
    }

    var next: Double? {
        entries.removeAll { $0.work == nil }
        return [entries.map(\.due).min(), frames.nextTick(after: advanced)].compactMap { $0 }.min()
    }

    @discardableResult
    public func schedule(_ delay: Double, _ work: @escaping () -> Void) -> () -> Void {
        let entry = add(at: now + max(0, delay), work)
        return { [weak entry] in entry?.work = nil }
    }

    private func add(at due: Double, _ work: @escaping () -> Void) -> Entry {
        order += 1
        let entry = Entry(due, order, work)
        entries.append(entry)
        return entry
    }

    func advance(to time: Double, resumingFrames: Bool = false, with root: Clock? = nil, holdsTimers: Bool = false, joining: Bool = false) {
        let time = max(advanced, time)
        if resumingFrames { frames.pause(for: time - advanced) }
        if advancedAt == nil {
            let joins = joining || (root ?? self) !== self
            if joins || !holdsTimers { startedAt = time - advanced }
            if joins { entries.forEach { $0.due += startedAt } }
        }
        (advanced, advancedAt) = (time, uptime())
        origin = (root ?? self).mediaOffset
        let due = entries.filter { $0.due <= advanced }.sorted { ($0.due, $0.order) < ($1.due, $1.order) }
        entries.removeAll { $0.due <= advanced }
        frames.deliver(at: advanced)
        for entry in due { entry.work?() }
        if !due.isEmpty { worked?() }
    }

    public func install(in libraries: LoomLibraries, for document: Document) -> LoomLibraries {
        guard document.functions.contains("time.media") else { return libraries }
        let result = LoomLibraries().merged(with: libraries)
        result.implement("time.media") { [weak self] _ in self.map { .double($0.media) } ?? .null }
        return result
    }

    func timer(_ kind: LoomTimerKind, _ seconds: Double, _ fire: @escaping () -> Void) -> () -> Void {
        guard kind == .every else { return schedule(seconds, fire) }
        let interval = max(0.01, seconds)
        weak var next: Entry?
        var stopped = false
        func arm(at due: Double) {
            next = add(at: due) { [self] in
                let due = next?.due ?? due, late = now - due, passed = Int(late / interval) + 1
                arm(at: due + Double(passed) * interval)
                for _ in 0..<(late > Self.longestFrame ? 1 : passed) where !stopped { fire() }
            }
        }
        arm(at: now + interval)
        return {
            stopped = true
            next?.work = nil
        }
    }
}
