import AppKit
import LoomApp
import Metal
import QuartzCore
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomCoreAnimation
@testable import LoomCoreAnimationCA
@testable import LoomNavigation
@testable import LoomTools
@testable import LoomUI
import class LoomUI.LoomLayerHost

extension XCTestCase {
    static func fixture(_ name: String) throws -> String {
        try String(contentsOf: URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent().appendingPathComponent("Fixtures/\(name).loom"), encoding: .utf8)
    }
}


class LoomUITestCase: XCTestCase {
    var windows: [NSWindow] = []

    override class func setUp() {
        super.setUp()
        LoomCompilation.useInProcessCompiler()
    }

    override func tearDown() {
        windows.forEach { $0.contentView = nil; $0.close() }
        windows = []
        super.tearDown()
    }

    @discardableResult
    func keepWindow(_ view: NSView? = nil, frame: NSRect? = nil, style: NSWindow.StyleMask = .borderless, deferred: Bool = false) -> NSWindow {
        windows.append(makeWindow(view, frame: frame, style: style, deferred: deferred))
        return windows[windows.count - 1]
    }

}

func makeWindow(_ view: NSView? = nil, frame: NSRect? = nil, style: NSWindow.StyleMask = .borderless, deferred: Bool = false) -> NSWindow {
    NSWindow(view, frame: frame, style: style, deferred: deferred)
}

extension NSWindow {
    convenience init(_ view: NSView? = nil, frame: NSRect? = nil, style: NSWindow.StyleMask = .borderless, deferred: Bool = false) {
        self.init(contentRect: frame ?? view?.frame ?? .zero, styleMask: style, backing: .buffered, defer: deferred)
        isReleasedWhenClosed = false
        if let view { contentView = view }
    }
}

extension LoomUITestCase {
    func host(_ view: LoomMacPageView) {
        keepWindow(view)
    }
}

class HostedTransitionTestCase: LoomUITestCase {
    var made: [String: EmptyControl] = [:]

    func view(_ transition: String) throws -> LoomMacPageView {
        try opening("Media(\"page\").frame(width: 120, height: 80).transition(\"\(transition)\").id(\"page\")")
    }

    func opening(_ content: String, over shown: String = "") throws -> LoomMacPageView {
        let view = try hostedPage("state open = false\nZStack(alignment: .topLeading) {\n\(shown)\nif open {\n\(content)\n}\n}.frame(width: 300, height: 300)") { [unowned self] element, _ in
            let control = EmptyControl(layerBacked: true)
            made[element.image] = control
            return control
        }
        return view
    }

    func waitUntilRemoved(_ view: NSView) {
        let deadline = Date().addingTimeInterval(5)
        while view.superview != nil && Date() < deadline {
            RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.01))
        }
    }
}

class StepSliderTestCase: LoomUITestCase {
    override func setUp() {
        super.setUp()
        let lens = LoomControlLens.enabled
        LoomControlLens.enabled = { false }
        addTeardownBlock { LoomControlLens.enabled = lens }
    }
}

class OneWindowTestCase: LoomUITestCase {
    var window: NSWindow?

    override func tearDown() {
        window?.contentView = nil
        window?.close()
        window = nil
        super.tearDown()
    }
}

class VisibleWindowTestCase: OneWindowTestCase {
    var ignoredOcclusion = false

    override func setUp() {
        super.setUp()
        ignoredOcclusion = LoomFrameClock.assumeVisible
        LoomFrameClock.assumeVisible = true
    }

    override func tearDown() {
        LoomFrameClock.assumeVisible = ignoredOcclusion
        super.tearDown()
    }
}

