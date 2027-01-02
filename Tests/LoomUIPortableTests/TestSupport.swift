import Foundation
import LoomApp; import LoomBridge
import LoomCompiler
import LoomGeometry
import XCTest
@testable import LoomCore
@testable import LoomNavigation
@testable import LoomUI

class TintedArtwork: LoomHostedArtwork {
    let tint: LoomColor
    var playback: [Bool] = []

    init(_ tint: LoomColor) {
        self.tint = tint
        super.init()
    }

    override func playbackChanged() { playback.append(isPlayable) }
}

class FixedShaper: LoomTextShaper {
    func clusters(of text: String, style: LoomClusterStyle) -> [LoomGlyphCluster] {
        (0 ..< text.utf16.count).map { LoomGlyphCluster(range: NSRange(location: $0, length: 1), advance: 10) }
    }
}

func image() throws -> LoomPixelImage {
    #if canImport(CoreGraphics)
    return try XCTUnwrap(CGContext(data: nil, width: 2, height: 2, bitsPerComponent: 8, bytesPerRow: 8, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)?.makeImage())
    #else
    return try XCTUnwrap(LoomPixelImage(width: 2, height: 2, bytesPerRow: 8, pixels: [UInt8](repeating: 0, count: 16)))
    #endif
}

class PlainHostLayer: LoomHostLayer {
    var frame = CGRect.zero
    var bounds = CGRect.zero
    var isHidden = false
    func removeFromSuperlayer() {}
}

class Picture {}

class PlainShaper: LoomTextShaper {
    func clusters(of text: String, style: LoomClusterStyle) -> [LoomGlyphCluster] {
        text.utf16.indices.enumerated().map { LoomGlyphCluster(range: NSRange(location: $0.offset, length: 1), advance: 10 + style.kern) }
    }
}

func root<Result>(_ source: String, _ read: (Element) throws -> Result) throws -> Result {
    let runtime = LoomRustSession(document: try LoomCompiler.compile(source), trust: .app)
    return try withExtendedLifetime(runtime) { try read(XCTUnwrap(runtime.root)) }
}

class Item {}

func pixel(_ image: LoomPixelImage?, _ x: Int, _ y: Int) throws -> [UInt8] {
    let grid = try XCTUnwrap(XCTUnwrap(image).bgraPixels(space: LoomRasterSpace.sRGB)), start = y * grid.bytesPerRow + x * 4
    return Array(grid.pixels[start ..< start + 4])
}

#if LOOM_PORTABLE
func modalTestWindow() -> LoomPlatformWindow {
    LoomPlatformWindow(size: CGSize(width: 100, height: 100))
}

func view(_ source: String) throws -> LoomView {
    LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(x: 0, y: 0, width: 100, height: 100), trust: .app)
}

func numbers(_ keys: [Int]) -> Value { .list(keys.map { .int($0) }) }

class TestSurface {
    let session: LoomLayoutSession
    var inputCaptureHint: String?

    init(_ request: LoomViewSurfaceRequest, measurer: TextMeasurer = ZeroTextMeasurer(), visibleRowsOnly: Bool = false, maximumElements: Int = LoomRuntimeLimits.elements) {
        session = LoomLayoutSession(document: request.document, state: request.state, measurer: measurer, environment: request.environment,
                                    libraries: request.context.libraries, trust: request.trust, maximumElements: maximumElements, visibleRowsOnly: visibleRowsOnly)
    }

    init(plain request: LoomViewSurfaceRequest) { session = LoomPlainSurface(request).session }

    func wear(_ theme: LoomTheme) {}
}

class HeldMotionTestCase: XCTestCase {
    var now = 0.0
    var motionSteps: Int { 1 }

    override func setUp() {
        super.setUp()
        now = max(LoomHostClock.now, LoomHostMotion.latest)
        LoomHostMotion.now = { [unowned self] in now }
    }

    override func tearDown() {
        pass(1000, steps: 1)
        LoomHostMotion.now = { LoomHostClock.now }
        super.tearDown()
    }

    func drawFrame(_ view: LoomView, after interval: Double = 0) {
        now += interval
        view.runtime.windowClock = ({ [unowned self] in now }, { [unowned self] in now }, { [unowned self] in now })
        view.updateNow()
        view.advanceScrolling()
    }

    func pass(_ seconds: Double, steps: Int? = nil) {
        let count = max(1, steps ?? motionSteps)
        for _ in 0 ..< count {
            now += seconds / Double(count)
            LoomHostMotion.advance(to: now)
        }
    }
}

final class TestPlaybackControl: LoomHostProvider, LoomNativePlaybackControl {
    var playsInBackgroundWindow = false
    var clipsToScrollViewport: Bool
    var changes: [Bool] = []
    let nativeHost: LoomHost = LoomHostView(frame: .zero)

    init(clipsToScrollViewport: Bool = false) { self.clipsToScrollViewport = clipsToScrollViewport }
    func update(_ element: LoomMediaSlot, theme: LoomTheme, animated: Bool) {}
    func setPlayable(_ playable: Bool) { changes.append(playable) }
}

final class TestMorphSourceView: LoomHostView, LoomMorphCornerProviding {
    var morphCornerRadius: CGFloat { get { cornerRadius } set { cornerRadius = newValue } }
    var morphCorners: LoomPlatformCorners { get { maskedCorners } set { maskedCorners = newValue } }
}

