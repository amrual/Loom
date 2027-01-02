import LoomApp
import CLoomMacDisplay
import AppKit
import CoreText
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class NativeHostTextParityTests: HostTextTestCase {
    private let names = [
        "Alice Cooper",
        "W",
        "Жанна Агузарова",
        "李小龙",
        "مرحبا بالعالم",
        "Émile Zola 👋",
        "Name with trailing space ",
        "A considerably longer profile name that will wrap onto a second line here",
    ]

    private func mount(_ source: String, state: [String: Value]) throws -> LoomMacPageView {
        let view = openPage(document: try LoomCompiler.compile(source), theme: .light, initialState: state,
                            frame: NSRect(x: 0, y: 0, width: 900, height: 300), trust: .app, rendersInitially: false)
        view.updateNow()
        return view
    }

    private func raster(_ box: TextBox, size: CGSize, scale: CGFloat) throws -> Data {
        let image = try XCTUnwrap(TextRasterizer.draw(box, color: CGColor(gray: 0, alpha: 1), size: size, scale: scale,
                                                      inset: Insets(), align: .start, space: CGColorSpace(name: CGColorSpace.sRGB)!))
        return try XCTUnwrap(image.dataProvider?.data) as Data
    }

    private func compare(_ text: String, size: CGFloat, weight: String, width: CGFloat, lines: Int, center: Bool) throws {
        let font = NSFont.systemFont(ofSize: size, weight: LoomTheme.weight(weight).native)
        let string = NSAttributedString(string: text, attributes: [.font: font, .foregroundColor: NSColor.black])
        guard let host = TextSystem.shapeAttributedText(string, maxWidth: width, alignment: center ? .center : .natural, lineLimit: lines) else {
            return XCTFail("no host layout for \(text)")
        }
        let id = "parity/\(text)/\(size)/\(width)/\(lines)"
        LoomHostText.shared.register(id, host.withFixedColors())
        let align = center ? ".textAlign(.center)" : ".textAlign(.natural)"
        let view = try mount("""
        state text = ""
        state host = []
        state size = 13
        state width = 100
        state lines = 1
        ZStack(alignment: .topLeading) {
            Text(spans: host).id("host")
            Text(spans: [["text": text]]).font(size: size, weight: .\(weight)).fontDesign(.app).lineLimit(lines)\(align).frame(width: width).id("native")
        }
        """, state: ["text": .string(text), "host": .list([.record(["text": .string(text), "host": .string(id)])]),
                     "size": .double(Double(size)), "width": .double(Double(host.size.width)), "lines": .int(lines)])
        let hostBox = try XCTUnwrap(view.attachmentLayers(id: "host").lazy.compactMap(LoomMacKeptPaint).compactMap { ($0 as? PaintedText)?.box ?? ($0 as? (LiveTextLayer, TextBox))?.1 }.first)
        let native = try XCTUnwrap(view.element(id: "native"))
        let nativeBox = try XCTUnwrap(view.text.box(native, maxWidth: native.frame.width))
        let label = "\(text) \(size) \(width) \(lines)"
        XCTAssertEqual(nativeBox.size, host.size, label)
        XCTAssertEqual(native.frame.size, host.size, label)
        XCTAssertEqual(nativeBox.lines.count, host.lines.count, label)
        for (a, b) in zip(nativeBox.lines, host.lines) {
            XCTAssertEqual(CTLineGetStringRange(a).location, CTLineGetStringRange(b).location, label)
        }
        for (a, b) in zip(nativeBox.origins, host.origins) {
            XCTAssertEqual(a.x, b.x, accuracy: 0.001, label)
            XCTAssertEqual(a.y, b.y, accuracy: 0.001, label)
        }
        let measured = LoomTextMeasure.measure(.string(text), font: .record(["size": .double(Double(size)), "weight": .string(weight)]),
                                               maxWidth: .double(Double(width)), lineLimit: .int(lines))
        XCTAssertEqual(measured, [Double(host.size.width), Double(host.size.height), Double(host.lines.count)], label)
        for scale in [CGFloat(1), 2] {
            let a = try raster(nativeBox, size: host.size, scale: scale), b = try raster(hostBox, size: host.size, scale: scale)
            var worst = 0, count = 0, firstAt = -1
            for i in 0..<min(a.count, b.count) where a[i] != b[i] { worst = max(worst, abs(Int(a[i]) - Int(b[i]))); count += 1; if firstAt < 0 { firstAt = i } }
            XCTAssertEqual(count, 0, "\(label) @\(scale)x worst \(worst) first \(firstAt) a \(a[max(0,firstAt)]) b \(b[max(0,firstAt)]) smooth \(nativeBox.smoothFonts(at: scale)) \(hostBox.smoothFonts(at: scale))")
        }
    }

    func testNativeTextMatchesHostShapedTextAcrossProfileSizes() throws {
        for name in names {
            for size in [CGFloat(18), 16.5, 15.25, 14] {
                for (width, lines) in [(CGFloat(1000), 1), (180, 1), (90, 1), (220, 2)] {
                    try compare(name, size: size, weight: "medium", width: width, lines: lines, center: true)
                }
            }
            try compare(name, size: 13, weight: "regular", width: 400, lines: 1, center: false)
            try compare(name, size: 12, weight: "medium", width: 400, lines: 1, center: false)
        }
    }

    func testPillSpanMatchesTheNativeTopicCaptionGeometry() throws {
        for title in ["Hiking club", "منتدى المدينة", "日本語のフォーラム"] {
            let font = NSFont.systemFont(ofSize: 13, weight: .medium)
            let lineHeight = floor(CTFontGetAscent(font) + CTFontGetDescent(font))
            let spacing = floor(lineHeight * 0.12)
            let view = try mount("""
            state title = ""
            ZStack(alignment: .topLeading) {
                Text(spans: [["text": title, "background": "#3366ff33", "pill": true]]).font(size: 13, weight: .medium)
                    .textAlign(.center).padding(leading: 10, trailing: 10, top: 2).id("pill")
            }
            """, state: ["title": .string(title)])
            let element = try XCTUnwrap(view.element(id: "pill"))
            let box = try XCTUnwrap(view.text.box(element, maxWidth: element.frame.width))
            let line = try XCTUnwrap(box.lines.first)
            let lineWidth = CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil) - CTLineGetTrailingWhitespaceWidth(line))
            let shapedWidth = ceil(lineWidth)
            XCTAssertEqual(box.backgrounds.count, 1)
            guard case let .pill(rect)? = box.backgroundFigures().first?.figure else { return XCTFail(title) }
            let origin = try XCTUnwrap(box.origins.first)
            XCTAssertEqual(rect.width, shapedWidth + 20, accuracy: 0.001, title)
            XCTAssertEqual(rect.height, lineHeight + 5, title)
            XCTAssertEqual(rect.minX, -10, accuracy: 0.001, title)
            XCTAssertEqual(rect.minY, -2, title)
            XCTAssertEqual(origin.y - rect.minY, lineHeight - 2 * spacing + 2, title)
            XCTAssertEqual(origin.x - rect.minX, CGFloat(CTLineGetPenOffsetForFlush(line, 0.5, Double(shapedWidth + 20))), accuracy: 0.001, title)
            let image = try XCTUnwrap(TextRasterizer.draw(box, color: CGColor(gray: 0, alpha: 1), size: element.frame.size, scale: 2,
                                                          inset: Insets(top: 2, leading: 10, bottom: 0, trailing: 10), align: .center,
                                                          space: CGColorSpace(name: CGColorSpace.sRGB)!))
            let data = try XCTUnwrap(image.dataProvider?.data) as Data
            let o = TextLayer.outset
            let corner = (Int(o.height * 2) + 1) * image.bytesPerRow + (Int(o.width * 2) + Int(rect.height)) * 4 + 3
            XCTAssertGreaterThan(data[corner], 0, title)
        }
    }

    func testPillSpanModifierCompilesToAPillRecord() throws {
        let view = try mount("""
        Text { Span("Hiking club").pill(.accent, padding: 6) }.padding(h: 6, top: 2, bottom: 3).id("pill")
        """, state: [:])
        let box = try XCTUnwrap(view.element(id: "pill").map { view.text.box($0, maxWidth: $0.frame.width) })
        XCTAssertEqual(box.backgrounds.count, 1)
        XCTAssertEqual(box.backgrounds.first?.shape, .pill)
        XCTAssertEqual(box.backgrounds.first?.padding, 6)
    }
}

