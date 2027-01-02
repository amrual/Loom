import AppKit
import CLoomBridge
import LoomCore
import LoomCoreAnimation
import LoomGeometry

public enum LoomHostedKeyframes {
    static func object(_ value: LoomAnimatedValue) -> Any {
        switch value {
        case let .point(point): return NSValue(point: point)
        case let .size(size): return NSValue(rect: CGRect(origin: .zero, size: size))
        case let .transform(transform): return NSValue(caTransform3D: CATransform3D(transform))
        case let .numbers(numbers): return numbers.map { NSNumber(value: $0) }
        case let .number(number): return NSNumber(value: number)
        case let .color(color): return color
        default: return value
        }
    }

    fileprivate static func play(_ track: LoomLayerTrack, frames: [Any]? = nil, on layer: CALayer, key: String? = nil, at now: Double = CACurrentMediaTime(), completion: (() -> Void)? = nil) {
        let values: [Any] = frames ?? track.values.map(object)
        if track.updatesGradient, let gradient = layer as? CAGradientLayer {
            if let end = values.last as? NSValue { gradient.endPoint = end.pointValue }
            if let stops = values.last as? [NSNumber] { gradient.locations = stops }
        }
        let animation = CAKeyframeAnimation(track.path, values: values, times: track.times.isEmpty ? nil : track.times.map { NSNumber(value: $0) }, seconds: track.duration,
                                            mode: track.options & 16 != 0 ? .discrete : .linear, curve: track.whole?.function)
        let curves = track.curves.map(\.function)
        if !curves.isEmpty { animation.timingFunctions = curves.count == 1 ? Array(repeating: curves[0], count: values.count - 1) : curves }
        animation.isAdditive = track.isAdditive
        if track.since != nil || track.delay > 0 { animation.beginTime = layer.convertTime(track.since ?? now, from: nil) + track.delay }
        animation.fillMode = CAMediaTimingFillMode(before: track.options & 32 != 0, after: track.options & 64 != 0)
        animation.isRemovedOnCompletion = track.options & 4 == 0
        if track.options & 8 != 0 { animation.repeatCount = .infinity }
        animation.timeOffset = track.offset
        if let completion { animation.delegate = LoomAnimationCompletion { _ in completion() } }
        layer.add(animation, forKey: track.key(key))
    }

    @discardableResult
    public static func run(_ value: Value, on layer: CALayer, key: String, color: ((Double) -> CGColor)? = nil, completion: (() -> Void)? = nil) -> Bool {
        let gradient = layer as? CAGradientLayer
        let tracks = LoomLayerTrack.read(value, colors: gradient?.colors?.count, isShape: layer is CAShapeLayer, isGradient: gradient != nil, color: color).tracks
        let now = CACurrentMediaTime()
        for (index, track) in tracks.enumerated() {
            play(track, on: layer, key: key, at: now, completion: index == tracks.count - 1 ? completion : nil)
        }
        return !tracks.isEmpty
    }
}

public extension LoomHostedKeyframes {
    static func transition(_ spec: LoomRecord, on layer: CALayer, key: String) {
        guard let track = LoomLayerTrack.read(.record(spec), isContents: true).tracks.first else { return }
        let transition = CATransition()
        transition.type = .fade
        transition.duration = track.duration
        transition.timingFunction = track.whole?.function
        layer.add(transition, forKey: key)
    }

    static func sequence(_ spec: LoomRecord, frames: [CGImage], on layer: CALayer, key: String) {
        layer.removeAnimation(forKey: key)
        guard !frames.isEmpty else { layer.contents = nil; return }
        let (shown, tracks) = LoomLayerTrack.read(.record(spec), isContents: true, pictures: frames.count)
        layer.contents = frames[shown]
        for track in tracks { play(track, frames: frames, on: layer, key: key) }
    }
}

public extension LoomModifierFlags {
    init(_ flags: NSEvent.ModifierFlags) { self.init(rawValue: flags.rawValue) }
}

public extension LoomEventPhase {
    init(_ phase: NSEvent.Phase) { self.init(rawValue: phase.rawValue) }
}

public extension LoomEventKind {
    init(_ type: NSEvent.EventType) {
        self = LoomEventKind(rawValue: LoomInputEventsPolicy.kindCode(rawValue: Int(type.rawValue))) ?? .other
    }

