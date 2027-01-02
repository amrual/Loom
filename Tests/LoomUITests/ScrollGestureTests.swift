import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class ScrollGestureTests: LoomUITestCase {
    private func handlerView() throws -> LoomMacPageView {
        try hostedPage("""
        state total = 0.0
        state phases = ""
        state momentums = 0
        state sx = -1.0
        state sy = -1.0
        state stamp = 0.0
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 80, height: 60).margin(leading: 100, top: 50)
                .onScroll {
                    total = total + dy
                    phases = phases + phase + ","
                    if momentum { momentums += 1 }
                    sx = x
                    sy = y
                    stamp = t
                }
                .id("target")
            Rect().frame(width: 80, height: 60).margin(leading: 250, top: 50).id("plain")
        }
        """)
    }

    private func text(_ view: LoomMacPageView, _ name: String) -> String {
        if case let .string(s)? = view.runtime.value(of: name) { return s }
        return ""
    }

    private let inside = CGPoint(x: 130, y: 70)

    func testKeyHandlerHearsAutoRepeat() throws {
        let view = try hostedPage("""
        state steps = 0
        on key(name, modifiers, repeated) { if !repeated { steps += 1 } }
        Rect().frame(width: 400, height: 300)
        """)
        view.routesKeys = true
        for repeated in [false, true, true, false] {
            let event = try XCTUnwrap(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: 0, context: nil,
                characters: "\u{F703}", charactersIgnoringModifiers: "\u{F703}", isARepeat: repeated, keyCode: 124))
            view.keyDown(with: event)
        }
        XCTAssertEqual(number(view, "steps"), 2, accuracy: 0.0001)
    }

    func testHSBMixWalksTheShorterHueArcInGenericRGB() throws {
        let theme = LoomTheme.light
        let from = try XCTUnwrap(theme.resolve(.rgba(0x3390ecff)))
        let to = try XCTUnwrap(theme.resolve(.rgba(0xff3b30ff)))
        let ref = try XCTUnwrap(ColorRef(string: "mixhsb(#3390ec,#ff3b30,0.37)"))
        let mixed = try XCTUnwrap(theme.resolve(ref))
        let start = try XCTUnwrap(NSColor(cgColor: from)?.usingColorSpace(.sRGB))
        let end = try XCTUnwrap(NSColor(cgColor: to)?.usingColorSpace(.sRGB))
        var hue = end.hueComponent - start.hueComponent
        if hue > 0.5 { hue -= 1 }
        if hue < -0.5 { hue += 1 }
        let expected = NSColor(calibratedHue: (start.hueComponent + hue * 0.37 + 1).truncatingRemainder(dividingBy: 1),
            saturation: start.saturationComponent + (end.saturationComponent - start.saturationComponent) * 0.37,
            brightness: start.brightnessComponent + (end.brightnessComponent - start.brightnessComponent) * 0.37, alpha: 1).cgColor
        XCTAssertEqual(mixed.colorSpace?.name, expected.colorSpace?.name)
        for (a, b) in zip(try XCTUnwrap(mixed.components), try XCTUnwrap(expected.components)) {
            XCTAssertEqual(a, b, accuracy: 0.000001)
        }
        XCTAssertEqual(ref.string, "mixhsb(#3390ecff,#ff3b30ff,0.37)")
        XCTAssertEqual(ColorRef.mixedGenericRGB(.token("accent"), .token("redUI"), 0, hsb: true), .token("accent"))
    }

    func testDocumentsWithoutOnScrollNeverClaimEventsAndScrollViewsStillScroll() throws {
        let view = try hostedPage("""
        ScrollView {
            VStack(spacing: 0) {
                Rect().frame(width: 300, height: 1000).fill("#3366cc")
            }
        }.frame(width: 300, height: 200)
        """)
        XCTAssertFalse(view.runtime.scrollHandlers)
        XCTAssertNil(view.session.handle?.observe([.string("wheelHandler"), .double(100), .double(100), .null, .null]))
        view.scrollWheel(with: try gesture(0, phase: 1), at: CGPoint(x: 100, y: 100))
        view.scrollWheel(with: try gesture(-40), at: CGPoint(x: 100, y: 100))
        view.updateNow()
        XCTAssertNotEqual(try XCTUnwrap(view.pageScroll).scrollOffset.y, 0)
    }

    func testARealWheelEventReachesTheHandlerThroughTheView() throws {
        let view = try handlerView()
        view.scrollWheel(with: wheel(dy: -12), at: inside)
        XCTAssertEqual(text(view, "phases"), ",")
        XCTAssertNotEqual(number(view, "total"), 0)
    }

    func testNativePhasesAndModifiersKeepTheirMeaning() {
        let phases: [(NSEvent.Phase, LoomEventPhase)] = [
            ([], []), (.mayBegin, .mayBegin), (.began, .began), (.changed, .changed), (.stationary, .stationary), (.ended, .ended), (.cancelled, .cancelled),
        ]
        for (native, portable) in phases { XCTAssertEqual(LoomEventPhase(native), portable) }
        let modifiers: [(NSEvent.ModifierFlags, LoomModifierFlags)] = [
            ([], []), (.shift, .shift), (.control, .control), (.option, .option), (.command, .command), ([.shift, .command], [.shift, .command]),
        ]
        for (native, portable) in modifiers { XCTAssertEqual(LoomModifierFlags(native), portable) }
        XCTAssertEqual(LoomMacPageView.keyModifiers([.control, .option, .command, .shift, .capsLock]), ["shift", "cmd", "option", "ctrl"])
    }
}
