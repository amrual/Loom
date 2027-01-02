import AppKit
@testable import LoomCore
@testable import LoomCompiler
@testable import LoomUI
import XCTest

final class BindingFormsTests: XCTestCase {
    private final class Switch: EmptyControl { var changed: ((Value) -> Void)? }

    func testNativeToggleRunsItsOwnOnTapWhenItHasNoOnChange() throws {
        var made: [String: Switch] = [:]
        let document = try Document(data: LoomCompiler.compile("""
        state taps = 0
        state parent = 0
        VStack {
            Toggle(value: false).onTap { taps += 1 }.id("own")
            HStack { Toggle(value: false).id("inner") }.onTap { parent += 1 }
        }
        """).encoded())
        var context = LoomUIContext(theme: .light, localize: { $0 })
        context.nativeControls = [.toggle]
        context.makeNativeControl = { element, changed in
            let control = Switch()
            control.changed = changed
            made[element.style.id] = control
            return control
        }
        let view = openPage(document: document, context: context, frame: NSRect(x: 0, y: 0, width: 300, height: 200))
        let window = makeWindow(view)
        addTeardownBlock { window.close() }
        view.updateNow()
        XCTAssertEqual(made.count, 2)
        made["own"]?.changed?(.bool(true))
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "taps"), .int(1))
        XCTAssertEqual(view.runtime.value(of: "parent"), .int(0))
        made["inner"]?.changed?(.bool(true))
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "parent"), .int(1))
    }

    func testSegmentsWithOnTapDoNotTapTheirParent() throws {
        for isNative in [false, true] {
            var made: Switch?
            let document = try Document(data: LoomCompiler.compile("""
            state own = 0
            state parent = 0
            VStack {
                VStack { Segments(titles: ["A", "B"], selected: 0).onTap { own += 1 }.id("s") }.onTap { parent += 1 }
            }
            """).encoded())
            var context = LoomUIContext(theme: .light, localize: { $0 })
            if isNative {
                context.nativeControls = [.segments]
                context.makeNativeControl = { _, changed in
                    let control = Switch()
                    control.changed = changed
                    made = control
                    return control
                }
            }
            let view = openPage(document: document, context: context, frame: NSRect(x: 0, y: 0, width: 300, height: 200))
            let window = makeWindow(view)
            addTeardownBlock { window.close() }
            view.updateNow()
            if isNative {
                try XCTUnwrap(made?.changed)(.int(1))
            } else {
                let frame = try XCTUnwrap(view.pageRect(id: "s", skipHidden: true))
                click(view, CGPoint(x: frame.midX + frame.width / 4, y: frame.midY))
            }
            view.updateNow()
            XCTAssertEqual(view.runtime.value(of: "own"), .int(1), "native: \(isNative)")
            XCTAssertEqual(view.runtime.value(of: "parent"), .int(0), "native: \(isNative)")
        }
    }
}