    static func mask(_ wanted: Set<LoomEventKind>) -> NSEvent.EventTypeMask {
        LoomInputEventsPolicy.eventTypes(for: Set(wanted.map(\.rawValue))).reduce(into: NSEvent.EventTypeMask()) {
            if let type = NSEvent.EventType(rawValue: UInt($1)) { $0.insert(NSEvent.EventTypeMask(type: type)) }
        }
    }
}

extension NSEvent: LoomInputEvent {
    public var eventKind: LoomEventKind { LoomEventKind(type) }
    public var eventWindow: LoomHostWindow? { window }
    public var eventPhase: LoomEventPhase { LoomEventPhase(phase) }
    public var eventMomentum: LoomEventPhase { LoomEventPhase(momentumPhase) }
    public var eventModifiers: LoomModifierFlags { LoomModifierFlags(modifierFlags) }

    public var rawScrollDelta: (x: Double, y: Double, count: Int) {
        guard let source = cgEvent else { return (Double(scrollingDeltaX), Double(scrollingDeltaY), 0) }
        return (Double(source.getIntegerValueField(.scrollWheelEventPointDeltaAxis2)), Double(source.getIntegerValueField(.scrollWheelEventPointDeltaAxis1)), Int(source.getIntegerValueField(.scrollWheelEventScrollCount)))
    }
}

private final class EventMonitor: LoomEventMonitor {
    private var token: Any?

    init(_ token: Any?) { self.token = token }

    func cancel() {
        guard let token else { return }
        self.token = nil
        NSEvent.removeMonitor(token)
    }

    deinit { cancel() }
}

private final class NotificationMonitor: LoomEventMonitor {
    private let center: NotificationCenter
    private var tokens: [NSObjectProtocol] = []
    private var restore: (() -> Void)?

    init(_ center: NotificationCenter = .default, restore: (() -> Void)? = nil) { (self.center, self.restore) = (center, restore) }

    func observe(_ names: [Notification.Name], of object: AnyObject? = nil, on queue: OperationQueue? = nil, _ action: @escaping (Notification) -> Void) {
        tokens += names.map { center.addObserver(forName: $0, object: object, queue: queue, using: action) }
    }

    func cancel() {
        tokens.forEach(center.removeObserver)
        tokens = []
        restore?()
        restore = nil
    }

    deinit { cancel() }
}

public extension LoomPointerCapture {
    static let system = LoomPointerCapture(lock: {
        NSCursor.hide()
        _ = CGAssociateMouseAndMouseCursorPosition(0)
    }, unlock: {
        _ = CGAssociateMouseAndMouseCursorPosition(1)
        NSCursor.unhide()
    })
}

public enum LoomHostCursor {
    public static func named(_ name: String) -> NSCursor? {
        guard let cursor = LoomCursorName(named: name) else { return nil }
        switch cursor {
        case .arrow: return .arrow
        case .pointingHand: return .pointingHand
        case .iBeam: return .iBeam
        case .iBeamVertical: return .iBeamCursorForVerticalLayout
        case .crosshair: return .crosshair
        case .openHand: return .openHand
        case .closedHand: return .closedHand
        case .resizeLeftRight: return .resizeLeftRight
        case .resizeUpDown: return .resizeUpDown
        case .resizeLeft: return .resizeLeft
        case .resizeRight: return .resizeRight
        case .resizeUp: return .resizeUp
        case .resizeDown: return .resizeDown
        case .operationNotAllowed: return .operationNotAllowed
        case .dragCopy: return .dragCopy
        case .dragLink: return .dragLink
        case .contextualMenu: return .contextualMenu
        case .disappearingItem: return .disappearingItem
        case .resizeNorthWestSouthEast: return system("_windowResizeNorthWestSouthEastCursor")
        case .resizeNorthEastSouthWest: return system("_windowResizeNorthEastSouthWestCursor")
        }
    }

    private static func system(_ selector: String) -> NSCursor? {
        let sel = NSSelectorFromString(selector)
        guard NSCursor.responds(to: sel) else { return nil }
        return NSCursor.perform(sel)?.takeUnretainedValue() as? NSCursor
    }
}