class PagerSwipeTestCase: VisibleWindowTestCase {
    static let source = """
    state page = 0
    state pos = 0.0
    state anim = false
    state positions = []
    VStack(spacing: 0) {
        Segments(titles: ["One", "Two", "Three"], selected: page, position: pos, compact: true).frame(width: 300, height: 30).id("tabs")
        Pager(selection: $page) {
            ScrollView { VStack(spacing: 0) { for i in range(30) { Text("a\\(i)").frame(height: 40) } } }.id("p0")
            ScrollView { VStack(spacing: 0) { for i in range(30) { Text("b\\(i)").frame(height: 40) } } }.id("p1")
            ScrollView { VStack(spacing: 0) { for i in range(30) { Text("c\\(i)").frame(height: 40) } } }.id("p2")
        }.onPage {
            pos = position
            anim = animated
            positions.append(position)
        }.fillWidth().fillHeight().id("pager")
    }
    on key(name) { if name == "tab" { page = (page + 1) % 3 } }
    """

    func make(_ source: String, native: Bool = true, media: LoomNativeControlFactory? = nil, shown: Bool = false, rtl: Bool = false) throws -> LoomMacPageView {
        let view = openPage(document: try LoomCompiler.compile(source), frame: NSRect(x: 0, y: 0, width: 400, height: 330), media: media)
        if rtl { view.userInterfaceLayoutDirection = .rightToLeft }
        let window = makeWindow(view)
        self.window = window
        if shown { window.orderFrontRegardless() }
        view.updateNow()
        if shown { RunLoop.current.run(until: Date().addingTimeInterval(0.2)) }
        return view
    }

    static let began: Int64 = 1, changed: Int64 = 2, ended: Int64 = 4
    static var clock: UInt64 = 3_000_000_000_000

    func wheel(dx: CGFloat = 0, dy: Int32 = 0, phase: Int64, momentum: Int64 = 0, ms: UInt64) -> NSEvent {
        fingerWheel(dx, dy: dy, phase: phase, momentum: momentum, at: Self.clock + ms * 1_000_000)
    }

    func swipe(_ view: LoomMacPageView, at p: CGPoint, dx: CGFloat = -60, finish: Bool = true) {
        var steps: [(CGFloat, Int64, UInt64)] = [(0, Self.began, 0), (dx, Self.changed, 16), (dx, Self.changed, 32), (dx, Self.changed, 48)]
        if finish { steps.append((0, Self.ended, 600)) }
        for (delta, phase, ms) in steps { view.scrollWheel(with: wheel(dx: delta, phase: phase, ms: ms), at: p) }
        Self.clock += 10_000_000_000
    }
}

extension LoomRustSession {
    func headers(_ list: Element) throws -> (sticky: [Int]?, fixed: Bool) {
        guard list.rowCount > 0 else { return (nil, false) }
        let id = try XCTUnwrap(list.scrollInstance)
        var reply = try XCTUnwrap(handle?.observe([.string("stickyRows"), .int(Int(truncatingIfNeeded: id))]))
        let fixed = try XCTUnwrap(reply.byte()), sticky = try XCTUnwrap(reply.counts())
        XCTAssertTrue(reply.isAtEnd)
        return (sticky.isEmpty ? nil : sticky, fixed == 1)
    }
}

func paintRows(_ view: LoomMacPageView, _ list: Element) throws -> Range<Int> {
    view.updateNow()
    var r = try XCTUnwrap(view.session.handle?.observe([.string("paintRows"), .int(Int(list.node))]))
    return try XCTUnwrap(r.count())..<XCTUnwrap(r.count())
}

func adoptPlacedRows(_ view: LoomMacPageView) -> Bool {
    view.updateNow()
    return view.readElements() != nil
}

func set(_ view: any LoomPageView, _ name: String, _ value: Value) {
    view.runtime.set(name, value)
    view.updateNow()
}

