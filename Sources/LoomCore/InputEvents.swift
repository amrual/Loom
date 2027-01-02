import CLoomBridge
import Foundation
import LoomBridge

public enum LoomEventKind: Int, Hashable, Sendable {
    case primaryDown, primaryDragged, primaryUp
    case secondaryDown, secondaryDragged, secondaryUp
    case otherDown, otherDragged, otherUp
    case moved, entered, exited
    case scroll, magnify, smartMagnify, rotate, swipe
    case keyDown, keyUp, modifiersChanged, other, pressure
}

public protocol LoomInputEvent: AnyObject {
    var eventKind: LoomEventKind { get }
    var eventWindow: LoomHostWindow? { get }
    var eventPhase: LoomEventPhase { get }
    var eventMomentum: LoomEventPhase { get }
    var eventModifiers: LoomModifierFlags { get }
    var rawScrollDelta: (x: Double, y: Double, count: Int) { get }
    var timestamp: TimeInterval { get }
    var locationInWindow: CGPoint { get }
    var eventNumber: Int { get }
    var clickCount: Int { get }
    var deltaX: CGFloat { get }
    var deltaY: CGFloat { get }
    var scrollingDeltaX: CGFloat { get }
    var scrollingDeltaY: CGFloat { get }
    var hasPreciseScrollingDeltas: Bool { get }
    var isDirectionInvertedFromDevice: Bool { get }
    var magnification: CGFloat { get }
    var rotation: Float { get }
    var keyCode: UInt16 { get }
    var isARepeat: Bool { get }
    var characters: String? { get }
    var charactersIgnoringModifiers: String? { get }
}

public struct LoomPointerCapture {
    public var lock: () -> Void
    public var unlock: () -> Void

    public init(lock: @escaping () -> Void, unlock: @escaping () -> Void) {
        self.lock = lock
        self.unlock = unlock
    }
}

public protocol LoomInputHost {
    var modifiers: LoomModifierFlags { get }
    var isActive: Bool { get }
    var eventTime: TimeInterval { get }
    var reducesMotion: Bool { get }
    var reducesTransparency: Bool { get }
    func onAccessibilityChange(_ action: @escaping () -> Void) -> LoomEventMonitor
    func hasModal(over window: LoomHostWindow) -> Bool
    func capturePointer(in window: LoomHostWindow, lost: @escaping () -> Void) -> LoomEventMonitor
    func onDeactivation(_ action: @escaping () -> Void) -> LoomEventMonitor
    func monitor(_ kinds: Set<LoomEventKind>, _ consumes: @escaping (LoomInputEvent) -> Bool) -> LoomEventMonitor
}

public extension LoomInputHost {
    var eventTime: TimeInterval { LoomHostClock.now }
}

public enum LoomKeyNames {
    private static let digits: [UInt16: Int] = [29: 0, 18: 1, 19: 2, 20: 3, 21: 4, 23: 5, 22: 6, 26: 7, 28: 8, 25: 9, 82: 0, 83: 1, 84: 2, 85: 3, 86: 4, 87: 5, 88: 6, 89: 7, 91: 8, 92: 9]

    public static let otherLetter = UInt16.max - 1
    public static let pointerBack: UInt16 = 65533

    private static let codes: [String: UInt16] = {
        var codes: [String: UInt16] = ["left": 123, "right": 124, "down": 125, "up": 126, "escape": 53, "pageup": 116, "pagedown": 121, "home": 115, "end": 119,
                                       "enter": 36, "backspace": 51, "delete": 117, "space": 49, "tab": 48, "-": 27, "=": 24, "[": 33, "]": 30, ",": 43, ".": 47, "/": 44, ";": 41, "'": 39, "`": 50, "\\": 42, "f11": 103]
        for (index, letter) in "asdfhgzxcv bqweryt123465=97-80]ou[ip lj'k;\\,/nm.".enumerated() where letter.isLetter || letter.isNumber { codes[String(letter)] = UInt16(index) }
        return codes
    }()