final class PageLeaseTests: LoomUITestCase {
    private struct Version: Hashable {
        let key: String
        let revision: Int
    }

    private struct Payload {
        let version: Version
        let id: String
        let generation: UInt64
        let line: CTLine

        var spans: Value {
            .list([.record(["host": .string(id), "gen": .int(Int(generation)), "text": .string("Fallback")])])
        }
    }

    private final class Probe {
        let registry = LoomHostText()
        var current: [LoomLazyRowLifetime: Payload] = [:]
        var lookup: [Version: Payload] = [:]
        var realized: [LoomLazyRowLifetime] = []
        var retired: [LoomLazyRowLifetime] = []
        var heightForKey: (String) -> Int = { _ in 40 }
        var metadataReads = 0
        var misses: Set<Version> = []
        var subscriptions = 0
        var onPrepare: ((LoomLazyRowLifetime) -> Void)?
        var onRetire: ((LoomLazyRowLifetime, Payload) -> Void)?
        var onSubscribe: (() -> Void)?
        private var nextID = 0

        func context() -> LoomUIContext {
            let library = LoomLibrary(name: "lease", summary: "Realized row test resources.", functions: [
                LoomFunction("spans", ["key", "revision"], access: .app, summary: "Reads the current payload."),
                LoomFunction("visible", ["key", "revision"], access: .app, summary: "Reads from speculative metadata."),
                LoomFunction("feed", kind: .source, access: .app, summary: "Tracks source activation."),
            ])
            let libraries = LoomLibraries([library])
            libraries.implement("lease.spans") { [weak self] args in
                self?.read(args)?.spans ?? .list([.record(["text": .string("Fallback")])])
            }
            libraries.implement("lease.visible") { [weak self] args in
                self?.metadataReads += 1
                _ = self?.read(args)
                return .bool(true)
            }
            libraries.implementSource("lease.feed") { [weak self] _, _, push in
                self?.subscriptions += 1
                self?.onSubscribe?()
                push(.int(1))
                return {}
            }
            var context = LoomUIContext(theme: .light, localize: { $0 })
            context.libraries = libraries
            return context
        }