func picture(of layer: CALayer, _ frame: CGRect, scale: CGFloat = 2, bytesPerRow: Int = 0) throws -> Data {
    let context = try XCTUnwrap(CGContext(data: nil, width: Int(frame.width * scale), height: Int(frame.height * scale), bitsPerComponent: 8, bytesPerRow: bytesPerRow,
                                          space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
    context.translateBy(x: -frame.minX * scale, y: frame.maxY * scale)
    context.scaleBy(x: scale, y: -scale)
    layer.render(in: context)
    return try XCTUnwrap(context.makeImage()?.dataProvider?.data as Data?)
}

func coreAnimationImage(of layer: CALayer) throws -> NSBitmapImageRep {
    guard let device = MTLCreateSystemDefaultDevice(), let queue = device.makeCommandQueue() else { throw XCTSkip("no Metal device") }
    let descriptor = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: .bgra8Unorm, width: Int(layer.bounds.width), height: Int(layer.bounds.height), mipmapped: false)
    descriptor.usage = [.renderTarget, .shaderRead]
    let texture = try XCTUnwrap(device.makeTexture(descriptor: descriptor))
    let space = try XCTUnwrap(CGColorSpace(name: CGColorSpace.sRGB))
    let renderer = CARenderer(mtlTexture: texture, options: [kCARendererColorSpace: space, kCARendererMetalCommandQueue: queue])
    renderer.layer = layer
    renderer.bounds = layer.bounds
    CATransaction.flush()
    renderer.beginFrame(atTime: CACurrentMediaTime(), timeStamp: nil)
    renderer.addUpdate(layer.bounds)
    renderer.render()
    renderer.endFrame()
    let done = try XCTUnwrap(queue.makeCommandBuffer())
    done.commit()
    done.waitUntilCompleted()
    let image = try XCTUnwrap(CIImage(mtlTexture: texture, options: [.colorSpace: space]))
    return NSBitmapImageRep(cgImage: try XCTUnwrap(CIContext().createCGImage(image, from: image.extent, format: .RGBA8, colorSpace: space)))
}

func event(_ view: NSView, _ type: NSEvent.EventType, _ p: CGPoint, clicks: Int = 1, flags: NSEvent.ModifierFlags = [], pressure: Float = 1, at time: Double? = nil) -> NSEvent {
    NSEvent.mouseEvent(with: type, location: view.convert(p, to: nil), modifierFlags: flags, timestamp: time ?? ProcessInfo.processInfo.systemUptime, windowNumber: view.window?.windowNumber ?? 0, context: nil, eventNumber: 0, clickCount: clicks, pressure: pressure)!
}

func hoverPointer(_ view: any LoomPageView, _ p: CGPoint) {
    view.mouseMoved(with: event(view, .mouseMoved, p, clicks: 0, pressure: 0))
}

func send(_ type: NSEvent.EventType, to view: LoomPlatformView, _ p: CGPoint, clicks: Int = 1, at time: Double) {
    let mouse = event(view, type, p, clicks: type == .mouseMoved ? 0 : clicks, pressure: type == .leftMouseDown || type == .leftMouseDragged ? 1 : 0, at: time)
    switch type {
    case .leftMouseDown: view.mouseDown(with: mouse)
    case .leftMouseUp: view.mouseUp(with: mouse)
    case .leftMouseDragged: view.mouseDragged(with: mouse)
    default: view.mouseMoved(with: mouse)
    }
}

func bytes(_ image: CGImage) -> [UInt8] {
    let w = image.width, h = image.height
    var out = [UInt8](repeating: 0, count: w * h * 4)
    let ctx = CGContext(data: &out, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4, space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    ctx.setBlendMode(.copy)
    ctx.draw(image, in: CGRect(x: 0, y: 0, width: w, height: h))
    return out
}

func rendered(_ source: String, width: CGFloat, height: CGFloat, theme: LoomTheme = .light, state: [String: Value] = [:], images: LoomImageSource? = nil, trust: LoomTrust = .untrusted, encoded: Bool = false) throws -> LoomMacPageView {
    try openPage(source, width: width, height: height, theme: theme, state: state, images: images, trust: trust, encoded: encoded)
}

func make(_ source: String, width: CGFloat = 400, height: CGFloat = 600) throws -> LoomMacPageView { try rendered(source, width: width, height: height) }

extension LoomShaderState {
    func picture(over content: MTLTexture? = nil, time: Float = 0) throws -> CGImage {
        let shaders = LoomShaders.shared
        let frame = try XCTUnwrap(self.frame(XCTUnwrap(programs(shaders)), over: content, time: time))
        let target = try XCTUnwrap(shaders.makeTexture(width: frame.list.width, height: frame.list.height, renderTarget: true))
        let buffer = try XCTUnwrap(shaders.queue?.makeCommandBuffer())
        XCTAssertTrue(frame.draw(into: target, in: buffer))
        buffer.commit()
        buffer.waitUntilCompleted()
        XCTAssertNil(buffer.error)
        return try XCTUnwrap(LoomShaders.readBack(target))
    }
}

struct ShadedPage {
    let host: LoomLayerHost
    let state: LoomShaderState

    init(_ document: Document, width: CGFloat, height: CGFloat, scale: CGFloat = 1) throws {
        host = LoomLayerHost(document: document, size: CGSize(width: width, height: height), trust: .app, scale: scale)
        host.updateNow()
        state = try XCTUnwrap(loomLayer(in: XCTUnwrap(host.element(id: "target")?.renderObject as? CALayer))?.shader)
    }

    init(_ element: String, width: CGFloat, height: CGFloat, scale: CGFloat = 1) throws {
        var document = try LoomCompiler.compile(element + ".frame(width: \(width), height: \(height)).id(\"target\")", trust: .app)
        try LoomShaderBuild.embedLibrary(&document, file: "target.loom")
        try self.init(document, width: width, height: height, scale: scale)
    }
}

func shaderTexture(_ image: CGImage) throws -> MTLTexture {
    let context = try XCTUnwrap(LoomShaderState.context(image.width, image.height))
    context.draw(image, in: CGRect(x: 0, y: 0, width: image.width, height: image.height))
    let texture = try XCTUnwrap(LoomShaders.shared.makeTexture(width: image.width, height: image.height))
    texture.replace(region: MTLRegionMake2D(0, 0, image.width, image.height), mipmapLevel: 0, withBytes: try XCTUnwrap(context.data), bytesPerRow: context.bytesPerRow)
    return texture
}

class Counter {
    private let lock = NSLock()
    private var main = 0
    private var background = 0
    func record() {
        lock.lock()
        if Thread.isMainThread { main += 1 } else { background += 1 }
        lock.unlock()
    }
    var counts: (main: Int, background: Int) {
        lock.lock()
        defer { lock.unlock() }
        return (main, background)
    }
}

class FlippedContainer: NSView {
    override var isFlipped: Bool { true }
}

func loomLayer(in layer: CALayer) -> LoomLayer? {
    sequence(first: layer) { $0.sublayers?.first }.first { $0 is LoomLayer } as? LoomLayer
}

func slot(_ view: any LoomPageView, _ name: String) -> Value {
    view.runtime.value(of: name) ?? .null
}

func click(_ point: CGPoint, _ w: NSWindow) {
    for (type, pressure) in [(NSEvent.EventType.leftMouseDown, Float(1)), (.leftMouseUp, 0)] {
        let event = NSEvent.mouseEvent(with: type, location: point, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: w.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: pressure)!
        NSApplication.shared.postEvent(event, atStart: true)
        let current = NSApplication.shared.nextEvent(matching: type == .leftMouseDown ? .leftMouseDown : .leftMouseUp, until: .distantPast, inMode: .default, dequeue: true) ?? event
        w.sendEvent(current)
    }
}

struct Seeded: RandomNumberGenerator {
    var state: UInt64

    mutating func next() -> UInt64 {
        state = state &* 6364136223846793005 &+ 1442695040888963407
        return state ^ (state >> 29)
    }

    mutating func pick<T>(_ values: [T]) -> T { values[Int.random(in: values.indices, using: &self)] }
    mutating func chance(_ share: Double) -> Bool { Double.random(in: 0..<1, using: &self) < share }
}

func wheel(dy: Int32 = 0, dx: Int32 = 0, phase: Int64 = 0, momentum: Int64 = 0, scrollCount: Int64 = 0, lines: Bool = false, at time: Double? = nil) -> NSEvent {
    let cg = CGEvent(scrollWheelEvent2Source: nil, units: lines ? .line : .pixel, wheelCount: 2, wheel1: dy, wheel2: dx, wheel3: 0)!
    cg.setIntegerValueField(.scrollWheelEventScrollPhase, value: phase)
    cg.setIntegerValueField(.scrollWheelEventMomentumPhase, value: momentum)
    cg.setIntegerValueField(.scrollWheelEventScrollCount, value: scrollCount)
    if let time {
        cg.timestamp = CGEventTimestamp(time * 1e9)
        if abs(NSEvent(cgEvent: cg)!.timestamp - time) > 0.001 {
            var info = mach_timebase_info()
            mach_timebase_info(&info)
            cg.timestamp = CGEventTimestamp(time * 1e9 * Double(info.denom) / Double(info.numer))
        }
    }
    return NSEvent(cgEvent: cg)!
}

func fingerWheel(_ finger: CGFloat, dy: Int32 = 0, phase: Int64, momentum: Int64 = 0, at nanoseconds: UInt64) -> NSEvent {
    wheel(dy: dy, dx: Int32(LoomPlatformView.isScrollInverted ? finger : -finger), phase: phase, momentum: momentum, at: (Double(nanoseconds) + 0.5) / 1e9)
}

func gesture(_ dy: Int32, phase: Int64 = 2, momentum: Int64 = 0) throws -> NSEvent { wheel(dy: dy, phase: phase, momentum: momentum) }

func continuousWheel(phase: Int64, y: Int32 = 0, momentum: Int64 = 0) throws -> NSEvent {
    wheel(dy: y, phase: phase, momentum: momentum)
}

class ClosureLink: NSObject {
    let action: () -> Void

    init(action: @escaping () -> Void) {
        self.action = action
    }
}

func pixels(_ image: CGImage) -> [UInt8] {
    let w = image.width, h = image.height
    let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4, space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    ctx.draw(image, in: CGRect(x: 0, y: 0, width: w, height: h))
    guard let data = ctx.makeImage()?.dataProvider?.data as Data? else { return [] }
    return [UInt8](data)
}

func event(_ dy: CGFloat, dx: CGFloat = 0, phase: Int64, momentum: Int64 = 0, scrollCount: Int64 = 0, continuous: Bool = true, at time: Double) throws -> NSEvent {
    wheel(dy: Int32(dy.rounded()), dx: Int32(dx.rounded()), phase: phase, momentum: momentum, scrollCount: scrollCount, lines: !continuous, at: time)
}

func swipe(_ sections: LoomSections, _ phase: Int64, finger: Int32) throws -> Bool {
    sections.handleScrollEvent(wheel(dx: LoomPlatformView.isScrollInverted ? finger : -finger, phase: phase))
}

class FramedBox: LoomHostFramedControl {
    let view = NSView()
    var slots: [CGRect] = []
    func update(_ element: LoomMediaSlot, theme: LoomTheme, animated: Bool) {}
    func slotChanged(_ frame: CGRect) { slots.append(frame) }
}

func hit(_ container: NSView, _ p: CGPoint) -> NSView? {
    container.hitTest(container.convert(p, to: container.superview))
}

func settle() {
    for _ in 0..<3 { RunLoop.main.run(until: Date().addingTimeInterval(0.02)) }
}

func segmentInteraction(_ view: LoomMacPageView, _ id: String = "tabs") throws -> (tracking: Bool, lifted: Bool, offset: Double, limit: Double) {
    view.updateNow()
    let page = try XCTUnwrap(view.session.handle)
    var state = try XCTUnwrap(page.observe([.string("segmentInteraction"), .string(id)]))
    return try (XCTUnwrap(state.byte()) != 0, XCTUnwrap(state.byte()) != 0, XCTUnwrap(state.double()), XCTUnwrap(state.double()))
}

func segmentSelection(_ view: LoomMacPageView, _ id: String = "tabs") throws -> (index: Int?, frame: CGRect?, moving: Bool, slots: [CGRect]) {
    view.updateNow()
    let page = try XCTUnwrap(view.session.handle)
    var state = try XCTUnwrap(page.observe([.string("segmentSelection"), .string(id)]))
    let index = try XCTUnwrap(state.count()), moving = try XCTUnwrap(state.byte())
    let frame = state.isAtEnd && index == 0 ? nil : try XCTUnwrap(state.rect())
    var layout = try XCTUnwrap(page.observe([.string("segmentSlots"), .string(id)]))
    XCTAssertNotNil(layout.rect())
    let slots = try XCTUnwrap(layout.items(minimum: 32) { $0.rect() })
    XCTAssertTrue(layout.isAtEnd)
    return (index == 0 ? nil : index - 1, frame, moving != 0, slots)
}

func click(_ view: LoomMacPageView, _ p: CGPoint) {
    view.mouseDown(with: event(view, .leftMouseDown, p))
    view.mouseUp(with: event(view, .leftMouseUp, p))
}

func list(_ view: any LoomPageView, _ name: String) -> [Value] {
    if case let .list(items)? = view.runtime.value(of: name) { return items }
    return []
}

func open(_ view: any LoomPageView) {
    view.runtime.set("open", .bool(true))
    view.updateNow()
}

func close(_ view: any LoomPageView) {
    view.runtime.set("open", .bool(false))
    view.updateNow()
}

func number(_ view: LoomMacPageView, _ name: String) -> Double {
    view.runtime.value(of: name)?.asDouble ?? -1
}

func integer(_ view: any LoomPageView, _ name: String) -> Int {
    view.runtime.value(of: name)?.asInt ?? -1
}

func color(_ red: CGFloat, _ green: CGFloat, _ blue: CGFloat, _ alpha: CGFloat = 1) -> CGColor {
    CGColor(srgbRed: red, green: green, blue: blue, alpha: alpha)
}

func int(_ view: any LoomPageView, _ name: String) -> Int { view.runtime.value(of: name)?.asInt ?? -1 }

func rows(_ list: Element) -> [Int: Element] {
    Dictionary(uniqueKeysWithValues: list.children.compactMap { row in row.locals.last?.asInt.map { ($0, row) } })
}

func document(_ source: String) throws -> Document {
    try Document(data: LoomCompiler.compile(source).encoded())
}

func pumpIdle(_ view: LoomMacPageView) {
    for _ in 0..<20 { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.002)) }
}

