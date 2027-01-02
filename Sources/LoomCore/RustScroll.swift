import CLoomBridge
import Foundation
import LoomBridge

package struct LoomRustScroll {
    package struct Row { package let node: Int32, index: Int, place: CGFloat }
    package let instance: Int, node: Int32, identity: UInt64, offset: CGPoint, content: CGSize, size: CGSize
    package private(set) var row: Row?, lead: CGFloat = 0
    package private(set) var draggedPage: (count: Int, selected: Int, kept: Int)?
    package private(set) var isPulled = false, pulledVertically = false

    package typealias Motion = (flags: UInt8, deadline: Double, revision: UInt64, scrolls: [LoomRustScroll], needsHostTexts: Bool, hasLiftedRow: Bool, tab: UInt8, holdsPagers: Bool)
    package static func read(motion bytes: [UInt8]) -> Motion? {
        var reader = LoomRustReader(bytes)
        guard let flags = reader.byte(), let deadline = reader.double(), let revision = reader.integer(8) else { return nil }
        var scrolls: [LoomRustScroll] = [], needsHostTexts = false, hasLiftedRow = false, tab: UInt8 = 0, holdsPagers = false
        while !reader.isAtEnd {
            guard let instance = reader.count() else { return nil }
            if instance == UInt32.max - 3 {
                guard LoomRustSession.acceptReport(&reader, panels: true) else { return nil }
                break
            }
            if instance == UInt32.max - 1 { needsHostTexts = true; continue }
            if instance == UInt32.max - 7 || instance == UInt32.max - 8 {
                guard !scrolls.isEmpty else { return nil }
                scrolls[scrolls.count - 1].isPulled = true
                scrolls[scrolls.count - 1].pulledVertically = instance == UInt32.max - 8
                continue
            }
            if instance == UInt32.max - 6 {
                guard !scrolls.isEmpty, let count = reader.count(), let shown = reader.count(), let kept = reader.count() else { return nil }
                scrolls[scrolls.count - 1].draggedPage = (count, shown - 1, kept - 1)
                holdsPagers = true
                continue
            }
            if instance == UInt32.max - 4 { hasLiftedRow = true; continue }
            if instance == UInt32.max - 5 {
                guard let state = reader.byte(), state <= 3 else { return nil }
                tab = state
                continue
            }
            if instance == UInt32.max - 2 {
                guard !scrolls.isEmpty, let lead = reader.double() else { return nil }
                scrolls[scrolls.count - 1].lead = lead
                continue
            }
            guard let node = reader.integer(4).map({ Int32(truncatingIfNeeded: $0) }) else { return nil }
            if instance == UInt32.max {
                guard !scrolls.isEmpty, let index = reader.count(), let place = reader.double() else { return nil }
                scrolls[scrolls.count - 1].row = Row(node: node, index: index, place: place)
            } else {
                guard let identity = reader.integer(8), let x = reader.double(), let y = reader.double(), let content = reader.size(), let size = reader.size() else { return nil }
                scrolls.append(LoomRustScroll(instance: instance, node: node, identity: identity, offset: CGPoint(x: x, y: y), content: content, size: size))
            }
        }
        return (flags, deadline, revision, scrolls, needsHostTexts, hasLiftedRow, tab, holdsPagers)
    }
    private static let scrollStyle: Set<PropKey> = [.scrollIndicators, .contentInsets, .scrollerInsets]

    package func applyStyle(to element: Element, in runtime: LoomRustSession) {
        var unused: UInt8 = 0
        guard element.kind == .scroll, runtime.document.node(node, is: LOOM_NODE_LIVE_SCROLL_STYLE), let page = runtime.pageSession?.handle, let bytes = try? page.use({ loom_page_element_into($0, UInt32(instance), &unused, 0) }).bytes() else { return }
        var reader = LoomRustReader(bytes)
        guard reader.byte() == NodeKind.scroll.rawValue, let props = reader.properties() else { return }
        element.updateStyle { style in for (key, value) in props where Self.scrollStyle.contains(key) { style.apply(key, value) } }
    }

    package func request(for element: Element, rows: Element?) -> Value? {
        let position = element.scrollPosition
        guard element.rendered || position != 0 else { return nil }
        if let rows, let row, row.place.isFinite, rows.offsetsValid, let place = rows.verticalListPlace, place.scroll === element, row.index <= rows.rowOffsets.count {
            let top = row.index < rows.rowOffsets.count ? rows.rowOffsets[row.index] : rows.totalHeight
            let shown = top + place.top - position
            guard abs(row.place - shown) > 0.01 else { return nil }
            return .list([.int(instance), .double(Double(shown)), .double(Double(offset.y)), .int(row.index)])
        }
        let distance = position - (element.kind == .hscroll ? offset.x : offset.y)
        guard abs(distance) > 0.01 else { return nil }
        return .list([.int(instance), .double(Double(distance))] + (element.kind == .scroll ? [.double(Double(offset.y))] : []))
    }
}

