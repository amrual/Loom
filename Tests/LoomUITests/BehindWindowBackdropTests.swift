import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class BehindWindowBackdropTests: LoomUITestCase {
    private func material(_ source: String) throws -> LoomMaterial {
        let view = try openPage(source, width: 320, height: 80, trust: .app)
        let window = makeWindow(frame: NSRect(x: 0, y: 0, width: 320, height: 80), deferred: true)
        window.isOpaque = false
        window.backgroundColor = .clear
        window.contentView = view
        windows.append(window)
        view.updateNow()
        let layer = try XCTUnwrap(view.mountedLayer("m"))
        return try XCTUnwrap(layer.surface?.material)
    }

    private func backdropLayers(_ layer: CALayer?) -> [CALayer] {
        guard let layer else { return [] }
        let own = NSStringFromClass(type(of: layer)) == "CABackdropLayer" ? [layer] : []
        return own + (layer.sublayers ?? []).flatMap { backdropLayers($0) }
    }

    func testTheDefaultBlendingStaysWithinTheWindow() throws {
        let m = try material("ZStack { Rect().backdrop(material: \"menu\").frame(width: 300, height: 60).id(\"m\") }")
        XCTAssertEqual(m.key?.behindWindow, false)
    }

    func testBehindWindowBlendingClonesAWindowServerAwareBackdrop() throws {
        try XCTSkipIf(LoomMaterialTemplates.reduceTransparency())
        let m = try material("ZStack { Rect().backdrop(material: \"menu\", blending: \"behindWindow\").frame(width: 300, height: 60).id(\"m\") }")
        let key = try XCTUnwrap(m.key)
        XCTAssertTrue(key.behindWindow)
        XCTAssertNotEqual(key, LoomMaterialKey(material: key.material, dark: key.dark, reduced: key.reduced))
        let backdrops = backdropLayers(m.backdrop)
        XCTAssertFalse(backdrops.isEmpty)
        XCTAssertTrue(backdrops.contains { ($0.value(forKey: "windowServerAware") as? Bool) == true })
        XCTAssertGreaterThan(m.backdrop?.sublayers?.count ?? 0, 1)
        XCTAssertEqual(m.tint.backgroundColor?.alpha, 0)
        XCTAssertEqual(m.backdrop?.bounds.size, CGSize(width: 300, height: 60))
    }

    func testAnyMaterialKeepsTheWholeBehindWindowView() throws {
        try XCTSkipIf(LoomMaterialTemplates.reduceTransparency())
        let m = try material("ZStack { Rect().backdrop(material: \"window\", blending: \"behindWindow\").frame(width: 300, height: 60).id(\"m\") }")
        XCTAssertEqual(m.key?.keepsWholeView, true)
        XCTAssertTrue(backdropLayers(m.backdrop).contains { ($0.value(forKey: "windowServerAware") as? Bool) == true })
        XCTAssertEqual(m.tint.backgroundColor?.alpha, 0)
    }

    func testABehindWindowBackdropSitsUnderTheViewMask() throws {
        try XCTSkipIf(LoomMaterialTemplates.reduceTransparency())
        let m = try material("ZStack { Rect().backdrop(material: \"menu\", blending: \"behindWindow\").id(\"m\").mask { ZStack(alignment: .topLeading) { Rect().cornerRadius(18).frame(width: 260, height: 44); Circle().frame(width: 16, height: 16).offset(x: 270, y: 40) } }.shadow(8).frame(width: 300, height: 60) }")
        XCTAssertEqual(m.key?.behindWindow, true)
        XCTAssertTrue(backdropLayers(m.root).contains { ($0.value(forKey: "windowServerAware") as? Bool) == true })
        var masked = false
        var layer = m.root.superlayer
        while let current = layer, !masked {
            masked = current.mask != nil
            layer = current.superlayer
        }
        XCTAssertTrue(masked)
    }

    func testMissingTitlebarTemplatesReachTheInactiveWithinWindowLayer() throws {
        let cache = LoomMaterialTemplates.cache
        let missing = LoomMaterialTemplates.missing
        let reduced = LoomMaterialTemplates.reduceTransparency
        defer {
            LoomMaterialTemplates.cache = cache
            LoomMaterialTemplates.missing = missing
            LoomMaterialTemplates.reduceTransparency = reduced
        }
        LoomMaterialTemplates.reduceTransparency = { false }
        let active = LoomMaterialKey(material: 3, dark: false, reduced: false)
        var inactive = active
        inactive.inactive = true
        var behind = active
        behind.behindWindow = true
        var wanted = behind
        wanted.inactive = true
        LoomMaterialTemplates.cache = [:]
        LoomMaterialTemplates.missing = [active, inactive, behind, wanted]
        let m = try material(#"ZStack { Rect().backdrop(material: "titlebar", appearance: "light", blending: "behindWindow", followsWindow: true).frame(width: 300, height: 60).id("m") }"#)
        m.setInactive(true)
        XCTAssertEqual(m.key, wanted)
        XCTAssertNil(m.backdrop)
        m.setInactive(false)
        LoomMaterialTemplates.cache[inactive] = try NSKeyedArchiver.archivedData(withRootObject: CALayer(), requiringSecureCoding: false)
        m.setInactive(true)
        XCTAssertNotNil(m.backdrop)
    }

    func testAnUncapturableBehindWindowTemplateFallsBackToTheWithinWindowOne() throws {
        try XCTSkipIf(LoomMaterialTemplates.reduceTransparency())
        let behind = LoomMaterialKey(material: LoomMaterialTemplates.menuRaw, dark: false, reduced: false, behindWindow: true)
        LoomMaterialTemplates.cache[behind] = nil
        LoomMaterialTemplates.missing.insert(behind)
        defer { LoomMaterialTemplates.missing.remove(behind) }
        let m = try material(#"ZStack { Rect().backdrop(material: "menu", appearance: "light", blending: "behindWindow").frame(width: 300, height: 60).id("m") }"#)
        XCTAssertEqual(m.key, behind)
        let layer = try XCTUnwrap(m.backdrop)
        let backdrops = backdropLayers(layer)
        XCTAssertFalse(backdrops.isEmpty)
        XCTAssertFalse(backdrops.contains { ($0.value(forKey: "windowServerAware") as? Bool) == true })
    }
}