        private func read(_ args: [Value]) -> Payload? {
            guard let key = args[0].asString, let revision = args[1].asInt else { return nil }
            let version = Version(key: key, revision: revision)
            let payload = lookup[version]
            if payload == nil { misses.insert(version) }
            return payload
        }

        func bind(_ view: LoomMacPageView) -> Bool {
            view.bindRowResources(prepare: { [self] lifetime, item in
                XCTAssertTrue(Thread.isMainThread)
                guard case let .record(raw) = item, let revision = raw["rev"]?.asInt else {
                    return XCTFail("Expected the original compact row record")
                }
                XCTAssertEqual(raw.count, 3)
                XCTAssertEqual(raw["k"], lifetime.key)
                XCTAssertEqual(raw["h"], .int(heightForKey(lifetime.key.text)))
                realized.append(lifetime)
                _ = stage(lifetime, revision: revision)
                onPrepare?(lifetime)
            }, retire: { [self] lifetime in
                XCTAssertTrue(Thread.isMainThread)
                guard let payload = current.removeValue(forKey: lifetime) else { return XCTFail("Lifetime ended twice") }
                onRetire?(lifetime, payload)
                release(payload)
                retired.append(lifetime)
            })
        }

        func stage(_ lifetime: LoomLazyRowLifetime, revision: Int) -> Payload? {
            let version = Version(key: lifetime.key.text, revision: revision)
            nextID += 1
            let id = "rows/\(nextID)"
            let string = NSAttributedString(string: "Hosted \(version.key) revision \(revision)", attributes: [
                .font: NSFont.systemFont(ofSize: 13), .foregroundColor: NSColor.black,
            ])
            let line = CTLineCreateWithAttributedString(string)
            guard let layout = LoomHostTextLayout(lines: [line], origins: [CGPoint(x: 0, y: 13)],
                                                  size: CGSize(width: 156, height: 17), lineHeight: 17, string: string,
                                                  paletteIdentity: LoomTheme.light.identity, supported: true),
                  let generation = registry.admit([(id: id, layout: layout)])?.first else {
                XCTFail("The scoped registry must admit every realized test payload")
                return nil
            }
            let payload = Payload(version: version, id: id, generation: generation, line: line)
            lookup[version] = payload
            current[lifetime] = payload
            return payload
        }

        func release(_ payload: Payload) {
            if lookup[payload.version]?.id == payload.id { lookup[payload.version] = nil }
            registry.unregister(payload.id)
        }

        func lifetime(_ key: String) -> LoomLazyRowLifetime? {
            realized.last { $0.key == .string(key) }
        }
    }

    private func source(extra: String = "", child: String = "", withSource: Bool = false) -> String {
        """
        import lease
        state rows = []
        state show = true
        \(withSource ? "state feed = 0 from lease.feed()" : "")
        ScrollView {
            List(spacing: 0) {
                if show {
                    for row in rows key row.k {
                        if lease.visible(row.k, row.rev) != false {
                            let spans = lease.spans(row.k, row.rev)
                            Text(spans: spans).frame(height: row.h).fillWidth().id("m" + row.k)
                            \(child)
                        }
                    }.rowHeight(row.h)
                }
                \(extra)
            }
        }.fillHeight()
        """
    }

    private func makeView(_ probe: Probe, source: String? = nil, trust: LoomTrust = .app) throws -> LoomMacPageView {
        let context = probe.context()
        let document = try LoomCompiler.compile(source ?? self.source(), libraries: context.libraries, trust: .app)
        let view = openPage(document: document, context: context, frame: NSRect(x: 0, y: 0, width: 240, height: 80),
                            trust: trust, startsSources: false, rendersInitially: false, hostTextRegistry: probe.registry)
        view.renderMargins = (create: 0, keep: 0)
        return view
    }

    private func rows(_ count: Int, height: (Int) -> Int = { _ in 40 }) -> Value {
        .list((0..<count).map { .record(["k": .string("r\($0)"), "h": .int(height($0)), "rev": .int(1)]) })
    }

    private func assertDrawn(_ view: LoomMacPageView, payload: Payload, file: StaticString = #filePath, line: UInt = #line) {
        let id = "m" + payload.version.key
        let box = view.attachmentLayers(id: id).lazy.compactMap(LoomMacKeptPaint).compactMap { ($0 as? PaintedText)?.box ?? ($0 as? (LiveTextLayer, TextBox))?.1 ?? ($0 as? TextBox) }.first
        XCTAssertTrue(box?.lines.first === payload.line, file: file, line: line)
        XCTAssertEqual(box?.key.host?.generation, payload.generation, file: file, line: line)
        XCTAssertEqual(view.element(id: id)?.frame.height, 40, file: file, line: line)
    }