final class TestTrackedPage: LoomHostView {
    var windowMoves = 0
    override func viewDidMoveToWindow() { windowMoves += 1 }
}

final class TestSheet: PageEvents {
    let content = TestTrackedPage(frame: CGRect(x: 0, y: 0, width: 300, height: 200))
    let document: Document
    var facts: LoomRecord, state: [String: Value]
    var events: [String] = [] { didSet { if events.count > oldValue.count { heard(events[events.count - 1]) } } }
    var heard: (String) -> Void = { _ in }
    var takesEscape = true
    private(set) var page: Page?
    private(set) weak var view: LoomView!
    private(set) weak var sheet: ModalSheet!
    private lazy var slot = LoomViewSlot(content)
    var box: LoomPresentationHost { sheet.frame.box }
    var isClosing: Bool { sheet?.isClosing != false }
    var isClosed: Bool { page?.closed != false }

    static var presented: [TestSheet] { LoomDocumentModal.presented.compactMap { $0 as? TestSheet } }

    init(_ document: Document, _ facts: LoomRecord = [:], state: [String: Value] = [:]) { (self.document, self.facts, self.state) = (document, facts, state) }

    func open(in window: LoomPlatformWindow, covering parent: LoomPlatformView? = nil) {
        let destination = LoomView.destination(id: "sheet", document: document, context: LoomUIContext(theme: .light, localize: { $0 }), frame: .zero, trust: .app, over: window, covering: parent) { [unowned self] (view: LoomView) in
            self.view = view
            view.media = { [slot] element, _ in element.image == "modal:content" ? slot : nil }
            sheet = ModalSheet.live.first { $0.frame.page === view }
        }
        let values: [String: Value] = ["requested": LoomDocumentModal.requested(content.frame.size), "modal": .record(facts)]
        do { page = try LoomApp.open(document: "sheet", in: destination, values: values.merging(state) { $1 }, environment: .init(), events: self) } catch { XCTFail("\(error)") }
    }

    func set(_ values: [String: Value]) {
        XCTAssertNoThrow(try page?.set(values))
        view?.updateNow()
    }

    func close(_ facts: LoomRecord = [:]) {
        if !facts.isEmpty, !isClosing { set(["modal": .record(self.facts.merging(facts))]) }
        page?.close()
    }

    static func closeAll() { presented.forEach { $0.close(["animated": false]) } }

    func action(_ page: Page, name: String, arguments: [Value]) { events.append(name == "modal" ? arguments[0].asString ?? "" : name) }
    func call(_ page: Page, request: Request, library: String, function: String, arguments: [Value]) {
        let closes = function == "askEscape" && takesEscape
        if function == "askFocus" { sheet.window.makeFirstResponder(content) } else { events.append(function) }
        XCTAssertNoThrow(try page.reply(to: request, result: .success(.bool(closes || function == "askFocus"))))
        if closes { page.close() }
    }
    func failed(_ page: Page, failure: PageFailure) { XCTFail("\(failure)") }
}

final class TestWindowSystem: LoomWindowSystem {
    var occluded: Bool?, occlusionReads = 0
    var visibleFrame: CGRect?
    var exclusionResult = true
    var fullScreen: Bool?
    var covers = false
    var isComposingText = false
    var rects: [CGRect?] = []
    var titles: [String] = []
    var performed: [ObjectIdentifier] = []

    init(occluded: Bool? = nil, visibleFrame: CGRect? = nil) {
        (self.occluded, self.visibleFrame) = (occluded, visibleFrame)
    }

    func isOccluded(_: LoomViewWindow) -> Bool? { occlusionReads += 1; return occluded }
    func visibleScreenFrame(of _: LoomViewWindow) -> CGRect? { visibleFrame }
    func setCaptureExclusion(_ rect: CGRect?, of _: LoomViewWindow) -> Bool { rects.append(rect); return exclusionResult }
    func isFullScreen(_: LoomViewWindow) -> Bool? { fullScreen }
    func titleChanged(of window: LoomViewWindow) { titles.append(window.title) }
    func hasSheetOrMenu(_: LoomViewWindow) -> Bool { covers }

    func perform(in window: LoomViewWindow, _ work: () -> Void) {
        performed.append(ObjectIdentifier(window))
        work()
    }
}
#else
import AppKit

func modalTestWindow() -> LoomPlatformWindow {
    LoomPlatformWindow(contentRect: CGRect(x: 0, y: 0, width: 100, height: 100), styleMask: .borderless, backing: .buffered, defer: true)
}
#endif

extension XCTestCase {
    func awaitMain(after seconds: Double? = nil) {
        let turned = expectation(description: "main queue")
        if let seconds { DispatchQueue.main.asyncAfter(deadline: .now() + seconds) { turned.fulfill() } } else { DispatchQueue.main.async { turned.fulfill() } }
        wait(for: [turned], timeout: 10)
    }
}

func pageForSelection() throws -> LoomBridgeObject {
    try XCTUnwrap(LoomHeadlessPage.open(document: LoomCompiler.compile("Text(\"\")"), trust: .app)?.pageSession?.handle)
}