public enum LoomHostPasteboard {
    package static var board = NSPasteboard.general
    package static var text: String? { board.string(forType: .string) }
    package static var texts: [String]? { board.pasteboardItems?.map { $0.string(forType: .string) ?? "" } }

    public static func copy(_ text: String) {
        board.clearContents()
        board.declareTypes([.string], owner: nil)
        board.setString(text, forType: .string)
    }
}

public struct LoomAppKitInput: LoomInputHost {
    public init() {}

    public var modifiers: LoomModifierFlags { LoomModifierFlags(NSEvent.modifierFlags) }

    public var reducesMotion: Bool { NSWorkspace.shared.accessibilityDisplayShouldReduceMotion }
    public var reducesTransparency: Bool { NSWorkspace.shared.accessibilityDisplayShouldReduceTransparency }

    public func onAccessibilityChange(_ action: @escaping () -> Void) -> LoomEventMonitor {
        let monitor = NotificationMonitor(NSWorkspace.shared.notificationCenter)
        monitor.observe([NSWorkspace.accessibilityDisplayOptionsDidChangeNotification], on: .main) { _ in action() }
        return monitor
    }

    public var isActive: Bool { NSApp?.isActive == true }
    public var eventTime: TimeInterval { NSApp?.currentEvent?.timestamp ?? LoomHostClock.now }

    public func hasModal(over window: LoomHostWindow) -> Bool {
        (window as? NSWindow)?.attachedSheet != nil || NSApp?.modalWindow != nil
    }

    public func capturePointer(in window: LoomHostWindow, lost: @escaping () -> Void) -> LoomEventMonitor {
        let window = window as? NSWindow, enablesMoves = window?.acceptsMouseMovedEvents == false
        if enablesMoves { window?.acceptsMouseMovedEvents = true }
        let monitor = NotificationMonitor { [weak window] in if enablesMoves { window?.acceptsMouseMovedEvents = false } }
        monitor.observe([NSWindow.didResignKeyNotification, NSWindow.willBeginSheetNotification, NSWindow.willCloseNotification, NSWindow.didMiniaturizeNotification],
                        of: window, on: .main) { _ in lost() }
        monitor.observe([NSWindow.didChangeOcclusionStateNotification], of: window, on: .main) { [weak window] _ in
            if window?.occlusionState.contains(.visible) != true { lost() }
        }
        monitor.observe([NSApplication.willResignActiveNotification, NSApplication.didResignActiveNotification, NSApplication.willTerminateNotification], on: .main) { _ in lost() }
        return monitor
    }

    public func onDeactivation(_ action: @escaping () -> Void) -> LoomEventMonitor {
        let monitor = NotificationMonitor()
        monitor.observe([NSApplication.didResignActiveNotification]) { _ in action() }
        return monitor
    }

    public func monitor(_ kinds: Set<LoomEventKind>, _ consumes: @escaping (LoomInputEvent) -> Bool) -> LoomEventMonitor {
        EventMonitor(NSEvent.addLocalMonitorForEvents(matching: LoomEventKind.mask(kinds)) { consumes($0) ? nil : $0 })
    }
}

extension LoomNativeMotion {
    private static func isFlipped(_ view: NSView) -> Bool { view.superview?.isFlipped ?? true }

    package func appear(_ view: NSView, level: Double?, springPivot: () -> CGPoint?) {
        for key in Self.exitKeys { view.layer?.removeAnimation(forKey: key) }
        guard !enter.isEmpty else { return }
        view.wantsLayer = true
        guard let layer = view.layer else { return }
        for track in tracks(size: layer.bounds.size, anchor: layer.anchorPoint, flipped: Self.isFlipped(view), from: LoomTransform3D(layer.transform), opacity: level ?? Double(layer.opacity), springPivot: springPivot) {
            LoomHostedKeyframes.play(track, on: layer)
        }
    }