    private func drainUntil(_ predicate: () -> Bool) {
        let deadline = Date().addingTimeInterval(1)
        while !predicate(), Date() < deadline {
            RunLoop.main.run(until: Date().addingTimeInterval(0.01))
        }
        XCTAssertTrue(predicate())
    }

    private func boundView(_ probe: Probe, source: String? = nil) throws -> LoomMacPageView {
        let view = try makeView(probe, source: source)
        XCTAssertTrue(probe.bind(view))
        return view
    }

    func testOnlyTrustedLocalKeysAdmitResources() throws {
        let probe = Probe()
        let foreign = try makeView(probe, trust: .untrusted)
        XCTAssertFalse(probe.bind(foreign))
        set(foreign, "rows", rows(4))
        XCTAssertNotNil(foreign.element(id: "mr0"))
        let dynamic = "state prefix = \"prefix\"\n" + source().replacingOccurrences(of: "key row.k", with: "key prefix + row.k")
        let dependent = try makeView(probe, source: dynamic)
        XCTAssertFalse(probe.bind(dependent))
        set(dependent, "rows", rows(1))
        XCTAssertNotNil(dependent.element(id: "mr0"))
        let nested = try Self.fixture("lazy-resource-nested-row")
        let extra = try Self.fixture("platform-scroll-conditional-lease")
        let many = try makeView(probe, source: source(extra: extra, child: nested))
        XCTAssertFalse(probe.bind(many))
        set(many, "rows", rows(1))
        XCTAssertEqual(many.element(id: "childr0")?.style.text, "innerr0")
        XCTAssertEqual(many.element(id: "ordinaryr0")?.style.text, "r0")
        XCTAssertTrue(probe.realized.isEmpty)
        let view = try boundView(probe)
        XCTAssertFalse(probe.bind(view))
        set(view, "rows", rows(1))
        let text = try XCTUnwrap(view.attachmentLayer(id: "mr0"))
        let first = try XCTUnwrap(probe.lifetime("r0"))
        assertDrawn(view, payload: try XCTUnwrap(probe.current[first]))
        probe.onRetire = { _, _ in XCTAssertNil(text.superlayer) }
        set(view, "show", .bool(false))
        XCTAssertEqual(probe.retired, [first])
        XCTAssertEqual(probe.registry.count, 0)
    }

    func testRevealAndRecyclingPrepareBeforeReading() throws {
        for (count, destination) in [(100, 99), (5000, 4500)] {
            let probe = Probe()
            let view = try boundView(probe)
            view.runtime.set("rows", rows(count))
            XCTAssertTrue(probe.realized.isEmpty)
            view.updateNow()
            let first = try XCTUnwrap(probe.lifetime("r0"))
            let payload = try XCTUnwrap(probe.current[first])
            assertDrawn(view, payload: payload)
            let before = probe.realized
            if count == 5000 {
                let reads = probe.metadataReads
                XCTAssertFalse(view.reveal(id: "missing", animated: false, flash: false))
                XCTAssertGreaterThan(probe.metadataReads, reads + 4000)
                XCTAssertTrue(probe.misses.contains(Version(key: "r4500", revision: 1)))
                XCTAssertEqual(probe.realized, before)
                XCTAssertNil(probe.lifetime("r4500"))
                XCTAssertNotNil(probe.registry.layout(payload.id))
                XCTAssertNotNil(view.attachmentLayers(id: "mr0").compactMap(LoomMacKeptPaint).first)
            }
            probe.onRetire = { [weak view] token, _ in
                if token == first { XCTAssertNil(view?.attachmentLayers(id: "mr0").compactMap(LoomMacKeptPaint).first) }
            }
            if count == 100 {
                view.scroll(try XCTUnwrap(view.firstScroll()), toOffset: 99 * 40)
                view.updateNow()
                XCTAssertTrue(probe.misses.isEmpty)
            } else {
                XCTAssertTrue(view.reveal(id: "mr4500", animated: false, flash: false))
                XCTAssertGreaterThan(try XCTUnwrap(view.firstScroll()).scrollOffset.y, 100_000)
            }
            let next = try XCTUnwrap(probe.lifetime("r\(destination)"))
            let shown = try XCTUnwrap(probe.current[next])
            assertDrawn(view, payload: shown)
            XCTAssertLessThan(probe.realized.count, 30)
            drainUntil { probe.retired.contains(first) }
            XCTAssertNil(probe.registry.layout(payload.id))
            assertDrawn(view, payload: shown)
        }
    }