func layerBackedView() -> NSView {
    let view = NSView()
    view.wantsLayer = true
    return view
}

func rows(_ key: String, _ layer: CALayer?, _ message: String = "") throws -> (path: String?, seconds: Double, at: (Double) -> Double) {
    let animation = try XCTUnwrap(layer?.animation(forKey: key) as? CAKeyframeAnimation, message), times = try XCTUnwrap(animation.keyTimes).map(\.doubleValue)
    let values = try XCTUnwrap(animation.values).map { value in
        (value as? NSNumber)?.doubleValue ?? (animation.keyPath == "transform" ? (value as? NSValue)?.caTransform3DValue.m11 : (value as? NSValue).map { $0.pointValue.x + $0.pointValue.y }) ?? .nan
    }
    return (animation.keyPath, animation.duration, { moment in
        let next = min(max(1, times.firstIndex { $0 >= moment } ?? 1), times.count - 1)
        return values[next - 1] + (values[next] - values[next - 1]) * (moment - times[next - 1]) / (times[next] - times[next - 1])
    })
}

class EmptyControl: LoomNativeControl {
    let view = NSView()
    let followsAncestorOpacity: Bool
    let followsAncestorMotion: Bool
    let followsAncestorTransforms: Bool

    init(layerBacked: Bool = false, followsOpacity: Bool = false, followsMotion: Bool = false, followsTransforms: Bool = false) {
        followsAncestorOpacity = followsOpacity
        followsAncestorMotion = followsMotion
        followsAncestorTransforms = followsTransforms
        if layerBacked { view.wantsLayer = true }
    }

