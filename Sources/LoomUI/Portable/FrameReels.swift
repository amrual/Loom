#if !os(Android)
import CLoomBridge
import Dispatch
import LoomCore

final class LoomReels<Picture>: @unchecked Sendable {
    struct Shown {
        let element: UInt64
        let plan: LoomReel
        let frames: [LoomReelFrame]
        var pictures: [Picture]
        var events: [Value] = []
    }

    private struct Tint: Hashable {
        let number: UInt64
        let color: LoomColor
        func hash(into hasher: inout Hasher) { hasher.combine(number) }
    }

    private let make: (LoomFrameBytes, Int, Int, Int) -> [Picture]?
    private let working = DispatchQueue(label: "loom.frames", qos: .userInitiated)
    private var pictures: [UInt64: Picture] = [:]
    private var tints: [Tint: Picture] = [:]
    private var wanted: [UInt64: Set<Tint>] = [:]
    private var tinting = false, isPumping = false
    var tintedCount: Int { tints.count }

    private func retainTints(_ keys: Set<Tint>, for element: UInt64) {
        if wanted[element] == keys || keys.isEmpty && wanted[element] == nil { return }
        let old = keys.isEmpty ? wanted.removeValue(forKey: element) : wanted.updateValue(keys, forKey: element)
        for key in old ?? [] where !keys.contains(key) && !wanted.values.contains(where: { $0.contains(key) }) {
            tints[key] = nil
        }
    }
    private var waiting: [Substring: [UInt64: () -> Void]] = [:]
    private var elements: UInt64 = 0

    var held: Int { pictures.count }

    init(make: @escaping (LoomFrameBytes, Int, Int, Int) -> [Picture]?) { self.make = make }

    func element() -> UInt64 { elements += 1; return elements }

    func forget(_ element: UInt64, key: Substring = "") {
        cancel(element, key: key)
        retainTints([], for: element)
        _ = loom_reel_show(element, nil, 0, .init(), nil, 0)
        pump()
    }

    func cancel(_ element: UInt64, key: Substring) {
        waiting[""]?[element] = nil
        waiting[key]?[element] = nil
        if waiting[key]?.isEmpty == true { waiting[key] = nil }
    }

    func wait(_ element: UInt64, key: Substring, _ again: @escaping () -> Void) { waiting[key, default: [:]][element] = again }

    func show(_ element: UInt64, name: String, view: LoomReelView) -> Shown {
        var frames = [LoomReelFrame](repeating: .init(), count: 1024)
        let bytes = Array(name.utf8)
        let reel = loom_reel_show(element, bytes, bytes.count, view, &frames, frames.count)
        release()
        frames.removeLast(frames.count - Int(reel.count))
        let found = frames.compactMap { pictures[$0.picture] }
        var shown = Shown(element: element, plan: reel, frames: frames, pictures: found.count == frames.count ? found : [])
        if shown.pictures.isEmpty || !reel.tint { retainTints([], for: element) }
        if reel.flags & 2 != 0 { shown.events.append(LoomMediaPlaybackEvent.loaded(frames: Int(reel.total))) }
        if reel.flags & 4 != 0 { shown.events.append(LoomMediaPlaybackEvent.ended(frame: Int(reel.end_frame))) }
        if reel.flags & 8 != 0 { shown.events.append(LoomMediaPlaybackEvent.failed()) }
        return shown
    }

    func coloured(_ shown: Shown, _ color: LoomColor, _ colour: @escaping (Picture) -> Picture?) -> [Picture]? {
        let keys = shown.frames.map { Tint(number: $0.picture, color: color) }
        retainTints(Set(keys), for: shown.element)
        let found = keys.compactMap { tints[$0] }
        if found.count == keys.count { return found }
        guard !tinting else { return nil }
        var unique: Set<Tint> = []
        let missing = zip(keys, shown.pictures).filter { tints[$0.0] == nil && unique.insert($0.0).inserted }
        guard !missing.isEmpty else { return nil }
        tinting = true
        working.async {
            let made = missing.map { ($0.0, colour($0.1) ?? $0.1) }
            DispatchQueue.main.async { [self] in
                tinting = false
                for (key, picture) in made where pictures[key.number] != nil && wanted.values.contains(where: { $0.contains(key) }) {
                    tints[key] = picture
                }
                while !tinting, let (_, call) = waiting[""]?.popFirst() { call() }
            }
        }
        return nil
    }

    func pump() {
        guard !isPumping else { return }
        isPumping = true
        DispatchQueue.main.async { [self] in
            isPumping = false
            guard let source = LoomFrames.source else { return }
            var key = [UInt8](repeating: 0, count: 4096), asks: [(String, LoomReelAsk)] = []
            while true {
                let ask = loom_reel_take_ask(&key, key.count)
                if ask.kind == 0 { break }
                asks.append((String(decoding: key.prefix(Int(ask.key_length)), as: UTF8.self), ask))
            }
            release()
            guard !asks.isEmpty else { return }
            working.async { [self, asks] in
                for (name, ask) in asks {
                    switch ask.kind {
                    case 1: open(name, request: ask.request, from: source)
                    case 2: frames(name, ask, from: source)
                    default: source.close(name)
                    }
                }
            }
        }
    }

    private func release() {
        var released = [UInt64](repeating: 0, count: 256)
        let before = pictures.count
        while true {
            let count = Int(loom_reel_released(&released, released.count))
            for number in released.prefix(count) { pictures[number] = nil }
            if count < released.count { break }
        }
        if before != pictures.count, !tints.isEmpty { tints = tints.filter { pictures[$0.key.number] != nil } }
    }

    private func answered(_ key: String) {
        waiting.removeValue(forKey: key[...])?.values.forEach { $0() }
    }

    private func open(_ key: String, request: UInt64, from source: LoomFrameSource) {
        source.open(key) { info in
            DispatchQueue.main.async { [self] in
                let bytes = Array(key.utf8)
                loom_reel_opened(request, bytes, bytes.count, UInt32(clamping: info?.width ?? 0), UInt32(clamping: info?.height ?? 0),
                                 .init(clamping: info?.frames ?? 0), UInt32(clamping: info?.rate ?? 0), info?.tintable ?? false)
                answered(key)
            }
        }
    }

    private func frames(_ key: String, _ ask: LoomReelAsk, from source: LoomFrameSource) {
        let request = ask.request, width = Int(ask.width), height = Int(ask.height), count = Int(ask.count)
        source.frames(key, first: Int(ask.first), count: count, step: Int(ask.step), width: width, height: height) { [self] frames in
            working.async { [self] in
                let made = frames.flatMap { make($0, width, height, count) }
                DispatchQueue.main.async { [self] in
                    var numbers = [UInt64](repeating: 0, count: count)
                    let data = made == nil ? [] : frames?.data ?? []
                    if loom_reel_delivered(request, .init(clamping: frames?.rowBytes ?? 0), data, data.count, &numbers, numbers.count), let made {
                        for (number, picture) in zip(numbers, made) where number != 0 { pictures[number] = picture }
                    }
                    answered(key)
                }
            }
        }
    }
}
#endif