    func testMovesCoalescedReinsertAndBackedRefreshPreservePhysicalLifetime() throws {
        let probe = Probe()
        let view = try boundView(probe)
        set(view, "rows", rows(12))
        let lifetime = try XCTUnwrap(probe.lifetime("r0"))
        let payload = try XCTUnwrap(probe.current[lifetime])
        let rowItem = Value.record(["k": .string("r0"), "h": .int(40), "rev": .int(1)])
        XCTAssertTrue(view.runtime.applyListOps("rows", [.move(key: .string("r0"), to: 1, from: 0)]))
        view.updateNow()
        XCTAssertTrue(view.runtime.applyListOps("rows", [.remove(key: .string("r0"), at: 1), .insert(at: 0, record: rowItem)]))
        view.updateNow()
        XCTAssertTrue(probe.lifetime("r0") === lifetime)
        XCTAssertFalse(probe.retired.contains(lifetime))
        let window = keepWindow(view)
        let mounted = try XCTUnwrap(view.attachmentLayer(id: "mr0"))
        view.renderer.scale = window.backingScaleFactor == 1 ? 2 : 1
        view.viewDidChangeBackingProperties()
        XCTAssertTrue(view.attachmentLayer(id: "mr0") === mounted)
        view.update(context: probe.context())
        XCTAssertTrue(probe.lifetime("r0") === lifetime)
        XCTAssertFalse(probe.retired.contains(lifetime))
        assertDrawn(view, payload: payload)
    }

    func testReplacementsAreDrawnBeforeTheirPreviousLeaseRetires() throws {
        for count in [12, 30] {
            let probe = Probe()
            let view = try boundView(probe)
            set(view, "rows", rows(count))
            let first = try XCTUnwrap(probe.lifetime("r0"))
            let stable = try XCTUnwrap(probe.lifetime("r1"))
            let old = try XCTUnwrap(view.attachmentLayer(id: "mr0"))
            let key = count == 12 ? "replacement" : "patched"
            var replaced = false
            probe.onRetire = { [weak view, weak probe] lifetime, _ in
                guard lifetime === first, let view, let probe, let current = probe.lifetime(key), let next = probe.current[current] else { return }
                XCTAssertNil(old.superlayer)
                self.assertDrawn(view, payload: next)
                replaced = true
            }
            if count == 12 {
                let item = Value.record(["k": .string(key), "h": .int(40), "rev": .int(1)])
                XCTAssertTrue(view.runtime.applyListOps("rows", [.remove(key: first.key, at: 0), .insert(at: 0, record: item)]))
            } else {
                XCTAssertTrue(view.runtime.applyListOps("rows", [.patch(key: first.key, fields: ["k": .string(key)], at: 0)]))
            }
            view.updateNow()
            XCTAssertTrue(replaced)
            XCTAssertEqual(probe.retired, [first])
            guard count == 30 else { continue }
            let patched = try XCTUnwrap(probe.lifetime(key))
            let record = Value.record(["k": .string("updated"), "h": .int(40), "rev": .int(1)])
            XCTAssertTrue(view.runtime.applyListOps("rows", [
                .move(key: stable.key, to: 0, from: 1),
                .update(key: patched.key, record: record, at: 1),
            ]))
            view.updateNow()
            XCTAssertTrue(probe.lifetime("r1") === stable)
            XCTAssertEqual(probe.retired, [first, patched])
            let updated = try XCTUnwrap(probe.lifetime("updated"))
            assertDrawn(view, payload: try XCTUnwrap(probe.current[updated]))
        }
    }

    func testPrepareCannotReenterRowRealizationOrReplaceTheRuntime() throws {
        let probe = Probe()
        let view = try boundView(probe)
        let runtime = view.runtime
        let context = probe.context()
        let replacement = try LoomCompiler.compile("Text(\"replacement\")", trust: .app)
        probe.onPrepare = { [weak view, unowned probe] lifetime in
            guard lifetime.key == .string("r0"), let view else { return }
            XCTAssertTrue(view.runtime.isPreparingLazyRowResource)
            XCTAssertFalse(probe.bind(view))
            XCTAssertFalse(view.runtime.applyListOps("rows", [.remove(key: lifetime.key, at: 0)]))
            XCTAssertTrue(view.runtime.flush().removed.isEmpty)
            view.runtime.set("show", .bool(false))
            view.update(context: context, document: replacement)
            XCTAssertEqual(view.renderPasses, 0)
        }
        set(view, "rows", rows(10))
        probe.onPrepare = nil
        XCTAssertTrue(view.runtime === runtime)
        XCTAssertEqual(view.runtime.value(of: "show"), .bool(true))
        XCTAssertEqual(probe.realized.filter { $0.key == .string("r0") }.count, 1)
        XCTAssertTrue(probe.retired.isEmpty)
        assertDrawn(view, payload: try XCTUnwrap(probe.current[try XCTUnwrap(probe.lifetime("r0"))]))
    }