    package static func move(_ view: NSView, to frame: CGRect, curve: LoomCurve?) {
        guard let curve, curve.duration > 0 else { view.frame = frame; return }
        switch curve.kind {
        case .spring:
            view.wantsLayer = true
            guard let layer = view.layer else { view.frame = frame; return }
            let from = layer.presentation() ?? layer
            let position = from.position, bounds = from.bounds
            LoomLayerTransaction.still { view.frame = frame }
            layer.add(curve.animation(keyPath: "position", from: NSValue(point: position), to: NSValue(point: layer.position)), forKey: "position")
            layer.add(curve.animation(keyPath: "bounds", from: NSValue(rect: bounds), to: NSValue(rect: layer.bounds)), forKey: "bounds")
        case let .timing(name):
            view.move(to: frame, duration: curve.duration, timing: LoomTiming.named(name).function, implicit: true)
        case let .bezier(a, b, c, d):
            view.move(to: frame, duration: curve.duration, timing: LoomTiming.bezier(a, b, c, d).function, implicit: true)
        }
    }

    package func leave(_ view: NSView, live: @escaping (NSView) -> Bool) {
        guard let layer = view.layer else { return view.removeFromSuperview() }
        let tracks = tracks(leaves: true, isEntering: Self.appearKeys.contains { layer.animation(forKey: $0) != nil }, size: layer.bounds.size, anchor: layer.anchorPoint, flipped: Self.isFlipped(view), from: LoomTransform3D(layer.transform), opacity: Double(layer.opacity))
        guard !tracks.isEmpty else { return view.removeFromSuperview() }
        LoomLayerTransaction.begin()
        CATransaction.setCompletionBlock { [weak view] in
            guard let view else { return }
            if !live(view) { view.removeFromSuperview() }
            for key in Self.exitKeys { view.layer?.removeAnimation(forKey: key) }
        }
        for key in Self.appearKeys { layer.removeAnimation(forKey: key) }
        for track in tracks { LoomHostedKeyframes.play(track, on: layer) }
        LoomLayerTransaction.commit()
    }
}

public protocol LoomRowMotionHost: NSView {
    var renderMargins: (create: CGFloat, keep: CGFloat) { get set }
    var isRescaling: Bool { get }

    func rowImage(of layers: [CALayer], in frame: CGRect, relativeTo root: CALayer) -> CGImage?
}

public extension LoomRowMotionPolicy {
    var curve: CAMediaTimingFunctionName { CAMediaTimingFunctionName(rawValue: curveName) }
    var timing: CAMediaTimingFunction { slideCurve.flatMap { LoomTiming.parse(.string($0)) }.map(LoomCurve.timingFunction) ?? CAMediaTimingFunction(name: curve) }
}

public final class LoomRowMotion {
    public typealias Policy = LoomRowMotionPolicy

    public static let positionKey = LoomRowMotionRuntimePlan.positionKey
    public static let boundsKey = LoomRowMotionRuntimePlan.boundsKey
    public static let enterKey = LoomRowMotionRuntimePlan.enterKey
    public static let clipKey = LoomRowMotionRuntimePlan.clipKey
    public static let innerKey = LoomRowMotionRuntimePlan.innerKey
    package static let fadeKey = LoomRowMotionRuntimePlan.fadeKey

    public var policy: Policy
    public var isActive: Bool { batch.depth > 0 }

    public struct Target {
        public let layers: [CALayer]
        public var frame: CGRect
        public let isLayerless: Bool
        public let natives: [CALayer]
        public var isClipping: Bool = false
        package var movesTogether = false, holdsRows = false
        package var followSlide: ((CABasicAnimation) -> Void)?
    }

    private var batch = LoomRowBatch()
    package private(set) var captured: [AnyHashable: LoomRowCapture] = [:]
    private var ghosts: [AnyHashable: (image: CGImage, frame: CGRect)] = [:]
    private var fading: [AnyHashable: CALayer] = [:]
    private var pending = LoomRowMotionPlan(), began = 0.0
    public var scheduleRestore: (TimeInterval, @escaping () -> Void) -> Void = { delay, work in
        DispatchQueue.main.asyncAfter(deadline: .now() + delay, execute: work)
    }

    public init(policy: Policy) { self.policy = policy }