extension Element {
    public var firstScrollDescendant: Element? {
        if kind == .scroll { return self }
        for child in children where hostsChosenAlternative(child) {
            if let scroll = child.firstScrollDescendant { return scroll }
        }
        return nil
    }

    public var verticalListPlace: (scroll: Element, top: CGFloat)? { layoutParent?.kind == .hlist ? nil : listPlace }

    package var listPlace: (scroll: Element, top: CGFloat)? {
        guard let list = layoutParent else { return nil }
        let across = list.kind == .hlist, leading = across ? list.style.logicalPadding.leading : list.style.padding.top
        var place = leading, node = list
        while true {
            place += across ? node.frame.minX : node.frame.minY
            guard let parent = node.layoutParent else { return nil }
            if parent.kind.isScroll {
                guard (parent.kind == .hscroll) == across, !parent.isPager, !across || parent.rightToLeft == list.rightToLeft else { return nil }
                return (parent, parent.startsAtRight ? parent.frame.width + 2 * leading - list.frame.width - place : place)
            }
            node = parent
        }
    }

    package var startsAtRight: Bool { kind == .hscroll && rightToLeft }
}

package final class LoomPinLayers {
    fileprivate struct Stop {
        let start: Double, local: CGFloat, fixed: Bool
        let pixel: (upper: CGFloat, threshold: Double, anchor: Double)?
    }

    package struct Layer {
        package let node: UInt32
        package fileprivate(set) var ordinal: UInt32
        fileprivate let stops: [Stop]
        package fileprivate(set) var local: CGFloat, fixed = true

        fileprivate mutating func bind(_ raw: Double, offset: CGFloat) -> Bool {
            guard let stop = stops.last(where: { raw >= $0.start }) else { return false }
            var next = stop.local
            if let pixel = stop.pixel {
                let phase = raw - Double(offset)
                if phase < pixel.threshold || phase == pixel.threshold && raw < pixel.anchor { next = pixel.upper }
            }
            guard local != next || fixed != stop.fixed else { return false }
            (local, fixed) = (next, stop.fixed)
            return true
        }
    }

    package typealias Path = [(time: Double, value: CGFloat)]
    package struct Movement {
        package let hop: (distance: CGFloat, duration: Double, timing: LoomTiming)?
        package let shared: Bool
        package let begin: Double
        package let release, glide: Path
    }

    package init() {}

    package var source: UInt64 = 0, holding = false
    package private(set) var sourceScroll: Int?
    package var release: (duration: Double, timing: LoomTiming)?
    package var presentation = Value.null
    package private(set) var offset: CGFloat = 0, changed = false, reset = false, departing = false, pendingRelease = false
    private var scale = 1.0
    package private(set) var deadline = Double.infinity
    package private(set) var layers: [UInt64: Layer] = [:], movements: [UInt64: Movement] = [:]

    var settings: Value {
        var transition = Value.null
        if let release, release.duration > 0 {
            let curve = LoomTimingCurve(release.timing)
            transition = .list([release.duration, curve.x1, curve.y1, curve.x2, curve.y2].map(Value.double))
        }
        return .list([.int(Int(truncatingIfNeeded: source)), .bool(holding), transition, presentation])
    }

    func read(_ data: inout LoomRustReader) -> Bool {
        func path(_ data: inout LoomRustReader) -> Path? {
            data.items(minimum: 16) { reader in
                guard let time = reader.double(), let value = reader.double() else { return nil }
                return (time, CGFloat(value))
            }
        }
        guard let flags = data.byte() else { return false }
        if flags & 8 != 0 {
            guard let instance = data.count() else { return false }
            sourceScroll = instance == UInt32.max ? nil : instance
        }
        guard let due = flags & 4 == 0 ? Double.infinity : data.double() else { return false }
        deadline = due
        let rebuilding = flags & 1 != 0
        reset = reset || rebuilding
        departing = flags & 2 != 0
        pendingRelease = flags & 16 != 0
        changed = changed || reset || flags & (32 | 128) != 0
        if rebuilding { movements.removeAll(keepingCapacity: true) }
        var raw = 0.0
        if case .list = presentation {
            guard let y = data.double() else { return false }
            raw = y
        }
        if flags & 128 != 0 {
            guard let count = data.count() else { return false }
            for _ in 0..<count {
                guard let id = data.integer(8), let distance = data.double() else { return false }
                var hop: (CGFloat, Double, LoomTiming)?
                if distance != 0 {
                    guard let duration = data.double(), let a = data.double(), let b = data.double(), let c = data.double(), let d = data.double() else { return false }
                    hop = (CGFloat(distance), duration, .bezier(a, b, c, d))
                }
                guard let shared = data.byte(), let begin = shared == 0 ? data.double() : 0,
                      let release = shared == 0 ? path(&data) : [], let glide = path(&data) else { return false }
                movements[id] = Movement(hop: hop, shared: shared != 0, begin: begin, release: release, glide: glide)
            }
        }
        if rebuilding {
            guard let density = data.double(), let count = data.count() else { return false }
            scale = max(1, density)
            let previous = layers
            layers = [:]
            layers.reserveCapacity(count)
            for _ in 0..<count {
                guard let id = data.integer(8), let ordinal = data.integer(4), let node = data.integer(4) else { return false }
                if node == UInt32.max {
                    guard var kept = previous[id] else { return false }
                    kept.ordinal = UInt32(ordinal)
                    layers[id] = kept
                    continue
                }
                guard let origin = data.double(), let stops: [Stop] = data.items(minimum: 17, { reader in
                          guard let start = reader.double(), let flags = reader.byte(), let local = reader.double() else { return nil }
                          var pixel: (CGFloat, Double, Double)?
                          if flags & 2 != 0 {
                              guard let upper = reader.double(), let threshold = reader.double(), let anchor = reader.double() else { return nil }
                              pixel = (CGFloat(upper), threshold, anchor)
                          }
                          return Stop(start: start, local: CGFloat(local), fixed: flags & 1 != 0, pixel: pixel)
                      }) else { return false }
                layers[id] = Layer(node: UInt32(node), ordinal: UInt32(ordinal), stops: stops, local: CGFloat(origin))
                if movements[id] == nil { movements[id] = Movement(hop: nil, shared: false, begin: 0, release: [], glide: []) }
            }
        }
        if !layers.isEmpty {
            offset = CGFloat((raw * scale).rounded() / scale)
            if rebuilding || flags & 64 != 0 {
                for id in layers.keys {
                    if layers[id]?.bind(raw, offset: offset) == true && movements[id] == nil {
                        movements[id] = Movement(hop: nil, shared: false, begin: 0, release: [], glide: [])
                    }
                }
            }
        }
        release = nil
        return data.isAtEnd
    }

    package func presented() {
        changed = false
        reset = false
        movements.removeAll(keepingCapacity: true)
    }

    package func shift(_ id: UInt64) -> CGFloat? { layers[id].map { $0.local - ($0.fixed ? 0 : offset) } }
}