    func update(_ element: LoomMediaSlot, theme: LoomTheme, animated: Bool) {}
}

final class ThemeRecordingControl: EmptyControl {
    var themes: [Bool] = []
    override func update(_ element: LoomMediaSlot, theme: LoomTheme, animated: Bool) { themes.append(theme.isDark) }
}

class HostTextTestCase: XCTestCase {
    override func tearDown() {
        LoomHostText.shared.removeAll()
        super.tearDown()
    }
}

extension XCTestCase {
    func awaitMain(after seconds: Double? = nil) {
        let turned = expectation(description: "main queue")
        if let seconds { DispatchQueue.main.asyncAfter(deadline: .now() + seconds) { turned.fulfill() } } else { DispatchQueue.main.async { turned.fulfill() } }
        wait(for: [turned], timeout: 10)
    }

    func hold<T>(_ old: T, _ new: T, _ write: @escaping (T) -> Void) {
        write(new)
        addTeardownBlock { write(old) }
    }

    func temporaryFolder() throws -> URL {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        addTeardownBlock { try? FileManager.default.removeItem(at: folder) }
        return folder
    }
}

func editorPage(_ frame: NSRect) -> LoomMacPageView {
    let app = LoomApplicationPage(id: nil, document: Document(), context: LoomUIContext(theme: .light, localize: { $0 }), initialState: [:], frame: frame, trust: .app)
    guard let view = app.platformView as? LoomMacPageView else { preconditionFailure("The editor needs a direct page") }
    view.backgroundToken = "clear"
    view.onWindowWillChange = { _ in withExtendedLifetime(app) {} }
    return view
}