    public func begin<Host: LoomRowMotionHost>(view: Host?, removing: Set<AnyHashable> = [], reshaping: Set<AnyHashable> = [], targets: (Host, CALayer) -> [AnyHashable: Target]) {
        batch.update(LoomBeginRows, rescaling: view?.isRescaling == true)
        guard batch.capture, let view, let root = view.layer else { return }
        let targets = targets(view, root)
        guard !targets.isEmpty else { return }
        began = CACurrentMediaTime()
        let margins = view.renderMargins
        batch.update(LoomRaiseMargin, keep: margins.keep, height: view.bounds.height)
        if batch.margin.isFinite { view.renderMargins = (margins.create, batch.margin) }
        func frames(of layers: [CALayer], including include: (CALayer) -> Bool = { _ in true }) -> [ObjectIdentifier: CGRect] {
            layers.reduce(into: [:]) { if include($1) { $0[ObjectIdentifier($1)] = Self.frame(of: $1, presented: true, in: root) } }
        }
        for (id, target) in targets {
            let drawnFrames = !target.movesTogether ? frames(of: target.layers) {
                LoomRowMotionRuntimePlan.shouldCaptureDrawnLayer(isLayerless: target.isLayerless, isFirst: $0 === target.layers.first)
            } : [:]
            var inner: [ObjectIdentifier: CGFloat] = [:]
            if reshaping.contains(id) {
                let motion = Self.innerMotion(presented: true, root: root)
                for layer in target.layers { motion.capture(layer, into: &inner) }
            }
            captured[id] = LoomRowCapture(frame: target.frame, wasClipping: target.isClipping, drawnFrames: drawnFrames, nativeFrames: frames(of: target.natives), inner: inner)
            if removing.contains(id), let image = Self.snapshot(target, root: root, in: view) {
                ghosts[id] = (image, target.frame)
            }
        }
    }