    func testStagedRevisionAndSameTurnDeleteKeepFrozenTextAndRejectBackgroundHostReads() throws {
        let probe = Probe()
        let view = try boundView(probe, source: Self.fixture("lazy-resource-revision"))
        keepWindow(view)
        set(view, "rows", rows(40))
        let token = try XCTUnwrap(probe.lifetime("r0"))
        let first = try XCTUnwrap(probe.current[token])
        let element = try XCTUnwrap(view.element(id: "mr0"))
        let hostKey = TextSystem.key(text: "", like: element)
        let text = view.text
        let ordinaryText = TextSystem(theme: .light, hostTextRegistry: probe.registry)
        ordinaryText.hostTextTrust = .app
        XCTAssertEqual(text.cached(hostKey, width: .greatestFiniteMagnitude)?.key.host?.generation, first.generation)
        let shaped = expectation(description: "background layout and warm cache lookup")
        DispatchQueue.global().async {
            let generation = text.currentGeneration
            XCTAssertNil(text.cached(hostKey, width: .greatestFiniteMagnitude)?.key.host)
            XCTAssertNil(text.layout(hostKey, width: 80, generation: generation)?.key.host)
            XCTAssertEqual(ordinaryText.layout(hostKey, width: 80, generation: nil)?.key.host?.generation, first.generation)
            shaped.fulfill()
        }
        wait(for: [shaped], timeout: 2)

        let second = try XCTUnwrap(probe.stage(token, revision: 2))
        XCTAssertTrue(view.runtime.applyListOps("rows", [.patch(key: .string("r0"), fields: ["rev": .int(2)], at: 0)]))
        var sawRebind = false
        view.onUpdate = { [weak view] _ in
            guard let view else { return }
            self.assertDrawn(view, payload: second)
            XCTAssertNotNil(probe.registry.layout(first.id))
            sawRebind = true
        }
        view.updateNow()
        view.onUpdate = nil
        XCTAssertTrue(sawRebind)
        XCTAssertTrue(probe.lifetime("r0") === token)
        probe.release(first)
        XCTAssertNil(probe.registry.layout(first.id))
        let frozen = try XCTUnwrap(view.attachmentLayer(id: "mr0"))
        let box = try XCTUnwrap((LoomMacKeptPaint(frozen) as? PaintedText)?.box)
        let wrapper = try XCTUnwrap(view.element(id: "exitr0"))
        let retiringTop = try XCTUnwrap(frozen.superlayer)
        let host = try XCTUnwrap(retiringTop.superlayer)
        XCTAssertTrue(frozen.superlayer === retiringTop)
        XCTAssertEqual(wrapper.style.transition, "|shrink/0.3")

        let third = try XCTUnwrap(probe.stage(token, revision: 3))
        let oldLayout = try XCTUnwrap(probe.registry.layout(second.id))
        let previousKey = TextSystem.key(text: "", like: element)
        let mayRead = DispatchSemaphore(value: 0)
        let staleJob = expectation(description: "queued host layout after retirement")
        DispatchQueue.global().async {
            mayRead.wait()
            XCTAssertNil(text.layout(previousKey, width: 80, generation: text.currentGeneration)?.key.host)
            XCTAssertNil(text.cached(previousKey, width: .greatestFiniteMagnitude)?.key.host)
            staleJob.fulfill()
        }
        XCTAssertTrue(view.runtime.applyListOps("rows", [
            .patch(key: .string("r0"), fields: ["rev": .int(3)], at: 0), .remove(key: .string("r0"), at: 0),
        ]))
        probe.onRetire = { [weak frozen, weak retiringTop, weak host, weak probe] lifetime, ending in
            guard lifetime == token else { return }
            XCTAssertEqual(ending.id, third.id)
            XCTAssertTrue(retiringTop?.superlayer === host)
            XCTAssertTrue(frozen?.superlayer === retiringTop)
            XCTAssertEqual((retiringTop?.animation(forKey: "retire") as? CABasicAnimation)?.keyPath, "opacity")
            XCTAssertEqual((retiringTop?.animation(forKey: "retireScale") as? CABasicAnimation)?.keyPath, "transform.scale")
            XCTAssertNil(frozen?.animation(forKey: "retire"))
            XCTAssertTrue(frozen.flatMap { (LoomMacKeptPaint($0) as? PaintedText)?.box } === box)
            XCTAssertNotNil(probe?.registry.layout(second.id))
            XCTAssertNotNil(probe?.registry.layout(third.id))
        }
        view.updateNow()
        XCTAssertEqual(probe.retired.filter { $0 == token }, [token])
        XCTAssertNil(probe.registry.layout(third.id))
        probe.release(second)
        XCTAssertNil(probe.registry.layout(second.id))
        XCTAssertTrue((LoomMacKeptPaint(frozen) as? PaintedText)?.box.lines.first === second.line)
        probe.registry.register(second.id, oldLayout)
        mayRead.signal()
        wait(for: [staleJob], timeout: 2)
        probe.registry.unregister(second.id)
    }

