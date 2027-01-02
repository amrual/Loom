#if os(Linux) || os(Windows)
import CLoomHost
import LoomCompiler
import LoomCore
@testable import LoomDesktop
@testable import LoomRenderer
import LoomNavigation
@testable @_spi(LoomDesktop) import LoomUI
import XCTest

final class HostedHitPolicyTests: HostedStageTestCase {
    private func slot(_ name: String, _ source: String, _ policy: LoomNativeHitPolicy) throws -> LoomViewSlot {
        let view = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: .zero, trust: .app)
        view.onEmit = { [weak self] event, _ in self?.heard.append("\(name) \(event)") }
        hosted[name] = view
        let slot = LoomViewSlot(view)
        slot.hitPolicy = policy
        return slot
    }

    private static let photo = "Text(\"photo\").fillWidth().fillHeight().onTap { emit(\"tap\") }.onMenu { emit(\"menu\") }.onHover { emit(\"hover\") }"

    private func show(_ policy: LoomNativeHitPolicy, photo: String = photo, inner: LoomNativeHitPolicy = .view) throws {
        let photo = try slot("photo", photo, policy), nested = try slot("inner", Self.photo, inner)
        hosted["photo"]?.media = { _, _ in nested }
        _ = try showPage(photo)
    }

    private func showPage(_ slot: LoomViewSlot) throws -> LoomView {
        hosted["page"]?.removeFromSuperview()
        let page = try place("page", "ScrollView { VStack(spacing: 0) { ZStack { Media(\"photo\").fillWidth().fillHeight() }.fillWidth().frame(height: 300).onTap { emit(\"tap\") }.onMenu { emit(\"menu\") }.onHover { emit(\"hover\") }; Rect().frame(height: 900) } }.fillWidth().fillHeight().id(\"page\")", media: slot)
        draw(3)
        heard = []
        return page
    }

    private func place(_ name: String, _ source: String = photo, media: LoomViewSlot? = nil, width: CGFloat = 400, height: CGFloat = 300, on host: LoomHostView? = nil) throws -> LoomView {
        let view = try XCTUnwrap(slot(name, source, .view).view as? LoomView)
        view.media = { _, _ in media }
        view.frame = CGRect(x: 0, y: 0, width: width, height: height)
        (host ?? window.root).addSubview(view)
        view.updateNow()
        return view
    }

    private func draw(_ frames: Int = 1) { stageFrames(CGSize(width: 400, height: 300), frames, step: 0.5) }

    private func send(_ kind: UInt32, _ x: Float, _ y: Float, secondary: Bool = false) { loom_host_send_mouse(kind, x, y, secondary, 1) }

    private func use(x: Float = 100, y: Float = 100) -> [String] {
        ledSteps([{ self.send(0, -10, -10) }, {}, { self.heard = [] }, { self.send(0, x, y) }, {}] + [false, true].map { secondary in { for kind: UInt32 in 1...2 { self.send(kind, x, y, secondary: secondary) } } })
        return Array(Set(heard)).sorted()
    }

    private let page = ["page hover", "page menu", "page tap"], photo = ["page hover", "photo hover", "photo menu", "photo tap"], inner = ["inner hover", "inner menu", "inner tap", "page hover"]

    func testAViewThatTakesNoHitsLeavesThePointerToTheDocument() throws {
        try show(.none)
        XCTAssertEqual(use(), page)
        sendLed { loom_host_send_scroll(100, 100, 0, -20) }
        XCTAssertEqual(try XCTUnwrap(hosted["page"]?.element(id: "page")).scrollOffset.y, 20)
    }

    func testAViewKeepsThePointerByDefault() throws {
        try show(.view)
        XCTAssertEqual(use(), photo)
    }

    func testRegionsLeaveTheRestToTheDocument() throws {
        try show(.view)
        hosted["photo"]?.hitTestRegions = [CGRect(x: 0, y: 0, width: 200, height: 300)]
        XCTAssertEqual([100, 300].map { use(x: $0) }, [photo, page])
        hosted["photo"]?.claimsUnhandledHit = { $0.y < 150 }
        XCTAssertEqual([100, 200].map { use(x: 300, y: $0) }, [photo, page])
    }

    func testAViewIsAskedForEveryPoint() throws {
        try show(.view)
        hosted["photo"]?.allowsHitTest = { $0.x < 200 }
        XCTAssertEqual([100, 300].map { use(x: $0) }, [photo, page])
    }

    func testAPolicyHoldsForTheViewsInside() throws {
        let around = "ZStack { Media(\"inner\").fillWidth().fillHeight() }.fillWidth().fillHeight()"
        try show(.view, photo: around)
        XCTAssertEqual(use(), inner)
        hosted["photo"]?.allowsHitTest = { $0.x < 200 }
        XCTAssertEqual(use(x: 300), page)
        for (outer, nested, expected): (LoomNativeHitPolicy, LoomNativeHitPolicy, [String]) in [(.none, .view, page), (.subviews, .view, inner), (.subviews, .none, page)] {
            try show(outer, photo: around, inner: nested)
            XCTAssertEqual(use(), expected)
        }
        let cover = "Rect().fill(\"#0000ff\").frame(width: 20, height: 20).aboveNatives().onTap { emit(\"cover\") }"
        let raised = "ZStack(alignment: .topLeading) { Media(\"inner\").frame(width: 40, height: 20) }.aboveNatives()"
        let slot = try slot("inner", "Rect().fill(\"#00ff00\").fillWidth().fillHeight()", .view)
        _ = try place("photo", "ZStack(alignment: .topLeading) { \(cover).offset(x: 20); \(raised); \(cover) }", media: slot)
        hosted["inner"]?.onHostPrimaryPointer = { [weak self] event, _ in
            if event.eventKind == .primaryDown { self?.heard.append("inner press") }
            return true
        }
        draw(3)
        XCTAssertEqual([10, 30].map { use(x: $0, y: 10).filter { ["photo cover", "inner press"].contains($0) } }, [["photo cover"], ["inner press"]])
    }

    func testAHolderKeepsThePointerFromTheViewsInside() throws {
        try show(.view, photo: "ZStack { Media(\"inner\").fillWidth().fillHeight() }.fillWidth().fillHeight()")
        let holder = try XCTUnwrap(hosted["photo"])
        holder.claimsHitBeforeSubviews = { $0.x < 200 }
        XCTAssertEqual([100, 300].map { use(x: $0) }, [["page hover", "page menu"], inner])
        (holder.claimsHitBeforeSubviews, holder.hostHitTest) = (nil, { $0.x < 200 ? nil : $1() })
        XCTAssertEqual([100, 300].map { use(x: $0) }, [page, inner])
        (holder.hostHitTest, holder.passesThroughNonInteractive) = (nil, true)
        XCTAssertEqual(use(), page)
        (holder.passesThroughNonInteractive, holder.userInteractionEnabled) = (false, false)
        XCTAssertEqual(use(), page)
        holder.userInteractionEnabled = true
        XCTAssertEqual(use(), inner)
    }

    func testAViewThatRedirectsItsHitStillFollowsItsSlot() throws {
        let other = LoomHostView()
        for policy in [LoomNativeHitPolicy.view, .subviews, .none] {
            try show(policy)
            hosted["photo"]?.hostHitTest = { _, _ in other }
            XCTAssertEqual(use(), policy == .view ? photo : page)
        }
    }

    func testAnOpenMenuKeepsThePointerOfAViewThatTakesNoHits() throws {
        try show(.view, photo: "state draft = \"\"\nTextField(text: $draft).frame(width: 200, height: 40)")
        let screen = try XCTUnwrap(hosted["photo"]?.surface as? Screen)
        sendLed { for kind: UInt32 in 0...2 { self.send(kind, 200, 150, secondary: true) } }
        XCTAssertNotNil(screen.openMenu)
        hosted["photo"]?.allowsHitTest = { _ in false }
        sendLed { for kind: UInt32 in 0...2 { self.send(kind, 395, 5) } }
        XCTAssertNil(screen.openMenu)
        XCTAssertEqual(heard, ["page hover"])
        XCTAssertEqual(use(), page)
    }

    func testRaisedAndLiftedPartsFollowThePolicyOfTheirView() throws {
        let raised = "ZStack(alignment: .topLeading) { Media(\"inner\").fillWidth().fillHeight(); ZStack { \(Self.photo) }.frame(width: 100, height: 100).background(\"#ff0000\").aboveNatives() }.fillWidth().fillHeight()"
        let lifted = "ZStack(alignment: .topLeading) { ZStack { Rect() }.frame(width: 10, height: 10).belowNatives(); Media(\"inner\").fillWidth().fillHeight(); ZStack { \(Self.photo) }.frame(width: 100, height: 100).background(\"#ff0000\") }.fillWidth().fillHeight()"
        for (source, isLifted) in [(raised, false), (lifted, true)] {
            for policy in isLifted ? [LoomNativeHitPolicy.view, .none] : [.view, .subviews, .none] {
                try show(policy, photo: source)
                if isLifted { hosted["inner"]?.layer?.zPosition = -1 }
                draw(3)
                XCTAssertEqual(stage.screen.lifted.isEmpty, !isLifted)
                XCTAssertEqual([(Float(50), Float(50)), (300, 100)].map { use(x: $0.0, y: $0.1) }, [policy == .view ? photo : page, policy == .none ? page : inner])
                hosted["photo"]?.hitTestRegions = [CGRect(x: 200, y: 0, width: 200, height: 300)]
                XCTAssertEqual(use(x: 50, y: 50), page)
            }
        }
    }

    func testAPresentedElementStaysWithItsOwnerUnderAnyPolicyOfItsHost() throws {
        for policy in [LoomNativeHitPolicy.view, .subviews, .none] {
            let owner = try place("photo", "ZStack(alignment: .topLeading) { ZStack { \(Self.photo) }.frame(width: 200, height: 200).background(\"#ff0000\").aboveNatives() }.frame(width: 200, height: 200).id(\"part\")", width: 200, height: 200)
            let cover = try place("cover")
            let host = LoomPresentationHost(frame: .zero), slot = LoomViewSlot(host)
            slot.hitPolicy = policy
            let view = try showPage(slot)
            owner.setPresentationHosts([(try XCTUnwrap(owner.element(id: "part")), host)])
            draw(3)
            XCTAssertEqual(use(), photo.filter { $0 != "page hover" })
            view.hitTestRegions = [CGRect(x: 0, y: 0, width: 50, height: 300)]
            XCTAssertEqual(use(), ["cover hover", "cover menu", "cover tap"])
            for each in [view, cover, owner] { each.removeFromSuperview() }
        }
    }

    func testAViewInsideAPresentedElementFollowsItsPolicy() throws {
        for policy in [LoomNativeHitPolicy.view, .none] {
            let slot = try slot("inner", Self.photo, policy), owner = try place("owner", "ZStack { Media(\"inner\").frame(width: 200, height: 200) }.frame(width: 200, height: 200).id(\"part\")", media: slot, width: 200, height: 200)
            let cover = try place("cover"), host = LoomPresentationHost(frame: owner.frame)
            window.root.addSubview(host)
            owner.setPresentationHosts([(try XCTUnwrap(owner.element(id: "part")), host)])
            draw(3)
            XCTAssertEqual(use(), policy == .view ? inner.filter { $0 != "page hover" } : ["cover hover", "cover menu", "cover tap"])
            for each in [host, cover, owner] { each.removeFromSuperview() }
        }
    }

    func testAModalThatLetsThePointerThroughKeepsOnlyItsCard() throws {
        try show(.none)
        let chrome = "state modal = nil\nstate requested = nil\nZStack(alignment: .topLeading) { Rect().fillWidth().fillHeight().onTap { emit(\"background\") }; ZStack { Media(\"modal:content\").fillWidth().fillHeight() }.frame(width: 200, height: 300).id(\"modal.container\") }.fillWidth().fillHeight()"
        let cover = ["cover hover", "cover menu", "cover tap"]
        for (facts, expected, offset) in [([:], [["modal background"], cover], 0), (["redirects": true], [page, cover], 20), (["focus": .null, "keys": false], [page, page], 40)] as [(LoomRecord, [[String]], CGFloat)] {
            let sheet = try SheetCard(place("cover", width: 200), facts.merging(["animated": false]), chrome: chrome, in: window) { [weak self] in if $0 == "background" { self?.heard.append("modal \($0)") } }
            draw(3)
            XCTAssertEqual([300, 100].map { use(x: $0) }, expected)
            sendLed { loom_host_send_scroll(300, 100, 0, -20) }
            XCTAssertEqual(try XCTUnwrap(hosted["page"]?.element(id: "page")).scrollOffset.y, offset)
            sheet.close()
            draw(3)
        }
    }

    func testAPressStaysWithTheViewThatTookIt() throws {
        try show(.view)
        hosted["photo"]?.hitTestRegions = [CGRect(x: 0, y: 0, width: 200, height: 300)]
        ledSteps([(UInt32(0), Float(199)), (1, 199), (3, 201), (2, 201)].map { kind, x in { self.send(kind, x, 100) } })
        XCTAssertEqual(Set(heard.filter { $0.hasSuffix(" tap") }), ["photo tap"])
    }
}
#endif