    public func end<Host: LoomRowMotionHost>(_ motion: LoomRowMotionPlan, view: Host?, targets: (Host, CALayer) -> [AnyHashable: Target]) {
        pending.merge(motion)
        batch.update(LoomEndRows, motion: !pending.isEmpty, fading: !fading.isEmpty, rescaling: view?.isRescaling == true)
        guard batch.finish else { return }
        defer {
            if let view { restoreKeepMargin(in: view) }
            captured.removeAll(keepingCapacity: true)
            ghosts.removeAll(keepingCapacity: true)
            pending = LoomRowMotionPlan()
        }
        let motion = pending
        guard batch.animate || batch.clear, let view, let root = view.layer else { return }
        let targets = targets(view, root)
        if batch.clear {
            for id in targets.keys { fading.removeValue(forKey: id)?.removeFromSuperlayer() }
            guard batch.animate else { return }
        }
        let down = LoomRowMotionRuntimePlan.verticalDirection(isFlipped: view.isFlipped)
        let held = motion.anchor.flatMap { anchor in
            targets[anchor].flatMap { target in
                captured[anchor]?.heldShift(to: target.frame, drawnBy: target.isLayerless ? target.layers : nil) { LoomLayerPresentation.owned($0) < self.began ? Self.frame(of: $0, presented: false, in: root) : nil }
            }
        } ?? 0
        LoomLayerTransaction.begin()
        var parts: [LoomRowPart] = []
        for (id, target) in targets {
            let previous = captured[id]
            if target.holdsRows, previous?.drawnFrames.isEmpty == false { target.layers.first?.superlayer?.removeAnimation(forKey: Self.positionKey) }
            parts.removeAll(keepingCapacity: true)
            parts.reserveCapacity(target.layers.count + target.natives.count)
            func append(_ layer: CALayer, native: Bool) {
                var part = LoomRowPart()
                part.native = native
                part.opacity = Double(layer.opacity)
                let key = ObjectIdentifier(layer)
                let old = native ? previous?.nativeFrames[key] : LoomLayerPresentation.owned(layer) < began ? previous?.drawnFrames[key] : nil
                part.before = LoomControlRect(old)
                part.after = LoomControlRect(old != nil || target.holdsRows && previous?.drawnFrames.isEmpty == false || previous?.inner.isEmpty == false ? Self.frame(of: layer, presented: false, in: root) : nil)
                if let start = travelStart(of: layer), let parent = layer.superlayer {
                    let shown = LoomLayerPresentation.geometry(of: layer, at: start, excluding: [Self.positionKey, Self.enterKey, LoomRowMotionRuntimePlan.glideKey, "position"]).position
                    let rest = root.convert(layer.position, from: parent), from = root.convert(shown, from: parent)
                    part.dy = from.y - rest.y
                    part.after.x += from.x - rest.x
                    part.after.y += part.dy
                }
                part.grows = motion.resizes && layer.animation(forKey: "bounds") != nil
                part.hostView = layer.delegate is NSView
                parts.append(part)
            }
            for layer in target.layers { append(layer, native: false) }
            for layer in target.natives { append(layer, native: true) }
            let step = policy.step(of: id, in: motion, captured: previous, target: target.frame, hosted: false, down: down, held: held,
                                   viewport: target.holdsRows, visible: target.frame.offsetBy(dx: 0, dy: held).intersects(root.bounds), parts: &parts)
            for (index, part) in parts.enumerated() {
                let layer = part.native ? target.natives[index - target.layers.count] : target.layers[index]
                if step.unclip, !part.native, layer.mask?.name == Self.clipKey { layer.mask = nil }
                if part.cancelPosition { layer.removeAnimation(forKey: "position") }
                if let parent = layer.superlayer {
                    switch part.path {
                    case LoomRowNative:
                        move(layer, from: part.before.tokenRect, to: part.after.tokenRect, root: root)
                    case LoomRowDrawn:
                        let from = parent.convert(part.before.tokenRect.origin, from: root)
                        let to = parent.convert(part.after.tokenRect.origin, from: root)
                        move(layer, delta: CGPoint(x: from.x - to.x, y: from.y - to.y))
                    case LoomRowSlide, LoomRowEnter:
                        move(layer, delta: CGPoint(x: 0, y: part.dy * Self.axisSign(from: root, to: parent)), entering: part.path == LoomRowEnter)
                    default: break
                    }
                    if part.resize {
                        var old = layer.bounds
                        old.size.height = part.before.height
                        let bounds = Self.boundsAnimation(from: old, to: layer.bounds)
                        bounds.duration = policy.duration
                        bounds.timingFunction = policy.timing
                        layer.add(bounds, forKey: Self.boundsKey)
                    }
                    if step.holdsParts, !part.native, let previous {
                        holdInner(layer, start: part.innerStart, end: part.innerEnd, captured: previous.inner, root: root, shift: held)
                    }
                }
                if part.fade != 0 { layer.add(Self.opacity(from: 0, to: part.fade == 1 ? nil : 1, duration: policy.duration), forKey: Self.fadeKey) }
                if step.clips, !part.native { clip(layer, step, root: root) }
            }
            if step.follow != 0 {
                target.followSlide?(Self.slide(from: CGPoint(x: 0, y: step.follow), duration: policy.duration, timing: policy.timing))
            }
        }
        for (id, ghost) in ghosts {
            batch.update(LoomFadeGhost, present: targets[id] != nil, fadeOut: motion.fadeOut.contains(id))
            guard batch.ghost else { continue }
            let layer = CALayer()
            layer.contents = ghost.image
            layer.contentsGravity = .resize
            layer.frame = ghost.frame
            layer.zPosition = 1
            fading.updateValue(layer, forKey: id)?.removeFromSuperlayer()
            root.addSublayer(layer)
            layer.opacity = 0
            fadeOutGhost(layer, id: id)
        }
        LoomLayerTransaction.commit()
    }

    package static func cancelEntrance(on layers: [CALayer]) {
        for layer in layers {
            for key in [fadeKey, positionKey, enterKey, boundsKey] where layer.animation(forKey: key) is CABasicAnimation {
                layer.removeAnimation(forKey: key)
            }
        }
    }

    private func fadeOutGhost(_ layer: CALayer, id: AnyHashable) {
        let animation = Self.opacity(from: 1, to: 0, duration: policy.duration)
        animation.delegate = LoomAnimationCompletion { [weak self, weak layer] _ in
            layer?.removeFromSuperlayer()
            if let self, self.fading[id] === layer { self.fading.removeValue(forKey: id) }
        }
        layer.add(animation, forKey: Self.fadeKey)
    }

    private static func opacity(from: Float, to: Float?, duration: Double) -> CABasicAnimation {
        let animation = CABasicAnimation("opacity", from: NSNumber(value: from), to: to.map(NSNumber.init(value:)), seconds: duration, curve: .init(name: .easeOut))
        animation.fillMode = .forwards
        return animation
    }

