import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class FixedAlphaColorTests: XCTestCase {
    func testTheWrittenFixedAlphaReadsBack() throws {
        let color = try XCTUnwrap(ColorRef.withAlpha(.themed(.token("card"), .rgba(0x000000ff)), 0.5))
        XCTAssertEqual(color.string, "card@=0.5|#000000ff@=0.5")
        XCTAssertEqual(ColorRef(string: color.string), color)
    }

    private func value(_ expression: String) throws -> Value {
        let view = try openPage("import time\nstate amount = 1\nstate c = nil\non run { c = \(expression) }\nText(\"\")", width: 10, height: 10, trust: .app)
        XCTAssertTrue(view.runtime.handle("run", []))
        return view.runtime.value(of: "c") ?? .null
    }

    func testSetAlphaReplacesTheAlphaOfOpaqueAndTranslucentTokens() throws {
        for isDark in [false, true] {
            var theme = isDark ? LoomTheme.dark : LoomTheme.light
            theme.colors["glass"] = CGColor(srgbRed: 0.2, green: 0.4, blue: 0.6, alpha: 0.35)
            for token in ["background", "glass"] {
                let base = try XCTUnwrap(theme.colorOrNil(.token(token)))
                for (written, alpha) in [("1", 1.0), ("0.5", 0.5), ("amount", 1.0)] {
                    let ref = try XCTUnwrap(ColorRef(try value("color(.\(token), setAlpha: \(written))")))
                    XCTAssertEqual(theme.colorOrNil(ref), base.copy(alpha: CGFloat(alpha)), "\(token) \(written) dark \(isDark)")
                }
                let faded = try XCTUnwrap(ColorRef(try value("color(.\(token), opacity: 0.5)")))
                XCTAssertEqual(try XCTUnwrap(theme.colorOrNil(faded)).alpha, base.alpha * 0.5, accuracy: 1e-6)
                XCTAssertEqual(try value("color(.\(token), alpha: 0.5)"), try value("color(.\(token), opacity: 0.5)"), "alpha: stays the other name of opacity:")
            }
        }
    }

    func testALayerFollowsTheThemeWithASetAlpha() throws {
        var theme = LoomTheme.light
        theme.colors["glass"] = CGColor(srgbRed: 1, green: 0, blue: 0, alpha: 0.2)
        let view = try rendered("Rect().fill(color(.glass, setAlpha: 1)).frame(width: 10, height: 10).id(\"r\")", width: 20, height: 20, theme: theme, trust: .app)
        let layer = try XCTUnwrap(view.element(id: "r")?.renderObject as? CALayer)
        XCTAssertEqual(layer.backgroundColor?.alpha, 1)
        var next = LoomTheme.dark
        next.colors["glass"] = CGColor(srgbRed: 0, green: 1, blue: 0, alpha: 0.3)
        view.replaceTheme(next)
        view.updateNow()
        XCTAssertEqual(layer.backgroundColor, CGColor(srgbRed: 0, green: 1, blue: 0, alpha: 1))
    }

    func testTheMediaClockIsCoreAnimations() throws {
        let before = CACurrentMediaTime(), now = try XCTUnwrap(value("time.media()").asDouble)
        XCTAssertGreaterThanOrEqual(now, before)
        XCTAssertLessThanOrEqual(now, CACurrentMediaTime())
        XCTAssertThrowsError(try LoomCompiler.compile("import time\nText(str(time.media()))", trust: .user))
    }
}
