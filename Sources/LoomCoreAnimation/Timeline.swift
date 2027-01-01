import CLoomBridge
import LoomBridge

package protocol LoomPlayedLayer: AnyObject {
    var room: Int { get }
    func show(_ words: ArraySlice<UInt64>)
}

package extension [UInt64] {
    mutating func append(_ numbers: (Double, Double, Double, Double)) {
        append(numbers.0.bitPattern)
        append(numbers.1.bitPattern)
        append(numbers.2.bitPattern)
        append(numbers.3.bitPattern)
    }

    mutating func append(_ timing: LoomAnimationTiming) {
        let head: UInt64, parameters: (Double, Double, Double, Double)
        switch timing.kind {
        case let .timing(name):
            head = UInt64(LoomAnimationTiming.presetIndex(name)) << 16
            parameters = (0, 0, 0, 0)
        case let .spring(mass, stiffness, damping, springDuration): (head, parameters) = (1, (mass, stiffness, damping, springDuration))
        case let .bezier(a, b, c, d): (head, parameters) = (2, (a, b, c, d))
        }
        append(head | (timing.hasFiniteParameters ? 1 << 8 : 0))
        append(parameters)
        append(timing.duration.bitPattern)
        append(timing.delay.bitPattern)
    }
}

package final class Clock {
    private var clock: LoomBridgeObject?
    package var clockHandle: UInt64 { clock?.id ?? 0 }
    private var slots = 0
    private var completions: [UInt64: (Bool) -> Void] = [:]
    private var reply: [UInt64] = [0, 0, 0]
    private var tick: [UInt64] = [2, 0, 0]
    private var delivering = false
    private var pending: [() -> Void] = []
    private struct Held { weak var layer: LoomPlayedLayer?; let room: Int }
    private var layers: [UInt64: Held] = [:]
    private var next = Double.infinity
    private var newest: UInt64 = 1 << 63

    package init() {}

    package var hasAnimations: Bool { reply[0] != 0 }

    private func index(_ place: UInt64) -> Int { Int(place & 0xffff_ffff) }

    package subscript(place: UInt64) -> (positionX: Double, positionY: Double, opacity: Double) {
        let i = 3 + 3 * index(place)
        return (Double(bitPattern: reply[i]), Double(bitPattern: reply[i + 1]), Double(bitPattern: reply[i + 2]))
    }

    package func open(x: Double = 0, y: Double = 0, opacity: Double = 1) -> UInt64 {
        step([0, x.bitPattern, y.bitPattern, opacity.bitPattern])
        slots = max(slots, index(reply[1]) + 1)
        return reply[1]
    }

    package func remove(_ place: UInt64) {
        step([1, place])
        finish(removing: true)
    }

    package func move(_ place: UInt64, at time: Double, _ timing: LoomAnimationTiming, opacity: Double?, done: @escaping (Bool) -> Void) {
        var words: [UInt64] = [2, time.bitPattern, opacity == nil ? 2 : 1]
        words.reserveCapacity(opacity == nil ? 27 : 15)
        let axis: UInt64 = opacity != nil ? 2 : self[place].positionX != 0 ? 0 : 1
        if opacity == nil {
            words += [place, 1 - axis, 0, 0, 1]
            words.append(timing)
        }
        let token = place + 1
        words += [place, axis, (opacity ?? 0).bitPattern, token, 1]
        words.append(timing)
        completions[token] = done
        commit(words)
    }

    package func run() -> UInt64 {
        newest += 1
        return newest
    }

    package func play(_ words: [UInt64], _ id: UInt64, on layer: LoomPlayedLayer, done: ((Bool) -> Void)?) {
        if let done { completions[id] = done }
        step(words, room: layer.room)
        layers[reply[1]] = Held(layer: layer, room: layer.room)
        report()
    }

    package func change(_ words: [UInt64]) {
        step(words)
        report()
    }

    private func report() {
        let done = takeCompletions()
        showLayers()
        for (done, success) in done { done?(success) }
    }

    private func showLayers() {
        guard !layers.isEmpty else { return }
        var at = 3 + 3 * slots + 2 * Int(reply[2])
        let count = reply[at]
        next = Double(bitPattern: reply[at + 1])
        at += 2
        var shown: [(LoomPlayedLayer, ArraySlice<UInt64>)] = []
        for _ in 0 ..< count {
            let place = reply[at], sizes = reply[at + 1], runs = Int(sizes & 0xffff)
            var end = at + 4 + runs + 2 * Int(sizes >> 32 & 0xffff)
            for _ in 0 ..< Int(sizes >> 16 & 0xffff) { end += 2 + Int(reply[end] >> 8 & 0xff_ffff) }
            if let layer = layers[place]?.layer { shown.append((layer, reply[at ..< end])) }
            if runs == 0 { layers[place] = nil }
            at = end
        }
        if layers.isEmpty { next = .infinity }
        for (layer, words) in shown where words[words.startIndex + 1] & 0xffff == 0 || layers[words[words.startIndex]]?.layer === layer { layer.show(words) }
    }

    package func advance(to time: Double) {
        guard clock == nil || hasAnimations || next <= time else { return }
        tick[1] = time.bitPattern
        commit(tick)
    }

    private func step(_ input: [UInt64], room: Int = 0) {
        let room = layers.values.reduce(2 + room) { $0 + $1.room }
        let needed = 3 + 3 * slots + (input[0] == 0 ? 3 : 2 * (Int(reply[0]) + (input[0] == 2 ? Int(input[2]) : 0))) + room
        if reply.count < needed { reply.append(contentsOf: repeatElement(0, count: max(reply.count, needed - reply.count))) }
        let bytes = reply.count * 8
        let answer = withExtendedLifetime(clock) { loom_clock_timeline_step(clock?.id ?? 0, input, input.count * 8, &reply, bytes) }
        precondition(answer.state == LOOM_BRIDGE_DONE, "the clock refused a call")
        if answer.id != 0 { clock = try! LoomBridgeObject(answer) }
    }

    private func commit(_ words: [UInt64]) {
        if delivering {
            pending.append { self.step(words); self.finish() }
        } else {
            step(words)
            finish()
        }
    }

    private func takeCompletions() -> [(((Bool) -> Void)?, Bool)] {
        let first = 3 + 3 * slots
        return stride(from: first, to: first + 2 * Int(reply[2]), by: 2).map {
            (completions.removeValue(forKey: reply[$0]), reply[$0 + 1] != 0)
        }
    }

    private func finish(removing: Bool = false) {
        let finished = takeCompletions()
        showLayers()
        guard !finished.isEmpty else { return }
        let deliver = { for (done, success) in finished { done?(success) } }
        if removing && delivering { pending.append(deliver) } else { performDelivery(deliver) }
    }

    private func performDelivery(_ body: () -> Void) {
        guard !delivering else { return body() }
        delivering = true
        body()
        var batch: [() -> Void] = []
        while !pending.isEmpty {
            swap(&batch, &pending)
            batch.reverse()
            while let next = batch.popLast() { next() }
        }
        delivering = false
    }
}