    private func clip(_ layer: CALayer, _ step: LoomRowTrack, root: CALayer) {
        let reused = layer.mask?.name == Self.clipKey ? layer.mask : nil
        guard layer.mask == nil || reused != nil else { return }
        let start = layer.convert(step.clipFrom.tokenRect, from: root)
        let end = layer.convert(step.clipTo.tokenRect, from: root)
        let mask = reused ?? CALayer()
        LoomLayerTransaction.begin(animated: false)
        mask.name = Self.clipKey
        mask.backgroundColor = NSColor.black.cgColor
        mask.frame = end
        layer.mask = mask
        LoomLayerTransaction.commit()
        let bounds = Self.boundsAnimation(from: CGRect(origin: .zero, size: start.size), to: CGRect(origin: .zero, size: end.size))
        let position = Self.positionAnimation(from: CGPoint(x: start.midX, y: start.midY), to: CGPoint(x: end.midX, y: end.midY))
        let group = CAAnimationGroup()
        group.animations = [bounds, position]
        group.duration = policy.duration
        group.timingFunction = policy.timing
        group.delegate = LoomAnimationCompletion { [weak layer, weak mask] finished in
            guard let layer, let mask, layer.mask === mask else { return }
            if finished || mask.animation(forKey: LoomRowMotion.clipKey) == nil { layer.mask = nil }
        }
        mask.removeAnimation(forKey: Self.clipKey)
        mask.add(group, forKey: Self.clipKey)
    }

    private func restoreKeepMargin(in view: some LoomRowMotionHost) {
        guard batch.restores else { return }
        scheduleRestore(policy.duration) { [weak self, weak view, token = batch.generation] in
            guard let self else { return }
            self.batch.update(LoomRestoreMargin, keep: view?.renderMargins.keep ?? .nan, token: token)
            if let view, self.batch.margin.isFinite { view.renderMargins = (view.renderMargins.create, self.batch.margin) }
        }
    }

    public func move(_ layer: CALayer, from old: CGRect, to new: CGRect, root: CALayer) {
        guard let superlayer = layer.superlayer else { return }
        let a = superlayer.convert(old, from: root).origin
        let b = superlayer.convert(new, from: root).origin
        move(layer, delta: CGPoint(x: a.x - b.x, y: a.y - b.y))
    }

    private func move(_ layer: CALayer, delta: CGPoint, entering: Bool = false) {
        layer.removeAnimation(forKey: Self.positionKey)
        layer.removeAnimation(forKey: Self.enterKey)
        guard delta != .zero else { return }
        let animation = Self.slide(from: delta, duration: policy.duration, timing: policy.timing)
        if let start = travelStart(of: layer) { animation.beginTime = layer.convertTime(start, from: nil) }
        layer.add(animation, forKey: entering ? Self.enterKey : Self.positionKey)
    }

    private func travelStart(of layer: CALayer) -> Double? {
        let travel = layer.animationKeys()?.lazy.compactMap { layer.animation(forKey: $0) as? CAPropertyAnimation }.first { $0.keyPath?.hasPrefix("transform.translation") == true }
        return travel.map { max(began, layer.convertTime($0.beginTime, to: nil)) }
    }

    private static func boundsAnimation(from start: CGRect, to end: CGRect) -> CABasicAnimation {
        CABasicAnimation("bounds", from: NSValue(rect: start), to: NSValue(rect: end))
    }

    public static func positionAnimation(from start: CGPoint, to end: CGPoint) -> CABasicAnimation {
        CABasicAnimation("position", from: NSValue(point: start), to: NSValue(point: end))
    }

    public static func slide(from offset: CGPoint, duration: Double, timing: CAMediaTimingFunction) -> CABasicAnimation {
        let animation = positionAnimation(from: offset, to: .zero)
        animation.isAdditive = true
        animation.duration = duration
        animation.timingFunction = timing
        return animation
    }

    public static func verticalKeyframes(values: [NSValue], keyTimes: [NSNumber], duration: Double) -> CAKeyframeAnimation {
        let animation = CAKeyframeAnimation("position", values: values, times: keyTimes, seconds: duration)
        animation.isAdditive = true
        return animation
    }

