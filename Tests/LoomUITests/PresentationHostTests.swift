import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI

final class PresentationHostTests: LoomUITestCase {
    private let scene = """
    state taps = 0
    state backgroundTaps = 0
    ZStack(alignment: .topLeading) {
        Rect().background("#000000").fillWidth().fillHeight().onTap { backgroundTaps = backgroundTaps + 1 }.id("dim")
        ZStack(alignment: .topLeading) {
            Media("content").frame(width: 200, height: 120).id("content")
            Rect().background("#ff0000").frame(width: 40, height: 30).margin(leading: 10, top: 10).onTap { taps = taps + 1 }.aboveNatives().id("button")
        }.frame(width: 200, height: 120).background("#ffffff").margin(leading: 50, top: 40).id("container")
    }
    """

    private func makeView() throws -> (LoomMacPageView, LoomPresentationHost, EmptyControl) {
        let view = try openPage(scene, width: 300, height: 200, trust: .app)
        view.backgroundToken = "clear"
        let box = EmptyControl()
        view.media = { _, _ in box }
        keepWindow(view, deferred: true)
        view.updateNow()
        let container = try XCTUnwrap(view.element(id: "container"))
        let host = LoomPresentationHost(frame: view.rect(of: container))
        view.addSubview(host)
        view.present("container", in: host)
        view.updateNow()
        CATransaction.flush()
        return (view, host, box)
    }

    func testAHostThatFollowsItsElementMovesWithTheLayoutAndAnimatesOnlyAnAnimatedFlush() throws {
        let view = try openPage("""
        state left = 50
        state wide = 200
        ZStack(alignment: .topLeading) {
            Rect().frame(width: wide, height: 120).background("#ffffff").margin(leading: left, top: 40).id("container")
        }
        """, width: 400, height: 200, trust: .app)
        keepWindow(view, deferred: true)
        view.updateNow()
        let host = LoomPresentationHost(frame: .zero)
        view.addSubview(host)
        view.present("container", in: host)
        view.updateNow()
        XCTAssertEqual(host.frame, .zero)
        host.followsElementFrame = true
        view.runtime.set("left", .double(60))
        view.updateNow()
        XCTAssertEqual(host.frame, CGRect(x: 60, y: 40, width: 200, height: 120))
        XCTAssertNil(host.layer?.animation(forKey: "position"))
        view.runtime.set("left", .double(80))
        view.runtime.set("wide", .double(150))
        view.runtime.animateNextFlush(0.2, curve: LoomCurve(kind: .timing("easeOut"), duration: 0.2, delay: 0))
        view.updateNow()
        XCTAssertEqual(host.frame, CGRect(x: 80, y: 40, width: 150, height: 120))
        let position = try XCTUnwrap(host.layer?.animation(forKey: "position") as? CABasicAnimation)
        XCTAssertEqual((position.fromValue as? NSValue)?.pointValue, CGPoint(x: 60, y: 40))
        XCTAssertEqual(position.duration, 0.2)
        XCTAssertEqual(position.timingFunction, CAMediaTimingFunction(name: .easeOut))
        let bounds = try XCTUnwrap(host.layer?.animation(forKey: "bounds") as? CABasicAnimation)
        XCTAssertEqual((bounds.fromValue as? NSValue)?.rectValue.size, CGSize(width: 200, height: 120))
        let elsewhere = NSView(frame: .zero)
        elsewhere.addSubview(host)
        view.runtime.set("left", .double(10))
        view.updateNow()
        XCTAssertEqual(host.frame, CGRect(x: 80, y: 40, width: 150, height: 120))
    }

    func testAPresentedSubtreeDrawsInItsHostWithItsNatives() throws {
        let (view, host, box) = try makeView()
        let container = try XCTUnwrap(view.element(id: "container"))
        XCTAssertEqual(view.rect(of: container), CGRect(x: 50, y: 40, width: 200, height: 120))
        XCTAssertTrue(box.view.superview === host)
        XCTAssertEqual(box.view.frame, CGRect(x: 0, y: 0, width: 200, height: 120))
        let background = try XCTUnwrap(view.attachmentLayer(id: "container"))
        XCTAssertTrue(LoomLayerOrder.reaches(background, try XCTUnwrap(host.layer)))
    }