func textKitEditor(_ size: CGSize, font: NSFont = .systemFont(ofSize: 15), container: NSTextContainer? = nil, inset: CGSize? = nil) -> (editor: LoomTextKitEditor, view: LoomMacPageView, window: NSWindow) {
    let window = NSWindow(contentRect: NSRect(origin: NSPoint(x: 120, y: 140), size: size), styleMask: [.borderless], backing: .buffered, defer: true)
    let view = editorPage(NSRect(origin: .zero, size: size))
    window.contentView?.addSubview(view)
    let editor = LoomTextKitEditor(attributes: [.font: font, .foregroundColor: NSColor.black], textContainer: container)
    editor.caretBlinkInterval = 0
    editor.isAutomaticSpellingCorrectionEnabled = false
    editor.isAutomaticQuoteSubstitutionEnabled = false
    editor.isAutomaticDashSubstitutionEnabled = false
    editor.isAutomaticTextReplacementEnabled = false
    if let inset { editor.textInset = inset }
    editor.attach(to: view)
    return (editor, view, window)
}

extension XCTestCase {
    func spokenElement(_ view: LoomMacPageView, where matches: (Element) -> Bool) -> LoomAccessibilityElement? {
        if view.window == nil {
            let window = makeWindow(view, frame: view.frame)
            addTeardownBlock { window.close() }
        }
        _ = view.readElements()
        func find(_ items: [Any]) -> LoomAccessibilityElement? {
            for case let item as LoomAccessibilityElement in items {
                if let identity = item.rustItem?.identity, let element = view.read.elements[identity], matches(element) { return item }
                if let found = find(item.accessibilityChildren() ?? []) { return found }
            }
            return nil
        }
        return find(view.accessibilityChildren() ?? [])
    }