    private static func innerMotion(presented: Bool, root: CALayer, shift: CGFloat = 0) -> LoomRowInnerMotion<CALayer> {
        LoomRowInnerMotion(children: { $0.sublayers ?? [] }, top: { (frame(of: $0, presented: presented, in: root)?.minY).map { $0 + shift } })
    }

    private static func movesItself(_ layer: CALayer) -> Bool {
        for key in layer.animationKeys() ?? [] where key != innerKey && key != positionKey && key != enterKey {
            guard let animation = layer.animation(forKey: key) as? CAPropertyAnimation, let path = animation.keyPath else { continue }
            if LoomRowLayers.movesLayer(path) { return true }
        }
        return false
    }

    private func holdInner(_ layer: CALayer, start: CGFloat, end: CGFloat, captured: [ObjectIdentifier: CGFloat], root: CALayer, shift: CGFloat) {
        Self.innerMotion(presented: false, root: root, shift: shift).hold(layer, start: start, end: end, captured: captured, isNew: { LoomLayerPresentation.owned($0) >= self.began }, movesItself: Self.movesItself) { child, parent, distance in
            child.removeAnimation(forKey: Self.innerKey)
            guard distance != 0 else { return }
            child.add(Self.slide(from: NSMakePoint(0, distance * Self.axisSign(from: root, to: parent)), duration: policy.duration, timing: policy.timing), forKey: Self.innerKey)
        }
    }

    private static func axisSign(from root: CALayer, to target: CALayer) -> CGFloat {
        let a = target.convert(CGPoint(x: 0, y: 0), from: root)
        let b = target.convert(CGPoint(x: 0, y: 1), from: root)
        return b.y - a.y >= 0 ? 1 : -1
    }

    public static func frame(of layer: CALayer, presented: Bool, in root: CALayer) -> CGRect? {
        guard let superlayer = layer.superlayer else { return nil }
        guard presented else { return root.convert(layer.frame, from: superlayer) }
        let key = LoomRowMotionRuntimePlan.glideKey, content = gliding(above: layer, below: root)
        if !LoomLayerPresentation.evaluatesAnimations, layer.animation(forKey: key) == nil, let presentation = layer.presentation(), LoomLayerPresentation.owned(presentation) == LoomLayerPresentation.owned(layer), let ancestor = root.presentation() {
            if let content, let moving = content.presentation() {
                return root.convert(presentation.convert(presentation.bounds, to: moving), from: content)
            }
            return presentation.convert(presentation.bounds, to: ancestor)
        }
        return LoomLayerPresentation.frame(of: layer, in: root, through: content, excluding: key)
    }

    private static func gliding(above layer: CALayer, below root: CALayer) -> CALayer? {
        var node = layer.superlayer
        while let current = node, current !== root, current.animation(forKey: LoomRowMotionRuntimePlan.glideKey) == nil { node = current.superlayer }
        return node === root ? nil : node
    }

    package static func drawnTarget(frame initial: CGRect, layerless: Bool, root: CALayer, presented: Bool, shownBy layers: [CALayer]?, natives: [CALayer] = []) -> Target? {
        guard let layers, !layers.isEmpty || !natives.isEmpty else { return nil }
        var frame = initial
        var isClipping = false
        if presented {
            if let moving = (layers + natives).first(where: { ($0.animation(forKey: positionKey) ?? $0.animation(forKey: enterKey)) != nil && !movesItself($0) }),
               let from = Self.frame(of: moving, presented: true, in: root), let to = Self.frame(of: moving, presented: false, in: root) {
                frame.origin.y += from.minY - to.minY
            }
            if let layer = layers.first(where: { $0.mask?.name == clipKey }), let mask = layer.mask, let shown = LoomLayerPresentation.shownBounds(of: mask) {
                frame.size.height = layer.convert(CGRect(origin: .zero, size: shown.size), to: root).height
                isClipping = true
            }
        }
        return Target(layers: layers, frame: frame, isLayerless: layerless, natives: natives, isClipping: isClipping)
    }

    private static func snapshot(_ target: Target, root: CALayer, in host: some LoomRowMotionHost) -> CGImage? {
        let layers = target.layers + target.natives
        guard layers.contains(where: { !$0.isHidden }) else { return nil }
        return host.rowImage(of: layers, in: target.frame, relativeTo: root)
    }
}