    func testAPresentedTextFieldMovesIntoItsHostAndBackWithItsSelection() throws {
        let view = try openPage("""
        state name = "Ada"
        ZStack(alignment: .topLeading) {
            ZStack(alignment: .topLeading) {
                TextField("Name", text: $name).frame(width: 160, height: 20).id("name")
            }.frame(width: 200, height: 120).background("#ffffff").margin(leading: 50, top: 40).id("container")
        }
        """, width: 300, height: 200, trust: .app)
        let window = keepWindow(view)
        view.updateNow()
        XCTAssertTrue(view.focusField(id: "name"))
        XCTAssertTrue(view.automationKey("left"))
        XCTAssertTrue(view.automationKey("left"))
        let container = try XCTUnwrap(view.element(id: "container"))
        let host = LoomPresentationHost(frame: view.rect(of: container))
        view.addSubview(host)
        view.present("container", in: host)
        view.updateNow()
        let field = try XCTUnwrap(view.attachmentLayer(id: "name"))
        XCTAssertTrue(LoomLayerOrder.reaches(field, try XCTUnwrap(host.layer)))
        XCTAssertTrue(window.firstResponder === view)
        XCTAssertTrue(view.hasPresentedHost)
        XCTAssertEqual(field.convert(field.bounds, to: host.layer).minX, 8)
        XCTAssertEqual(field.convert(field.bounds, to: host.layer).width, 144)
        XCTAssertEqual(view.selectedRange(), NSRange(location: 1, length: 0))
        view.present("container", in: nil)
        view.updateNow()
        XCTAssertTrue(LoomLayerOrder.reaches(field, view.content))
        XCTAssertTrue(window.firstResponder === view)
        XCTAssertFalse(view.hasPresentedHost)
        XCTAssertEqual(field.convert(field.bounds, to: view.content).minX, 58)
        XCTAssertEqual(view.selectedRange(), NSRange(location: 1, length: 0))
    }

    func testAPresentedSubtreeWithoutAboveNativesPartsAddsNoForegroundLayer() throws {
        let view = try openPage("""
        ZStack(alignment: .topLeading) {
            ZStack(alignment: .topLeading) {
                Media("content").frame(width: 200, height: 120).id("content")
            }.frame(width: 200, height: 120).background("#ffffff").margin(leading: 50, top: 40).id("container")
        }
        """, width: 300, height: 200, trust: .app)
        let box = EmptyControl()
        view.media = { _, _ in box }
        view.updateNow()
        let container = try XCTUnwrap(view.element(id: "container"))
        let host = LoomPresentationHost(frame: view.rect(of: container))
        view.addSubview(host)
        view.present("container", in: host)
        view.updateNow()
        XCTAssertNil(view.attachmentLayer(id: "content"))
        let containerLayer = try XCTUnwrap(view.attachmentLayer(id: "container"))
        XCTAssertEqual(host.layer?.sublayers?.filter { $0 !== box.view.layer }.map(ObjectIdentifier.init), [ObjectIdentifier(containerLayer)])
        XCTAssertTrue(box.view.superview === host)
    }

    func testClicksOverAPresentedForegroundReachTheLoomViewAndOtherClicksReachTheHostedNative() throws {
        let (view, host, box) = try makeView()
        XCTAssertTrue(host.hitTest(NSPoint(x: 70, y: 55)) === view)
        XCTAssertTrue(host.hitTest(NSPoint(x: 150, y: 100)) === box.view)
        XCTAssertNil(host.hitTest(NSPoint(x: 20, y: 20)))
        XCTAssertTrue(view.hitTest(NSPoint(x: 150, y: 100)) === box.view)
        XCTAssertTrue(view.hitTest(NSPoint(x: 20, y: 20)) === view)
        host.isHidden = true
        XCTAssertNil(host.hitTest(NSPoint(x: 150, y: 100)))
    }