    func isSameRow(_ a: Element, _ b: Element) -> Bool {
        a === b || a.node == b.node && a.locals == b.locals
    }

    func spokenElement(_ view: LoomMacPageView, of element: Element) -> LoomAccessibilityElement? {
        spokenElement(view) { isSameRow($0, element) }
    }

    func spokenActions(_ view: LoomMacPageView, _ element: Element) -> [NSAccessibilityCustomAction] {
        spokenElement(view, of: element)?.accessibilityCustomActions() ?? []
    }
}

final class TestSheet: PageEvents {
    let content: NSView
    private let document: Document, facts: LoomRecord, state: [String: Value]
    private(set) var events: [String] = []
    private(set) var page: Page?
    private(set) weak var view: (any LoomPageView)!
    private(set) weak var sheet: ModalSheet!
    var box: LoomPresentationHost { sheet.frame.box }

    init(_ content: NSView, _ document: Document, _ facts: LoomRecord = ["animated": false], state: [String: Value] = [:]) {
        (self.content, self.document, self.facts, self.state) = (content, document, facts, state)
    }

    func open(in window: NSWindow, covering parent: NSView? = nil) {
        let destination = LoomPlatformView.destination(id: "sheet", document: document, context: .init(theme: .light, localize: { $0 }), frame: .zero, trust: .app, over: window, covering: parent) { [unowned self] (view: LoomPlatformView) in
            guard let page = view as? any LoomPageView else { return }
            self.view = page
            page.media = { [content] element, _ in element.image == "modal:content" ? LoomHostedControl(content) : nil }
            sheet = ModalSheet.live.first { $0.frame.page === page }
        }
        do { page = try LoomApp.open(document: "sheet", in: destination, values: state.merging(["modal": .record(facts)]) { $1 }, environment: .init(), events: self) } catch { XCTFail("\(error)") }
    }

