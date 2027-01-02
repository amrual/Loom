import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class ChildDocumentTests: LoomUITestCase {
    private func card() throws -> Document {
        try LoomCompiler.compile("""
        state title = ""
        state taps = 0
        on bump(by) { taps += by }
        Text(title).onTap { taps += 1 }.fillWidth().fillHeight().id("title")
        """)
    }

    private func makeParent(trust: LoomTrust = .app, childTrust: LoomTrust = .app) throws -> LoomMacPageView {
        let view = try openPage("""
        state name = "Alpha"
        state shown = true
        VStack {
            Text("Wallet")
            if shown { Media("wallet.card", state: ["title": name]).frame(width: 200, height: 80).id("card") }
        }
        """, width: 300, height: 200, trust: trust)
        view.childDocuments["wallet.card"] = LoomChildDocument(document: try card(), trust: childTrust)
        return shown(view)
    }

    func testTheChildDocumentIsPlacedAsAnElementWithItsOwnRuntimeAndState() throws {
        let view = try makeParent()
        let child = try XCTUnwrap(view.childView(id: "card"))
        XCTAssertTrue(child.isDescendant(of: view))
        XCTAssertFalse(child.runtime === view.runtime)
        XCTAssertEqual(child.runtime.value(of: "title"), .string("Alpha"))
        XCTAssertEqual(child.frame.size, CGSize(width: 200, height: 80))
        view.runtime.set("name", .string("Beta"))
        view.updateNow()
        XCTAssertTrue(view.childView(id: "card") === child)
        XCTAssertEqual(child.runtime.value(of: "title"), .string("Beta"))
        XCTAssertTrue(child.runtime.handle("bump", [.int(5)]))
        XCTAssertEqual(child.runtime.value(of: "taps"), .int(5))
    }

    func testTheChildNeverRunsAboveTheTrustItWasGivenOrTheParents() throws {
        XCTAssertNil(try makeParent(trust: .app, childTrust: .user).childView(id: "card"))
        XCTAssertNil(try makeParent(trust: .user, childTrust: .app).childView(id: "card"))
    }

    func testReassigningTheSameDocumentsPreservesChildState() throws {
        let view = try makeParent()
        let child = try XCTUnwrap(view.childView(id: "card"))
        XCTAssertTrue(child.runtime.handle("bump", [.int(5)]))
        let documents = view.childDocuments
        view.childDocuments = documents
        view.updateNow()
        XCTAssertTrue(view.childView(id: "card") === child)
        XCTAssertEqual(child.runtime.value(of: "taps"), .int(5))
    }

    func testADirectPageHoldsAChildDocument() throws {
        let document = try LoomCompiler.compile("""
        state name = "Alpha"
        state shown = true
        VStack(spacing: 0) {
            if shown { Media("wallet.card", state: ["title": name]).frame(width: 200).id("card") }
            Text("below").id("below")
        }
        """)
        func card() throws -> LoomChildDocument {
            let child = LoomChildDocument(document: try LoomCompiler.compile("""
            state title = ""
            state taps = 0
            ZStack {
                Text(title).lineLimit(10).fillWidth()
                Rect().fill(.accent).frame(width: 20, height: 20).offset(y: -40).onTap { taps += 1 }.id("handle")
            }.fillWidth().frame(height: title == "Beta" ? 90 : 60)
            """), trust: .app)
            child.drawsOutsideFrame = true
            return child
        }
        let frame = CGRect(x: 0, y: 0, width: 300, height: 200)
        let app = LoomApplicationPage(id: "direct", document: document, context: LoomUIContext(theme: .light, localize: { $0 }), initialState: [:], frame: frame, trust: .app)
        defer { app.page?.close() }
        let view = try XCTUnwrap(app.platformView)
        XCTAssertTrue(app.platformView is LoomMacPageView)
        let window = NSWindow(contentRect: frame, styleMask: .borderless, backing: .buffered, defer: true)
        window.isReleasedWhenClosed = false
        window.contentView?.addSubview(view)
        app.startSources()
        view.childDocuments["wallet.card"] = try card()
        view.updateNow()
        func children(_ host: NSView) -> [LoomMacPageView] { host.subviews.flatMap { ($0 as? LoomMacPageView).map { [$0] } ?? children($0) } }
        let child = try XCTUnwrap(children(view).first)
        XCTAssertEqual(children(view).count, 1)
        XCTAssertEqual(child.trust, .app)
        XCTAssertEqual(child.runtime.value(of: "title"), .string("Alpha"))
        XCTAssertEqual(child.frame.size, CGSize(width: 200, height: 60))
        XCTAssertEqual(try XCTUnwrap(view.pageRect(id: "below")).minY, try XCTUnwrap(view.pageRect(id: "card")).maxY, accuracy: 0.5)
        child.runtime.set("taps", .int(5))
        app.set(["name": .string("Beta")])
        view.updateNow()
        XCTAssertTrue(children(view).first === child)
        XCTAssertEqual(child.runtime.value(of: "taps"), .int(5))
        XCTAssertEqual(child.runtime.value(of: "title"), .string("Beta"))
        XCTAssertEqual(child.frame.height, 90, accuracy: 0.5)
        XCTAssertEqual(try XCTUnwrap(view.pageRect(id: "below")).minY, try XCTUnwrap(view.pageRect(id: "card")).maxY, accuracy: 0.5)
        app.update(context: LoomUIContext(theme: .dark, localize: { $0 }))
        XCTAssertTrue(children(view).first === child)
        XCTAssertTrue(child.theme.isDark)
        let handle = child.convert(CGPoint(x: child.bounds.midX, y: child.bounds.midY - 40), to: view.superview)
        XCTAssertTrue(view.hitTest(handle) === child)
        view.childDocuments["wallet.card"] = try card()
        view.updateNow()
        let next = try XCTUnwrap(children(view).first)
        XCTAssertFalse(next === child)
        XCTAssertNil(child.window)
        XCTAssertEqual(next.runtime.value(of: "taps"), .int(0))
        app.set(["shown": .bool(false)])
        view.updateNow()
        XCTAssertTrue(children(view).isEmpty)
        app.set(["shown": .bool(true)])
        view.updateNow()
        XCTAssertEqual(children(view).count, 1)
        view.childDocuments = [:]
        view.updateNow()
        XCTAssertTrue(children(view).isEmpty)
    }

    func testReplacingAChildDocumentShowsTheNewOne() throws {
        let view = try makeParent()
        let old = try XCTUnwrap(view.childView(id: "card"))
        view.childDocuments["wallet.card"] = LoomChildDocument(document: try LoomCompiler.compile("""
        state title = ""
        state version = 2
        Text(title)
        """), trust: .app)
        view.updateNow()
        let child = try XCTUnwrap(view.childView(id: "card"))
        XCTAssertFalse(child === old)
        XCTAssertFalse(old.isDescendant(of: view))
        XCTAssertEqual(child.runtime.value(of: "version"), .int(2))
    }

    func testTheChildIsRemovedWithItsElement() throws {
        let view = try makeParent()
        let child = try XCTUnwrap(view.childView(id: "card"))
        view.runtime.set("shown", .bool(false))
        view.updateNow()
        XCTAssertNil(view.childView(id: "card"))
        XCTAssertFalse(child.isDescendant(of: view))
    }

    func testThemeChangesKeepTheChildAndItsStateAndReachIt() throws {
        let view = try makeParent()
        let child = try XCTUnwrap(view.childView(id: "card"))
        XCTAssertTrue(child.runtime.handle("bump", [.int(2)]))
        view.replaceTheme(.dark)
        view.updateNow()
        XCTAssertTrue(view.childView(id: "card") === child)
        XCTAssertEqual(child.runtime.value(of: "taps"), .int(2))
        XCTAssertEqual(child.theme.isDark, true)
    }

    func testAContextUpdateKeepsTheChildAndItsStateAndReachesIt() throws {
        let view = try makeParent()
        let child = try XCTUnwrap(view.childView(id: "card"))
        XCTAssertTrue(child.runtime.handle("bump", [.int(2)]))
        view.update(context: LoomUIContext(theme: .dark, localize: { $0 }))
        view.updateNow()
        XCTAssertTrue(view.childView(id: "card") === child)
        XCTAssertTrue(child.isDescendant(of: view))
        XCTAssertEqual(child.runtime.value(of: "taps"), .int(2))
        XCTAssertEqual(child.theme.isDark, true)
    }

    func testAChildWithoutAHeightTakesItsDocumentsHeight() throws {
        let view = try openPage("""
        VStack(spacing: 0) { Media("wallet.card", state: ["title": "A"]).fillWidth().id("card"); Text("below").id("below") }
        """, width: 300, height: 400, trust: .app)
        view.childDocuments["wallet.card"] = LoomChildDocument(document: try LoomCompiler.compile("""
        state title = ""
        VStack(spacing: 0) { Text(title); Rect().frame(height: 120) }.fillWidth()
        """), trust: .app)
        shown(view)
        let child = try XCTUnwrap(view.childView(id: "card"))
        XCTAssertEqual(child.frame.width, 300)
        XCTAssertGreaterThan(child.frame.height, 120)
        XCTAssertTrue(view.pendingChildViews.isEmpty)
    }

    func testAChildWithoutAHeightIsMeasuredAgainWhenItsStateChanges() throws {
        let view = try openPage("""
        state name = "A"
        VStack(spacing: 0) { Media("wallet.card", state: ["title": name]).fillWidth().id("card"); Text("below").id("below") }
        """, width: 300, height: 400, trust: .app)
        view.childDocuments["wallet.card"] = LoomChildDocument(document: try LoomCompiler.compile("""
        state title = ""
        VStack(spacing: 0) { Text(title).lineLimit(10) }.fillWidth()
        """), trust: .app)
        shown(view)
        let child = try XCTUnwrap(view.childView(id: "card"))
        let height = child.frame.height
        view.runtime.set("name", .string(String(repeating: "wrapping title ", count: 12)))
        view.updateNow()
        XCTAssertGreaterThan(child.frame.height, height)
        XCTAssertEqual(try XCTUnwrap(view.pageRect("below", skipHidden: false, layoutOnly: true)).minY, child.convert(child.bounds, to: view).maxY, accuracy: 0.5)
        view.runtime.set("name", .string("A"))
        view.updateNow()
        XCTAssertEqual(child.frame.height, height, accuracy: 0.5)
        XCTAssertEqual(try XCTUnwrap(view.pageRect("below", skipHidden: false, layoutOnly: true)).minY, child.convert(child.bounds, to: view).maxY, accuracy: 0.5)
    }

    private func makeHost(_ source: String, configure: (LoomChildDocument) -> Void) throws -> LoomMacPageView {
        let view = try openPage(source, width: 300, height: 200, trust: .app)
        let spec = LoomChildDocument(document: try LoomCompiler.compile("""
        state taps = 0
        ZStack {
            Rect().fill(.accent).frame(width: 20, height: 20).offset(y: -40).onTap { taps += 1 }.id("handle")
        }.frame(width: 100, height: 60)
        """), trust: .app)
        configure(spec)
        view.childDocuments["wallet.card"] = spec
        shown(view)
        CATransaction.flush()
        return view
    }

    func testAChildThatFollowsAncestorOpacityTakesStaticAndAnimatedOpacity() throws {
        let source = """
        state faded = false
        VStack { Media("wallet.card").frame(width: 100, height: 60).id("card") }.opacity(faded ? 0.4 : 1).animation(0.3)
        """
        let followed = try makeHost(source) { $0.followsAncestorOpacity = true }
        followed.runtime.set("faded", .bool(true))
        followed.updateNow()
        let child = try XCTUnwrap(followed.childView(id: "card"))
        XCTAssertEqual(try XCTUnwrap(child.superview?.layer).opacity, 0.4, accuracy: 0.001)
        let plain = try makeHost(source) { _ in }
        plain.runtime.set("faded", .bool(true))
        plain.updateNow()
        XCTAssertEqual(plain.childView(id: "card")?.superview?.layer?.opacity ?? 1, 1, accuracy: 0.001)
    }

    func testAChildThatFollowsAncestorTransformsKeepsTheAncestorsMatrixThroughAppKitLayout() throws {
        let source = """
        state x = 0
        VStack { Media("wallet.card").frame(width: 100, height: 60).id("card") }.transform(matrix: [1, 0, 0, 1, 30 + x, 0])
        """
        let followed = try makeHost(source) { $0.followsAncestorTransforms = true }
        XCTAssertEqual(try XCTUnwrap(followed.childView(id: "card")?.superview?.layer).transform.m41, 30, accuracy: 0.01)
        followed.runtime.set("x", .int(10))
        followed.updateNow()
        CATransaction.flush()
        XCTAssertEqual(try XCTUnwrap(followed.childView(id: "card")?.superview?.layer).transform.m41, 40, accuracy: 0.01)
        let plain = try makeHost(source) { _ in }
        XCTAssertTrue(CATransform3DIsIdentity(try XCTUnwrap(plain.childView(id: "card")?.superview?.layer?.transform ?? CATransform3DIdentity)))
    }

    func testAChildThatDrawsOutsideItsFrameTakesClicksOnItsOverflow() throws {
        let source = """
        VStack { Media("wallet.card").frame(width: 100, height: 60).id("card") }.frame(width: 300, height: 200)
        """
        let overflowing = try makeHost(source) { $0.drawsOutsideFrame = true }
        let child = try XCTUnwrap(overflowing.childView(id: "card"))
        let frame = try XCTUnwrap(child.pageRect(id: "handle"))
        let local = CGPoint(x: frame.midX, y: frame.midY)
        XCTAssertTrue(child.pageTakesClick(at: local))
        let point = child.convert(local, to: overflowing.superview)
        XCTAssertFalse(child.frame.contains(overflowing.convert(point, from: overflowing.superview)))
        XCTAssertTrue(overflowing.hitTest(point) === child)
        let beside = child.convert(CGPoint(x: local.x + 60, y: local.y), to: overflowing.superview)
        XCTAssertFalse(overflowing.hitTest(beside) === child)
        let clipped = try makeHost(source) { _ in }
        let clippedChild = try XCTUnwrap(clipped.childView(id: "card"))
        XCTAssertFalse(clipped.hitTest(clippedChild.convert(local, to: clipped.superview)) === clippedChild)
    }

    func testAChildFollowingTransformsUnderAPerspectiveAncestorProjectsLikeTheAncestorAndKeepsItsRoundedClip() throws {
        let source = """
        ZStack(alignment: .topLeading) {
            ZStack(alignment: .topLeading) {
                Media("wallet.card").frame(width: 200, height: 120).id("card")
            }.frame(width: 200, height: 120).cornerRadius(20).clip()
                .transform(matrix: [0.75, 0, 0, 0, 0, 0.75, 0, 0, 0, 0, 1, -0.0005, 25, 15, 0, 1]).id("face")
        }.frame(width: 300, height: 200)
        """
        let view = try makeHost(source) { $0.followsAncestorTransforms = true }
        let host = try XCTUnwrap(view.childView(id: "card")?.superview)
        let layer = try XCTUnwrap(host.layer)
        XCTAssertFalse(CATransform3DIsIdentity(layer.transform))
        let frame = try XCTUnwrap(view.pageRect("card", skipHidden: false, layoutOnly: true))
        let face = try XCTUnwrap(view.pageRect("face", skipHidden: false, layoutOnly: true))
        XCTAssertEqual(frame, face)
        let root = try XCTUnwrap(view.layer)
        for corner in [CGPoint(x: 0, y: 0), CGPoint(x: 200, y: 0), CGPoint(x: 0, y: 120), CGPoint(x: 200, y: 120)] {
            let shown = root.convert(host.isFlipped == view.isFlipped ? corner : CGPoint(x: corner.x, y: 120 - corner.y), from: layer)
            let p = CGPoint(x: frame.minX + corner.x, y: frame.minY + corner.y)
            XCTAssertEqual(shown.x, face.midX + (p.x - face.midX) * 0.75 + 25, accuracy: 1e-6)
            XCTAssertEqual(shown.y, face.midY + (p.y - face.midY) * 0.75 + 15, accuracy: 1e-6)
        }
        let mask = try XCTUnwrap(layer.mask as? CAShapeLayer)
        XCTAssertEqual(try XCTUnwrap(mask.path).boundingBoxOfPath.width, 200, accuracy: 1e-6)
    }

    func testAChildFollowingMotionTakesItsMatrixAndMaskKeyframesInsideARoundedClip() throws {
        let source = """
        state go = false
        ZStack {
            Media("wallet.card").frame(width: 100, height: 60)
                .keyframes(matrix: go ? [[1, 0, 0, 0, 0, 0.8, 0.6, -0.002, 0, -0.6, 0.8, 0, 10, 20, 0, 1], [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]] : [],
                           maskRect: go ? [[-1000, 20, 2000, 1000], [-1000, -1000, 2000, 2000]] : [], duration: 0.5).id("card")
        }.frame(width: 100, height: 60).cornerRadius(12).clip()
        """
        let view = try makeHost(source) { $0.followsAncestorMotion = true; $0.drawsOutsideFrame = true }
        view.runtime.set("go", .bool(true))
        view.updateNow()
        let layer = try XCTUnwrap(view.childView(id: "card")?.superview?.layer)
        XCTAssertEqual((layer.animation(forKey: "loom.slot.transform") as? CAKeyframeAnimation)?.keyPath, "transform")
        XCTAssertEqual(layer.mask?.name, LoomNativeFollow.clipMaskName)
        XCTAssertNotNil(layer.mask?.animation(forKey: "loom.slot.path"))
        view.updateNow()
        XCTAssertEqual(layer.mask?.name, LoomNativeFollow.clipMaskName)
        XCTAssertNotNil(layer.mask?.animation(forKey: "loom.slot.path"))
        view.runtime.set("go", .bool(false))
        view.updateNow()
        XCTAssertNil(layer.mask?.mask)
        XCTAssertEqual(layer.mask?.name, LoomNativeFollow.clipMaskName)
    }
}