    public static let signs = codes.keys.filter { $0.count == 1 && $0.allSatisfy { !$0.isLetter && !$0.isNumber } }.sorted()

    public static func code(of name: String) -> UInt16? { codes[name] }
    public static func digit(_ keyCode: UInt16) -> Int? { digits[keyCode] }

    public static func navigation(_ keyCode: UInt16) -> String? {
        switch keyCode {
        case 123: return "left"
        case 124: return "right"
        case 125: return "down"
        case 126: return "up"
        case 53: return "escape"
        case 116: return "pageUp"
        case 121: return "pageDown"
        case 115: return "home"
        case 119: return "end"
        case 36, 76: return "return"
        case 51: return "delete"
        case 117: return "forwardDelete"
        case 49: return "space"
        default: return nil
        }
    }

    public static func shortcut(_ keyCode: UInt16, characters: String?, modifiers: LoomModifierFlags) -> String? {
        if keyCode == 48 { return "tab" }
        guard !modifiers.isDisjoint(with: [.control, .command]) else { return nil }
        guard let characters = characters?.lowercased(), characters.count == 1, let scalar = characters.unicodeScalars.first,
              ("a"..."z").contains(scalar) || ("0"..."9").contains(scalar) else {
            return modifiers.contains(.shift) ? digit(keyCode).map { "\($0)" } : nil
        }
        return characters
    }
}

public enum LoomHostClock {
    public static var now: TimeInterval { TimeInterval(LoomTraceClock.uptimeNanoseconds()) / 1_000_000_000 }
}

public enum LoomDeveloperInput {
    private struct Entry {
        weak var event: AnyObject?
        let timestamp: TimeInterval
        let kind: Int
    }

    private static var depth = 0
    private static var entries: [Entry] = []

    @_spi(LoomTools) public static var isActive: Bool { depth > 0 }

    @_spi(LoomTools) public static func perform<T>(_ body: () throws -> T) rethrows -> T {
        try performInternal(body)
    }

    @_spi(LoomTools) public static func mark(_ event: LoomInputEvent) {
        entries.removeAll { $0.event == nil && $0.timestamp <= 0 }
        if entries.count >= 64 { entries.removeFirst(entries.count - 63) }
        entries.append(Entry(event: event, timestamp: event.timestamp, kind: event.eventKind.rawValue))
    }

    package static func performInternal<T>(_ body: () throws -> T) rethrows -> T {
        depth += 1
        defer { depth -= 1 }
        return try body()
    }

    package static func matches(_ event: LoomInputEvent) -> Bool {
        if depth > 0 { return true }
        guard !entries.isEmpty else { return false }
        let kind = event.eventKind.rawValue
        if entries.contains(where: { $0.event === event }) { return true }
        if event.timestamp > 0, let index = entries.firstIndex(where: { $0.timestamp == event.timestamp && $0.kind == kind }) {
            entries.remove(at: index)
            return true
        }
        entries.removeAll { $0.event == nil && $0.timestamp <= 0 }
        return false
    }
}

package func loomPageAsk(_ args: [Value]) -> LoomRustReader? {
    let packet = [UInt8]("LPS1".utf8) + LoomRustPacket(.list(args), compact: true).bytes
    guard let bytes = try? loom_page_input(0, packet, packet.count).bytes() else { return nil }
    return LoomRustReader(bytes)
}