    func testConsumedFlushKeepsScopedRemovalCustodyThroughReentrantRetirement() throws {
        let probe = Probe()
        let view = try boundView(probe)
        set(view, "rows", rows(2))
        let first = try XCTUnwrap(view.attachmentLayer(id: "mr0"))
        let second = try XCTUnwrap(view.attachmentLayer(id: "mr1"))
        let expected = Set(probe.realized)
        let token = try XCTUnwrap(probe.lifetime("r0"))
        let payload = try XCTUnwrap(probe.current[token])
        let rawKey = TextSystem.key(text: "", like: try XCTUnwrap(view.element(id: "mr0")))
        let text = view.text
        let staleGeneration = text.currentGeneration
        let layout = try XCTUnwrap(probe.registry.layout(payload.id))

        view.runtime.set("show", .bool(false))
        _ = view.runtime.flush()
        XCTAssertTrue(probe.retired.isEmpty)
        XCTAssertTrue(view.hasPendingUpdate)
        XCTAssertNotNil(first.superlayer)
        XCTAssertNotNil(second.superlayer)
        var starting: Set<LoomLazyRowLifetime> = []
        probe.onRetire = { [weak view] lifetime, _ in
            XCTAssertTrue(starting.insert(lifetime).inserted)
            XCTAssertNil(first.superlayer)
            XCTAssertNil(second.superlayer)
            if starting.count == 1 {
                view?.updateNow()
                XCTAssertEqual(starting.count, 1)
            }
        }
        view.updateNow()
        probe.onRetire = nil
        XCTAssertEqual(starting, expected)
        XCTAssertEqual(Set(probe.retired), expected)
        XCTAssertEqual(probe.retired.count, expected.count)
        XCTAssertFalse(view.runtime.hasPendingLazyRowRemovals)

        let freshGeneration = text.currentGeneration
        let newRegistration = probe.registry.register(payload.id, layout)
        defer { probe.registry.unregister(payload.id) }
        let shaped = expectation(description: "stale and fresh host shaping after the last retirement")
        DispatchQueue.global().async {
            XCTAssertNil(text.cached(rawKey, width: .greatestFiniteMagnitude, generation: staleGeneration))
            XCTAssertNil(text.layout(rawKey, width: 80, generation: staleGeneration))
            XCTAssertEqual(text.layout(rawKey, width: 80, generation: freshGeneration)?.key.host?.generation, newRegistration)
            shaped.fulfill()
        }
        wait(for: [shaped], timeout: 2)
    }

    func testConsumedFlushDetachesTransparentChildOfLiveLeasedRow() throws {
        let child = try Self.fixture("platform-scroll-detached-lease-1")
        let extra = try Self.fixture("platform-scroll-detached-lease-2")
        let probe = Probe()
        let view = try boundView(probe, source: "state showChild = true\n" + source(extra: extra, child: child))
        let runtime = view.runtime
        runtime.set("rows", rows(1))
        view.updateNow()
        let lifetime = try XCTUnwrap(probe.lifetime("r0"))
        let payload = try XCTUnwrap(probe.current[lifetime])
        let childText = try XCTUnwrap(view.element(id: "leasedChild"))
        let transparentRoot = try XCTUnwrap(childText.parent)
        let childLayer = try XCTUnwrap(view.attachmentLayer(id: "leasedChild"))
        let ordinaryLayer = try XCTUnwrap(view.attachmentLayer(id: "ordinary"))
        XCTAssertTrue(transparentRoot.kind.isTransparent)
        XCTAssertTrue((LoomMacKeptPaint(childLayer) as? PaintedText)?.box.lines.first === payload.line)
        XCTAssertNotNil(childLayer.superlayer)
        XCTAssertNotNil(ordinaryLayer.superlayer)

        runtime.set("showChild", .bool(false))
        _ = runtime.flush()
        XCTAssertTrue(view.hasPendingUpdate)
        XCTAssertTrue(probe.lifetime("r0") === lifetime)
        XCTAssertFalse(runtime.hasPendingLazyRowRemovals)
        XCTAssertNotNil(childLayer.superlayer)

        view.updateNow()
        XCTAssertNil(childLayer.superlayer)
        XCTAssertTrue(view.attachmentLayer(id: "ordinary") === ordinaryLayer)
        XCTAssertNotNil(ordinaryLayer.superlayer)
        XCTAssertFalse(runtime.hasPendingLazyRowRemovals)
        XCTAssertTrue(probe.lifetime("r0") === lifetime)
        XCTAssertTrue(probe.retired.isEmpty)
        XCTAssertNotNil(probe.registry.layout(payload.id))
        assertDrawn(view, payload: payload)
    }

    func testScrollDoesNotNotifyObserversOfRuntimeReplacedDuringRetirement() throws {
        for consumeFlush in [false, true] {
            let probe = Probe()
            let view = try boundView(probe)
            let oldRuntime = view.runtime
            oldRuntime.set("rows", rows(10))
            view.updateNow()
            let scroll = try XCTUnwrap(view.firstScroll())
            var observed: [Element] = []
            let cancel = view.followScrolls { [weak view] in
                if let current = view?.firstScroll() { observed.append(current) }
            }
            defer { cancel() }
            view.scroll(scroll, by: 1)
            view.updateNow()
            XCTAssertEqual(observed.count, 1)
            XCTAssertTrue(observed.first === scroll)
            observed = []

            let context = probe.context()
            let replacement = try LoomCompiler.compile("Text(\"Replacement\")", libraries: context.libraries, trust: .app)
            probe.onRetire = { [weak view] _, _ in
                view?.update(context: context, document: replacement)
            }
            var updateCount = 0
            view.onUpdate = { _ in updateCount += 1 }
            oldRuntime.set("rows", .list([]))
            if consumeFlush { _ = oldRuntime.flush() }
            view.scroll(scroll, by: 1)
            view.updateNow()
            view.onUpdate = nil
            probe.onRetire = nil

            XCTAssertTrue(view.runtime.document == replacement)
            XCTAssertEqual(updateCount, 1)
            XCTAssertFalse(observed.contains { $0 === scroll })
        }
    }