    func set(_ values: [String: Value]) {
        XCTAssertNoThrow(try page?.set(values))
        view?.updateNow()
    }

    func close() {
        page?.close()
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))
    }

    func action(_ page: Page, name: String, arguments: [Value]) { events.append(name == "modal" ? arguments[0].asString ?? "" : name) }
    func call(_ page: Page, request: Request, library: String, function: String, arguments: [Value]) {
        let takesFocus = function == "askFocus" && content.acceptsFirstResponder
        if takesFocus { sheet.window.makeFirstResponder(content) } else { events.append(function) }
        XCTAssertNoThrow(try page.reply(to: request, result: .success(.bool(takesFocus))))
    }
    func failed(_ page: Page, failure: PageFailure) { XCTFail("\(failure)") }
}

extension LoomGlassPressSpringParameters {
    static let barLiftOn = Self(mass: 1, stiffness: 411, damping: 25.5)
    static let barLiftOff = Self(mass: 1, stiffness: 311.5, damping: 21.4)
}

func glassStretch(size: CGSize, delta: CGPoint, lift: Double = 4) -> (scaleX: Double, scaleY: Double, tx: Double, ty: Double) {
    let w = max(1, Double(size.width)), h = max(1, Double(size.height)), aspect = w / h, base = 1 + lift / max(w, h)
    let x = Double(delta.x) / aspect, y = Double(delta.y), length = (x * x + y * y).squareRoot()
    if length == 0 { return (base, base, 0, 0) }
    let nx = x / length, ny = y / length, k = -1 / ((length / h) / (5 * aspect) + 1) + 1
    let a = 1 + ((h + 16 / aspect) / h - 1) * k * aspect * abs(abs(nx) - abs(ny))
    let (sx, sy) = abs(nx) > abs(ny) ? (base * a, base * (1 / a)) : (base * (1 / a), base * a)
    return (sx, sy, nx * 24 * k, ny * 24 * k)
}

func glassStretchTransform(size: CGSize, delta: CGPoint) -> CATransform3D {
    let stretch = glassStretch(size: size, delta: delta)
    var transform = CATransform3DIdentity
    (transform.m11, transform.m22, transform.m41, transform.m42) = (CGFloat(stretch.scaleX), CGFloat(stretch.scaleY), CGFloat(stretch.tx), CGFloat(stretch.ty))
    return transform
}