package enum LoomPointerLockBridge {
    package static func call(_ args: [Value]) -> LoomRustReader? {
        loomPageAsk([.string("pointerLock")] + args)
    }

    @discardableResult
    package static func passPress(_ page: UInt64) -> UInt64? {
        var reader = loomPageAsk([.string("passesPress"), u64(page)])
        return reader?.integer(8)
    }

    package static func readLook(_ reader: inout LoomRustReader) -> [Value]? {
        guard let dx = reader.double(), let dy = reader.double(), let locked = reader.byte() else { return nil }
        return [.double(dx), .double(dy), .bool(locked != 0)]
    }

    private static func extArgs(_ external: (dx: Double, dy: Double, locked: Bool)?) -> [Value] {
        [.bool(external != nil), .double(external?.dx ?? 0), .double(external?.dy ?? 0), .bool(external?.locked ?? false)]
    }

    private static func u64(_ value: UInt64) -> Value { .int(Int(truncatingIfNeeded: value)) }

    package static func canBegin(
        lookHandlers: Bool, alreadyLocked: Bool?, kind: LoomEventKind, screenHint: String?, fallbackHint: String?,
        hasDisallowedModifier: Bool, sameWindow: Bool, isKeyWindow: Bool, appActive: Bool, hasModal: Bool,
        playbackActive: Bool, visible: Bool, containsPoint: Bool
    ) -> Bool {
        var reader = call([
            .string("canBegin"), .bool(lookHandlers), alreadyLocked.map(Value.bool) ?? .null, .int(kind.rawValue),
            screenHint.map(Value.string) ?? .null, fallbackHint.map(Value.string) ?? .null, .bool(hasDisallowedModifier),
            .bool(sameWindow), .bool(isKeyWindow), .bool(appActive), .bool(hasModal), .bool(playbackActive),
            .bool(visible), .bool(containsPoint)
        ])
        return reader?.byte() == 1
    }

    package static func begin(page: UInt64, window: UInt64, at p: CGPoint, time: Double, scale: Double, system: Bool, locked: Bool, target: UInt64? = nil) -> (id: UInt64, look: [Value])? {
        var arguments: [Value] = [.string("begin"), u64(page), u64(window), .double(Double(p.x)), .double(Double(p.y)), .double(time), .double(scale), .bool(system), .bool(locked)]
        if let target { arguments.append(u64(target)) }
        guard var reader = call(arguments),
              reader.byte() == 1, let id = reader.integer(8), let look = readLook(&reader) else { return nil }
        return (id, look)
    }

    package static func isLocked(id: UInt64, window: UInt64) -> Bool {
        var reader = call([.string("isLocked"), u64(id), u64(window)])
        return reader?.byte() == 1
    }

    package static func frame(id: UInt64, window: UInt64, scale: Double, valid: Bool, external: (dx: Double, dy: Double, locked: Bool)? = nil) -> (look: [Value]?, ended: Bool, unlock: Bool) {
        guard var reader = call([.string("frame"), u64(id), u64(window), .double(scale), .bool(valid)] + extArgs(external)),
              let flags = reader.byte(), flags & 1 != 0 else { return (nil, false, false) }
        let look = flags & 2 != 0 ? readLook(&reader) : nil
        return (look, flags & 4 != 0, flags & 8 != 0)
    }

    package static func route(id: UInt64, window: UInt64, phase: Int, secondary: Bool, hasControl: Bool, sameWindow: Bool, at p: CGPoint, external: (dx: Double, dy: Double, locked: Bool)? = nil) -> (point: CGPoint?, redraw: Bool, released: [Value]?, unlock: Bool) {
        guard var reader = call([.string("route"), u64(id), u64(window), .int(phase), .bool(secondary), .bool(hasControl), .bool(sameWindow), .double(Double(p.x)), .double(Double(p.y))] + extArgs(external)),
              let flags = reader.byte(), flags & 1 != 0 else { return (nil, false, nil, false) }
        let point: CGPoint? = flags & 2 != 0 ? reader.double().flatMap { x in reader.double().map { CGPoint(x: x, y: $0) } } : nil
        let released = flags & 8 != 0 ? readLook(&reader) : nil
        return (point, flags & 4 != 0, released, flags & 16 != 0)
    }

    package static func start(id: UInt64, at p: CGPoint) {
        _ = call([.string("start"), u64(id), .double(Double(p.x)), .double(Double(p.y))])
    }

    package static func takesKey(id: UInt64, window: UInt64, name: String, modifiers: UInt32, external: (dx: Double, dy: Double, locked: Bool)? = nil) -> (took: Bool, forward: Bool, released: [Value]?, unlock: Bool) {
        guard var reader = call([.string("takesKey"), u64(id), u64(window), .string(name), .int(Int(modifiers))] + extArgs(external)),
              let flags = reader.byte(), flags & 1 != 0 else { return (false, false, nil, false) }
        let released = flags & 4 != 0 ? readLook(&reader) : nil
        return (true, flags & 2 != 0, released, flags & 8 != 0)
    }

    package static func release(id: UInt64, external: (dx: Double, dy: Double, locked: Bool)? = nil) -> (look: [Value]?, unlock: Bool) {
        guard var reader = call([.string("release"), u64(id), .int(0), .int(0)] + extArgs(external)),
              let flags = reader.byte(), flags & 1 != 0 else { return (nil, false) }
        let look = flags & 2 != 0 ? readLook(&reader) : nil
        return (look, flags & 4 != 0)
    }

    package static func shouldReleaseOnMonitor(kind: LoomEventKind, keyCode: UInt16, hasCommand: Bool, hasControl: Bool, sameWindow: Bool) -> Bool {
        var reader = call([.string("monitor"), .int(kind.rawValue), .int(Int(keyCode)), .bool(hasCommand), .bool(hasControl), .bool(sameWindow)])
        return reader?.byte() == 1
    }

    package static func shouldReleaseKey(_ name: String, modifiers: UInt32) -> Bool {
        var reader = call([.string("monitor"), .int(LoomEventKind.keyDown.rawValue), .string(name), .bool(modifiers & 8 != 0), .bool(false), .bool(true)])
        return reader?.byte() == 1
    }

    package static func capturedPointerAction(kind: LoomEventKind, hasValidTarget: Bool) -> Int {
        var reader = call([.string("action"), .int(kind.rawValue), .bool(hasValidTarget)])
        return Int(reader?.byte() ?? 0)
    }

    package static func gestureCaptureAction(
        kind: LoomEventKind, containsPoint: Bool, hasScrollHandlers: Bool, hasScrollAtPoint: Bool,
        hasSwipeAtPoint: Bool, hasPinchHandlers: Bool, hasMagnifyAtPoint: Bool, hasRotateAtPoint: Bool
    ) -> Int {
        var reader = call([
            .string("gesture"), .int(kind.rawValue), .bool(containsPoint), .bool(hasScrollHandlers),
            .bool(hasScrollAtPoint), .bool(hasSwipeAtPoint), .bool(hasPinchHandlers), .bool(hasMagnifyAtPoint), .bool(hasRotateAtPoint)
        ])
        return Int(reader?.byte() ?? 0)
    }

    package static func shownHint(id: UInt64, screenHint: String?, fallback: String?, start: Double?, time: Double) -> (text: String, elapsed: Double)? {
        guard var reader = call([.string("hint"), u64(id), screenHint.map(Value.string) ?? .null, fallback.map(Value.string) ?? .null, start.map(Value.double) ?? .null, .double(time)]),
              reader.byte() == 1, let text = reader.text(), let elapsed = reader.double() else { return nil }
        return (text, elapsed)
    }

    package static func canShowHint(text: String?, width: CGFloat) -> Bool {
        var reader = call([.string("canShowHint"), text.map(Value.string) ?? .null, .double(Double(width))])
        return reader?.byte() == 1
    }

    package static func hintLayout(text: CGSize, width: CGFloat, top: CGFloat) -> (frame: CGRect, label: CGRect) {
        guard var r = call([.string("hintLayout"), .double(Double(text.width)), .double(Double(text.height)), .double(Double(width)), .double(Double(top))]),
              let fx = r.double(), let fy = r.double(), let fw = r.double(), let fh = r.double(),
              let lx = r.double(), let ly = r.double(), let lw = r.double(), let lh = r.double() else { return (.zero, .zero) }
        return (CGRect(x: fx, y: fy, width: fw, height: fh), CGRect(x: lx, y: ly, width: lw, height: lh))
    }
}