    func testDocumentReplacementDetachesPendingRowsAndBindsBeforeActivatingSources() throws {
        let probe = Probe()
        let view = try boundView(probe, source: source(withSource: true))
        let retiredRuntime = view.runtime
        view.startSources()
        probe.heightForKey = { (Int($0.dropFirst()) ?? 0).isMultiple(of: 2) ? 40 : 86 }
        set(view, "rows", rows(600) { $0.isMultiple(of: 2) ? 40 : 86 })
        let oldText = try XCTUnwrap(view.attachmentLayer(id: "mr0"))
        let oldLifetime = try XCTUnwrap(probe.lifetime("r0"))
        let oldTokens = Set(probe.realized)
        retiredRuntime.set("show", .bool(false))
        _ = retiredRuntime.flush()
        XCTAssertNotNil(oldText.superlayer)
        XCTAssertTrue(probe.retired.isEmpty)
        probe.onRetire = { [weak oldText] lifetime, _ in
            if lifetime == oldLifetime { XCTAssertNil(oldText?.superlayer) }
        }
        let context = probe.context()
        let replacement = try LoomCompiler.compile("state replacement = true\n" + source(withSource: true),
                                                   libraries: context.libraries, trust: .app)
        var rebound = false
        probe.onSubscribe = { [unowned probe] in
            XCTAssertTrue(rebound)
            XCTAssertEqual(Set(probe.retired), oldTokens)
            XCTAssertEqual(probe.registry.count, 0)
        }
        let destination = Destination { page, _, values, _ in
            try view.replace(replacement, on: page, context: context, values: values, images: nil)
            try page.attach(view.session)
            XCTAssertFalse(view.runtime === retiredRuntime)
            XCTAssertTrue(view.runtime.document == replacement)
            XCTAssertEqual(retiredRuntime.activeSubscriptions, 0)
            XCTAssertTrue(probe.bind(view))
            rebound = true
        }
        var state = retiredRuntime.carriedSlots()
        state["show"] = .bool(true)
        let next = try Page("replacement", destination, state, .init(), nil)
        defer { next.close() }
        view.startSources()
        view.updateNow()
        probe.onSubscribe = nil
        XCTAssertTrue(rebound)
        XCTAssertEqual(probe.subscriptions, 2)
        XCTAssertEqual(Set(probe.retired), oldTokens)
        let newLifetime = try XCTUnwrap(probe.lifetime("r0"))
        XCTAssertNotEqual(oldLifetime, newLifetime)
        assertDrawn(view, payload: try XCTUnwrap(probe.current[newLifetime]))
        XCTAssertNil(probe.lifetime("r541"))
        let admissions = probe.realized
        let unrelated = try LoomCompiler.compile("state unrelated = true\n" + source(), libraries: context.libraries, trust: .app)
        view.update(context: context, document: unrelated)
        XCTAssertEqual(probe.realized, admissions)
        XCTAssertTrue(probe.current.isEmpty)
        XCTAssertEqual(probe.registry.count, 0)
        XCTAssertNotNil(view.attachmentLayer(id: "mr0"))
        let again = try XCTUnwrap(view.element(id: "mr0"))
        XCTAssertNil(view.text.box(again, maxWidth: again.frame.width).key.host)
    }

    func testPendingAndLiveRowsDetachOnLastRelease() throws {
        for count in [2, 200] {
            let probe = Probe()
            weak var owner: LoomMacPageView?
            weak var runtime: LoomRustSession?
            var retained: LoomMacPageView?
            try autoreleasepool {
                let view = try boundView(probe)
                owner = view
                runtime = view.runtime
                set(view, "rows", rows(count))
                let first = try XCTUnwrap(view.attachmentLayer(id: "mr0"))
                let second = try XCTUnwrap(view.attachmentLayer(id: "mr1"))
                probe.onRetire = { _, _ in
                    XCTAssertNil(first.superlayer)
                    XCTAssertNil(second.superlayer)
                }
                view.runtime.set("show", .bool(false))
                if count == 2 {
                    _ = view.runtime.flush()
                    retained = view
                }
                XCTAssertNotNil(first.superlayer)
                XCTAssertNotNil(second.superlayer)
            }
            if count == 2 {
                let released = expectation(description: "last reference released by publisher")
                DispatchQueue.global().async(execute: DispatchWorkItem {
                    retained?.publish("show", .bool(false))
                    retained = nil
                    released.fulfill()
                })
                wait(for: [released], timeout: 2)
            }
            drainUntil { owner == nil && runtime == nil && probe.retired.count == probe.realized.count }
            XCTAssertEqual(Set(probe.retired), Set(probe.realized))
            XCTAssertTrue(probe.current.isEmpty)
            XCTAssertEqual(probe.registry.count, 0)
        }
    }
}