    private func directPage(_ source: String, width: CGFloat = 300, media: LoomNativeControlFactory? = nil) throws -> (page: LoomMacPageView, app: LoomApplicationPage, window: NSWindow) {
        let app = LoomApplicationPage(id: "sheet", document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), initialState: [:],
                                      frame: CGRect(x: 0, y: 0, width: width, height: 200), media: media, trust: .app)
        addTeardownBlock { app.page?.close() }
        let page = try XCTUnwrap(app.platformView as? LoomMacPageView), window = keepWindow(page)
        page.updateNow()
        return (page, app, window)
    }

    private func present(on page: LoomMacPageView) -> LoomPresentationHost {
        let host = LoomPresentationHost(frame: .zero)
        host.followsElementFrame = true
        page.addSubview(host)
        page.present("container", in: host)
        page.updateNow()
        return host
    }

    func testTheDirectPageDrawsANamedElementInItsHostWithItsNativesAndTakesItBack() throws {
        let box = EmptyControl(layerBacked: true)
        let (page, _, _) = try directPage(scene, media: { _, _ in box })
        XCTAssertTrue(box.view.superview === page)
        XCTAssertEqual(box.view.frame, CGRect(x: 50, y: 40, width: 200, height: 120))
        let host = present(on: page), layer = try XCTUnwrap(host.layer)
        CATransaction.flush()
        XCTAssertEqual(host.frame, CGRect(x: 50, y: 40, width: 200, height: 120))
        XCTAssertTrue(box.view.superview === host)
        XCTAssertEqual(box.view.frame, CGRect(x: 0, y: 0, width: 200, height: 120))
        let button = try XCTUnwrap(page.attachmentLayers(id: "button").first), dim = try XCTUnwrap(page.attachmentLayers(id: "dim").first)
        XCTAssertTrue(LoomLayerOrder.reaches(button, layer))
        XCTAssertEqual(button.convert(button.bounds, to: layer), CGRect(x: 10, y: 10, width: 40, height: 30))
        XCTAssertFalse(LoomLayerOrder.reaches(dim, layer))
        XCTAssertLessThan(try XCTUnwrap(layer.sublayers?.firstIndex { $0 === page.display.root(route: 0, isForeground: false) }), try XCTUnwrap(layer.sublayers?.firstIndex { $0 === box.view.layer }))
        page.present("container", in: nil)
        page.updateNow()
        XCTAssertTrue(box.view.superview === page)
        XCTAssertEqual(box.view.frame, CGRect(x: 50, y: 40, width: 200, height: 120))
        XCTAssertTrue(try XCTUnwrap(page.attachmentLayers(id: "button").first).isDescendant(of: try XCTUnwrap(page.layer)))
        XCTAssertFalse(LoomLayerOrder.reaches(try XCTUnwrap(page.attachmentLayers(id: "button").first), layer))
    }

    func testClicksOnTheDirectPageReachThePresentedForegroundAndTheHostedNative() throws {
        let box = EmptyControl(layerBacked: true)
        let (page, _, _) = try directPage(scene, media: { _, _ in box })
        let host = present(on: page)
        XCTAssertTrue(page.hitTest(NSPoint(x: 70, y: 145)) === page)
        XCTAssertTrue(page.hitTest(NSPoint(x: 70, y: 75)) === box.view)
        XCTAssertTrue(page.hitTest(NSPoint(x: 150, y: 100)) === box.view)
        XCTAssertTrue(page.hitTest(NSPoint(x: 20, y: 20)) === page)
        XCTAssertNil(host.hitTest(NSPoint(x: 20, y: 20)))
        send(.leftMouseDown, to: page, CGPoint(x: 70, y: 60), at: 1)
        send(.leftMouseUp, to: page, CGPoint(x: 70, y: 60), at: 1.05)
        XCTAssertEqual(page.value(of: "taps"), .int(1))
        XCTAssertEqual(page.value(of: "backgroundTaps"), .int(0))
        host.isHidden = true
        XCTAssertFalse(page.hitTest(NSPoint(x: 150, y: 100)) === box.view)
    }

    func testAHostOnTheDirectPageMovesWithItsElementAndGoesWithIt() throws {
        let box = EmptyControl(layerBacked: true)
        let (page, _, _) = try directPage("""
        state left = 50
        state wide = 200
        state shown = true
        ZStack(alignment: .topLeading) {
            if shown {
                ZStack { Media("content").frame(width: wide, height: 120) }.frame(width: wide, height: 120).background("#ffffff").margin(leading: left, top: 40).id("container")
            }
        }
        """, width: 400, media: { _, _ in box })
        let host = present(on: page)
        XCTAssertEqual(host.frame, CGRect(x: 50, y: 40, width: 200, height: 120))
        page.set("left", .int(60))
        page.updateNow()
        XCTAssertEqual(host.frame.minX, 60)
        XCTAssertNil(host.layer?.animation(forKey: "position"))
        page.set("left", .int(80))
        page.set("wide", .int(150))
        page.runtime.animateNextFlush(0.2, curve: LoomCurve(kind: .timing("easeOut"), duration: 0.2, delay: 0))
        page.updateNow()
        XCTAssertEqual(host.frame, CGRect(x: 80, y: 40, width: 150, height: 120))
        let position = try XCTUnwrap(host.layer?.animation(forKey: "position") as? CABasicAnimation)
        XCTAssertEqual((position.fromValue as? NSValue)?.pointValue, CGPoint(x: 60, y: 40))
        XCTAssertEqual(position.duration, 0.2)
        XCTAssertEqual(box.view.frame, CGRect(x: 0, y: 0, width: 150, height: 120))
        page.set("shown", .bool(false))
        page.updateNow()
        XCTAssertNil(page.display.root(route: 0, isForeground: false).superlayer)
        XCTAssertNil(box.view.superview)
    }

    func testAFieldOfAPresentedElementKeepsItsTextAndItsFocus() throws {
        let (page, _, window) = try directPage("""
        state name = "Ada"
        ZStack(alignment: .topLeading) {
            ZStack(alignment: .topLeading) {
                TextField("Name", text: $name).frame(width: 160, height: 20).id("name")
            }.frame(width: 200, height: 120).background("#ffffff").margin(leading: 50, top: 40).id("container")
        }
        """)
        XCTAssertTrue(page.focusField(id: "name", selectAll: false))
        let host = present(on: page)
        XCTAssertEqual(page.focusedFieldId, "name")
        XCTAssertTrue(window.firstResponder === page)
        page.insertText("!", replacementRange: NSRange(location: NSNotFound, length: 0))
        page.updateNow()
        XCTAssertEqual(page.value(of: "name"), .string("Ada!"))
        XCTAssertTrue(LoomLayerOrder.reaches(try XCTUnwrap(page.attachmentLayers(id: "name").first), try XCTUnwrap(host.layer)))
    }
}
