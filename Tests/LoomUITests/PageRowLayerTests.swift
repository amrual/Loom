import AppKit
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI
import XCTest
import LoomCoreAnimationCA

final class PageRowLayerTests: VisibleWindowTestCase {
    private func pieces(_ layer: CALayer) -> [CALayer] { [layer] + (layer.sublayers ?? []).flatMap(pieces) }

    private func startGlide(_ view: LoomMacPageView, dy: CGFloat, at point: CGPoint = CGPoint(x: 100, y: 100)) throws -> Double {
        let epoch = Date().timeIntervalSince1970 - CACurrentMediaTime()
        var clock = CACurrentMediaTime()
        for phase in [128, 1] + Array(repeating: 2, count: 9) + [4] as [Int64] {
            view.scrollWheel(with: try event(phase == 1 || phase == 2 ? dy : 0, phase: phase, at: clock), at: point)
            _ = view.display.advance(to: epoch + clock)
            clock += 1.0 / 120
        }
        for _ in 0..<3 {
            clock += 1.0 / 120
            _ = view.display.advance(to: epoch + clock)
        }
        return epoch + clock
    }

    func testHistoryBatchDuringWheelEvents() throws {
        for mixed in [true, false] {
            let dy: Int32 = mixed ? 14 : 7, start: CGFloat = mixed ? 1100 : 1400
            func record(_ k: Int) -> Value { .record(["k": .int(k), "h": .int(!mixed && k == 110 ? 640 : 38 + k % 5)]) }
            let art = CALayer(), hosted = LoomHostedArtwork(art, playsMedia: false)
            let size = CGSize(width: 240, height: 240)
            let view = try shown(openPage(document: LoomCompiler.compile(Self.fixture("rust-history-batch")), initialState: ["rows": .list((80..<140).map(record))], frame: CGRect(origin: .zero, size: size), layers: { _ in hosted }, trust: .app, rendersInitially: false))
            view.window?.orderFrontRegardless()
            let pins = openPage(document: try LoomCompiler.compile(Self.fixture("rust-history-pins")), theme: .light, frame: view.bounds, trust: .app, rendersInitially: false)
            view.addSubview(pins); pins.updateNow(); pins.pinRows(to: view)
            let scroll = try XCTUnwrap(view.firstScroll())
            view.scroll(scroll, toOffset: start)
            func pin(_ id: String) throws -> CALayer { try XCTUnwrap(pins.attachmentLayers(id: id).first) }
            let date = try pin("date"), photo = try pin("photo")
            let root = try XCTUnwrap(view.layer), content = view.content
            func marker(_ key: Int) throws -> CALayer {
                try XCTUnwrap(pieces(content).first { $0.bounds.width == CGFloat(50 + key) && $0.backgroundColor != nil })
            }
            let row = try marker(110)
            let epoch = Date().timeIntervalSince1970 - CACurrentMediaTime()
            var time = CACurrentMediaTime(), last: CGFloat?
            view.frameClock.useManualTime(period: 1.0 / 120)
            view.followPageScroll { last = $0.scrollOffset.y }
            func send(_ dy: Int32, phase: Int64 = 0, momentum: Int64 = 0) {
                time += 1.0 / 120
                view.scrollWheel(with: wheel(dy: dy, phase: phase, momentum: momentum, at: time), at: CGPoint(x: 100, y: 100))
            }
            func check(_ offset: CGFloat, shift: CGFloat, line: UInt = #line) throws {
                view.updateNow()
                XCTAssertTrue(view.isLive, line: line)
                XCTAssertEqual(try marker(110), row, line: line)
                XCTAssertEqual((view.pageScroll?.scrollOffset.y ?? .nan), offset + shift, line: line)
                XCTAssertEqual(row.convert(CGPoint.zero, to: root).y, 1200 - offset, line: line)
                if !mixed {
                    XCTAssertTrue(view.session.lazyForEaches.isEmpty, line: line); XCTAssertEqual(art.convert(CGPoint.zero, to: root).y, 1200 - offset, line: line)
                }
            }
            func publish(_ update: () -> Void) throws {
                let before = Set(pieces(content))
                update()
                view.updateNow()
                pins.updateNow()
                let after = Set(pieces(content))
                XCTAssertEqual(before.subtracting(after).count, 0); XCTAssertEqual(after.subtracting(before).count, 0)
                XCTAssertEqual(try pin("date"), date); XCTAssertEqual(try pin("photo"), photo); XCTAssertEqual(date.frame.minY, 8)
                XCTAssertEqual(photo.frame.minY, 202)
            }
            for i in 1...7 {
                send(dy, phase: i == 1 ? 1 : 2)
                view.frameClock.advanceManual(to: time)
                XCTAssertTrue(view.fingersRest)
                let y = start - CGFloat(dy) * CGFloat(i)
                if i == 2 {
                    if mixed { _ = view.readElements() }
                    try publish {
                        let ops = (0..<40).map { LoomListOp.insert(at: $0, record: .int((44 << 32) + 40 + $0)) }
                        XCTAssertTrue(view.runtime.applyListOps("rows", ops))
                    }
                }
                if i == 4 {
                    view.setScrollPosition(.init(key: .int(110), offset: 1200 - y), updateImmediately: false)
                    try publish { view.set("rows", .list((40..<128).map(record))) }
                    view.setScrollPosition(nil)
                }
                if i == 6 { try publish { view.set("rows", .list((40..<168).map(record))) } }
                try check(y, shift: i < 2 ? 0 : i < 4 ? 1760 : 1600)
                XCTAssertEqual(last, (view.pageScroll?.scrollOffset.y ?? .nan)); XCTAssertEqual(view.value(of: "seen")?.asDouble, Double((view.pageScroll?.scrollOffset.y ?? .nan)))
            }
            send(0, phase: 4)
            let reference = try shown(openPage(Self.fixture("rust-history-batch"), width: size.width, height: size.height, state: ["rows": .list((40..<168).map(record))], trust: .app))
            let other = try XCTUnwrap(reference.firstScroll())
            reference.scroll(other, toOffset: start + 1600)
            for step in 1...8 {
                let stamp = time - Double(8 - step) / 120
                reference.scrollWheel(with: wheel(dy: step == 8 ? 0 : dy, phase: step == 8 ? 4 : step == 1 ? 1 : 2, at: stamp), at: CGPoint(x: 100, y: 100))
                _ = reference.display.advance(to: epoch + stamp)
            }
            for i in 0..<6 {
                send(dy, momentum: i == 0 ? 1 : 2)
                view.frameClock.advanceManual(to: time)
                XCTAssertEqual(view.shownScroll(in: scroll.style.id)?.glides, true)
                if i == 2 { try publish { view.set("rows", .list((0..<128).map(record))) } }
                reference.scrollWheel(with: wheel(dy: dy, momentum: i == 0 ? 1 : 2, at: time), at: CGPoint(x: 100, y: 100))
                _ = reference.display.advance(to: epoch + time)
                try check((reference.pageScroll?.scrollOffset.y ?? .nan) - 1600, shift: i < 2 ? 1600 : 3200)
            }
            send(0, momentum: 3)
            view.stopScroll(in: scroll.style.id)
            view.set("rows", .list((80..<140).map(record)))
            view.updateNow()
            view.scroll(scroll, toOffset: 0)
            send(24, phase: 1)
            view.updateNow()
            let top = try marker(80)
            view.set("rows", .list((40..<128).map(record)))
            view.updateNow()
            XCTAssertEqual((view.pageScroll?.scrollOffset.y ?? .nan), 1576); XCTAssertEqual(top.convert(CGPoint.zero, to: root).y, 24)
            XCTAssertEqual(try XCTUnwrap(view.visibleRows().first).rect.minY, 24)
        }
    }

    func testHistoryBatchInChatList() throws {
        func record(_ key: Int) -> Value { .record(["id": .string("r\(key)"), "k": .int(key), "h": .int(38 + key % 5)]) }
        func snapshot(_ rest: Range<Int>) -> Value {
            .record(["head": .list([record(200)]), "pinned": .list([record(201)]), "rest": .list(rest.map(record))])
        }
        for mixed in [false, true] {
            let view = try shown(openPage(Self.fixture("rust-chat-list-batch"), width: 240, height: 240, state: ["rows": snapshot(40..<100)], trust: .app))
            view.window?.orderFrontRegardless()
            let scroll = try XCTUnwrap(view.firstScroll()), content = view.renderer.root
            view.scroll(scroll, toOffset: 1180)
            if mixed { _ = view.readElements() }
            let row = try XCTUnwrap(pieces(content).first { $0.bounds.width == 120 && $0.backgroundColor != nil })
            func top() -> CGFloat { row.convert(CGPoint.zero, to: view.layer).y }
            let start = top()
            var reports: [CGFloat] = []
            view.followPageScroll { reports.append($0.scrollOffset.y) }
            for frame in 1...6 {
                view.scrollWheel(with: wheel(dy: 7, phase: frame == 1 ? 1 : 2), at: CGPoint(x: 100, y: 120))
                view.updateNow()
                let before = Set(pieces(content))
                reports.removeAll()
                if frame == 2 { XCTAssertTrue(view.runtime.applyListOps(slot: try XCTUnwrap(view.session.document.slot(named: "rows")), field: "rest", (0..<40).map { .insert(at: $0, record: record($0)) })) }
                if frame == 4 { view.set("rows", snapshot(0..<140)) }
                view.updateNow()
                if frame == 2 { XCTAssertEqual(reports, [(view.pageScroll?.scrollOffset.y ?? .nan)]) }
                XCTAssertEqual(view.value(of: "seen")?.asDouble, Double((view.pageScroll?.scrollOffset.y ?? .nan))); XCTAssertEqual(top(), start + CGFloat(frame * 7))
                if frame == 2 || frame == 4 { XCTAssertEqual(before, Set(pieces(content))) }
            }
            view.scrollWheel(with: wheel(phase: 4), at: CGPoint(x: 100, y: 120))
        }
    }

    func testABottomSpacerSlidesTheDrawnRowsWithoutWakingSwift() throws {
        let view = try shown(openPage(Self.fixture("rust-bottom-spacer"), width: 300, height: 400, trust: .app))
        view.window?.orderFrontRegardless()
        let motion = LoomRowMotion(policy: .init(document: view.runtime.document))
        let pins = openPage(document: try LoomCompiler.compile(Self.fixture("rust-spacer-pins")), frame: view.bounds, trust: .app, rendersInitially: false)
        view.addSubview(pins); pins.updateNow(); pins.pinRows(to: view)
        let photo = try XCTUnwrap(pins.attachmentLayers(id: "p3").first)
        let header = try XCTUnwrap(pins.attachmentLayers(id: "title").first)
        LoomLayerTransaction.begin(animated: false)
        defer { LoomLayerTransaction.commit() }
        pins.holdRowPins()
        motion.begin(view: view, rows: { [:] })
        view.setScrollPosition(.init(key: .int(35), offset: 30), updateImmediately: false)
        XCTAssertTrue(view.runtime.applyListOps("rows", [.update(key: .int(40), record: LoomTableRow.spacer(height: 120, key: 40), at: 40)]))
        view.updateNow()
        view.setScrollPosition(nil)
        motion.end(.init(slides: true), view: view, rows: { [:] })
        pins.releaseRowPins(motion.policy)
        view.notePinnedRowsRendered()
        let last = pieces(view.content).filter { $0.animation(forKey: LoomRowMotion.positionKey) != nil }.max { $0.frame.maxY < $1.frame.maxY }
        let slide = last?.animation(forKey: LoomRowMotion.positionKey) as? CABasicAnimation
        XCTAssertEqual((slide?.fromValue as? NSValue)?.pointValue.y, 70); XCTAssertTrue(view.session.lazyForEaches.isEmpty)
        XCTAssertEqual(LoomLayerPresentation.geometry(of: photo).position.y - photo.position.y, 70, accuracy: 0.25)
        XCTAssertTrue(pins.attachmentLayers(id: "title").first === header)
        XCTAssertEqual(try XCTUnwrap(LoomLayerPresentation.frame(of: header, in: XCTUnwrap(pins.layer))).minY, 30, accuracy: 0.25)
        motion.begin(view: view, removing: [38], rows: { [:] })
        XCTAssertTrue(view.runtime.applyListOps("rows", [.remove(key: .int(38), at: 38)]))
        view.updateNow()
        motion.end(.init(slides: true, fadeOut: [38]), view: view, rows: { [:] })
        let remaining = try XCTUnwrap(view.attachmentLayers(id: "r39").first)
        XCTAssertEqual(try XCTUnwrap(LoomLayerPresentation.frame(of: remaining, in: XCTUnwrap(view.layer))).minY, 300, accuracy: 0.25)
        XCTAssertTrue(view.session.lazyForEaches.isEmpty)
    }

    func testSnapshotOfOffsetContentBelowTheFirstRow() throws {
        let view = try shown(openPage("VStack(spacing: 0) { Spacer().frame(height: 200)\nRect().background(\"#ff0000\").frame(width: 90, height: 30).offset(x: 45, y: 4).id(\"piece\") }", width: 300, height: 240, trust: .app))
        view.window?.orderFrontRegardless()
        let layer = try XCTUnwrap(view.attachmentLayers(id: "piece").first)
        let pixels = NSBitmapImageRep(cgImage: try XCTUnwrap(LoomLayerSnapshot.image(of: layer)))
        XCTAssertEqual(pixels.colorAt(x: pixels.pixelsWide / 2, y: pixels.pixelsHigh / 2)?.alphaComponent, 1)
    }

    func testPinnedOverlayUsesRustRowGeometryWithoutRealizingTheList() throws {
        let size = CGSize(width: 200, height: 160)
        let list = try shown(openPage("state rows = range(200)\nScrollView { List(spacing: 0) { for i in rows key i { Rect().frame(height: 30 + i % 3) }.rowHeight(30 + i % 3) } }", width: size.width, height: size.height, trust: .app))
        list.window?.orderFrontRegardless()
        let pins = try shown(openPage(Self.fixture("rust-page-row-pins"), width: size.width, height: size.height, trust: .app))
        pins.pinRows(to: list)
        let scroll = try XCTUnwrap(list.firstScroll())
        list.scroll(scroll, toOffset: 320)
        let date = try XCTUnwrap(pins.element(id: "d1"))
        XCTAssertEqual(try XCTUnwrap(pins.attachmentLayers(id: date.style.id).first).frame.minY, 8); XCTAssertTrue(list.session.lazyForEaches.isEmpty)
    }

    func testScrollMovesOnlyTheListAndTheParentOfRestingPins() throws {
        let rows = try LoomCompiler.compile("ScrollView { List(spacing: 0) { for i in range(40) key i { Rect().background(.accent).frame(height: 50) }.rowHeight(50) } }")
        let list = openPage(document: rows, frame: CGRect(x: 0, y: 0, width: 360, height: 360), trust: .app, rendersInitially: false), images = FakeImageSource()
        shown(list).window?.orderFrontRegardless()
        let pins = openPage(document: try LoomCompiler.compile(Self.fixture("row-pin-redraw")), frame: list.bounds, images: images, trust: .app, rendersInitially: false)
        list.addSubview(pins); pins.updateNow(); pins.pinRows(to: list)
        let scroll = try XCTUnwrap(list.firstScroll()), root = try XCTUnwrap(list.layer)
        list.scroll(scroll, toOffset: 80)
        let photo = try XCTUnwrap(pins.attachmentLayers(id: "p0").first)
        let layers = pieces(root), redraws = RedrawCounter(root)
        let photoParent = try XCTUnwrap(photo.superlayer)
        for y in 81...140 {
            let before = layers.map { ($0.transform, $0.sublayerTransform, $0.bounds, $0.position) }
            list.scroll(try XCTUnwrap(list.firstScroll()), toOffset: CGFloat(y))
            redraws.sample(root)
            let changed = Set(zip(layers, before).compactMap { layer, state in
                CATransform3DEqualToTransform(layer.transform, state.0) && CATransform3DEqualToTransform(layer.sublayerTransform, state.1) && layer.bounds == state.2 && layer.position == state.3 ? nil : layer
            })
            XCTAssertEqual(photo.convert(photo.bounds, to: root), CGRect(x: 12, y: 210 - y, width: 36, height: 36))
            XCTAssertEqual(changed.count, 2); XCTAssertTrue(changed.contains(photoParent)); XCTAssertFalse(changed.contains(photo))
            XCTAssertEqual(pieces(root), layers); XCTAssertEqual(redraws.count, 0)
        }
        var opened: [Value] = []
        pins.onEmit = { name, args in if name == "openAuthor" { opened += args } }
        for i in 0...1 {
            let layer = try XCTUnwrap(pins.attachmentLayers(id: "p\(i)").first)
            let frame = layer.convert(layer.bounds, to: pins.layer)
            click(pins, CGPoint(x: frame.midX, y: frame.midY))
        }
        XCTAssertEqual(opened, [.int(0), .int(1)])
    }

    func testPinnedMediaLayerFling() throws {
        let size = CGSize(width: 200, height: 300)
        let list = try shown(openPage(##"ScrollView { List(spacing: 0) { for i in range(30) key i { Rect().fill("#202020").frame(height: 50).fillWidth().id("r\(i)") }.rowHeight(50) } }.fillWidth().fillHeight()"##, width: size.width, height: size.height, trust: .app))
        list.window?.orderFrontRegardless()
        let movies = (0..<6).map { LoomHostedArtwork(SimpleLayer(), visibleAncestor: "pin:\($0)") }
        let editor = EmptyControl()
        let pins = openPage(document: try LoomCompiler.compile(Self.fixture("media-layer-pinned")), frame: CGRect(origin: .zero, size: size), media: { e, _ in
            e.image == "composer:field" ? editor : nil
        }, layers: { e in
            e.image.hasPrefix("layer:movie:") ? Int(e.image.suffix(1)).map { movies[$0] } : nil
        }, trust: .app, rendersInitially: false)
        pins.backgroundToken = "clear"
        list.addSubview(pins); pins.updateNow(); pins.pinRows(to: list)
        let scroll = try XCTUnwrap(list.firstScroll())
        let root = try XCTUnwrap(list.layer)
        func y(_ layer: CALayer) -> CGFloat { layer.convert(CGPoint.zero, to: root).y }
        settle()
        var clock = try startGlide(list, dy: -2600 / 120.0)
        XCTAssertEqual(list.shownScroll(in: scroll.style.id)?.glides, true)
        defer { list.stopScroll(in: scroll.style.id) }
        for frame in 1...60 {
            clock += 1.0 / 120
            _ = list.display.advance(to: clock)
            XCTAssertEqual(list.shownScroll(in: scroll.style.id)?.glides, true)
            if frame == 10 || frame == 30 { for movie in movies { movie.layer.backgroundColor = frame == 10 ? NSColor.red.cgColor : nil } }
            if frame == 40 { pins.publish("video", .bool(false)); pins.updateNow() }
            let pixels = try coreAnimationImage(of: XCTUnwrap(list.layer))

            guard pins.slots.elements.map(\.style.image) == ["composer:field"] else { return XCTFail("Layer-backed movies were placed as native controls") }
            pins.refreshInlinePlayback()
            let index = Int(try XCTUnwrap(list.shownScroll(in: scroll.style.id)).offset / 50) + 1
            let bubbles = pieces(list.content).filter { $0.backgroundColor != nil && $0.bounds.height == 50 }
            let bubble = try XCTUnwrap(bubbles.first { abs(y($0) - CGFloat(index * 50) + (list.shownScroll(in: scroll.style.id)?.offset ?? .nan)) < 1 }, "rows \(bubbles.map(y))")
            let pictures = pieces(pins.content).filter { $0.backgroundColor?.components == [0, 1, 0, 1] }.sorted { y($0) < y($1) }
            guard pictures.count == movies.count else { return XCTFail("Expected six still pictures, got \(pictures.count)") }
            for (i, picture) in pictures.enumerated() {
                let video = movies[i].layer
                XCTAssertEqual(video.isDescendant(of: root), frame < 40)
                if frame >= 40 { XCTAssertFalse(movies[i].isPlayable) }
                let clip = try XCTUnwrap(sequence(first: picture, next: \.superlayer).first { $0.masksToBounds && $0.cornerRadius == 18 })
                for presented in list.layer?.presentation() == nil ? [false] : [false, true] {
                    func origin(_ layer: CALayer) throws -> CGPoint {
                        let shown = try XCTUnwrap(presented ? layer.presentation() : layer, "frame \(frame), run \(i), \(layer)")
                        return shown.convert(.zero as CGPoint, to: presented ? list.layer?.presentation() : list.layer)
                    }
                    let mask = try XCTUnwrap(presented ? clip.presentation() : clip)
                    let image = try XCTUnwrap(presented ? picture.presentation() : picture)
                    XCTAssertTrue(mask.masksToBounds && mask.cornerRadius == 18 && mask.bounds.size == CGSize(width: 36, height: 36))
                    XCTAssertTrue(!image.isHidden && image.opacity > 0 && (image.backgroundColor?.alpha ?? 0) > 0)
                    let offset = CGFloat(index * 50) - (try origin(bubble)).y
                    let top = max(CGFloat(i * 250) - offset, min(CGFloat(i * 250 + 210) - offset, size.height - 8 - 36))
                    XCTAssertEqual(try origin(picture).y, top, "frame \(frame), run \(i)")
                    if !presented && top >= 0 && top + 36 <= size.height {
                        let center = try XCTUnwrap(pixels.colorAt(x: 18, y: Int(top + 18))?.usingColorSpace(.sRGB))
                        let corner = try XCTUnwrap(pixels.colorAt(x: 2, y: Int(top + 2))?.usingColorSpace(.sRGB))
                        let red = center.redComponent - center.greenComponent
                        XCTAssertGreaterThan((10..<30).contains(frame) ? red : -red, 0.8, "frame \(frame), center \(center)")
                        XCTAssertLessThan(abs(corner.redComponent - corner.greenComponent), 0.1, "frame \(frame), corner \(corner)")
                    }
                    if frame < 40 {
                        if !presented { XCTAssertEqual(movies[i].isPlayable, top < size.height && top > -36) }
                        XCTAssertTrue(video.isDescendant(of: clip)); XCTAssertEqual(try origin(video), try origin(picture))
                    }
                }
            }
        }
    }

    func testDeferredPinOverlayFollowsTheSourceAndChangesItsPin() throws {
        let size = CGSize(width: 200, height: 160)
        let list = try shown(openPage("state rows = range(200)\nScrollView { List(spacing: 0) { for i in rows key i { Rect().frame(height: 40) }.rowHeight(40) } }", width: size.width, height: size.height, trust: .app))
        list.window?.orderFrontRegardless()
        let pins = try shown(openPage(Self.fixture("rust-page-row-pins"), width: size.width, height: size.height, trust: .app))
        pins.pinRows(to: list)
        let scroll = try XCTUnwrap(list.firstScroll())
        list.scroll(scroll, toOffset: 440, animated: false)
        list.updateNow()
        XCTAssertEqual(try XCTUnwrap(pins.pageRect(id: "d1", skipHidden: false, layoutOnly: true)).minY, 8)

        let bytes = try LoomUITests.picture(of: XCTUnwrap(pins.layer), pins.bounds, scale: 1, bytesPerRow: Int(size.width) * 4)
        let pixel = (10 * 200 + 100) * 4
        XCTAssertEqual(Array(bytes[pixel..<pixel + 4]), [170, 170, 255, 255])
    }

    func testOffscreenRowEntersInPlaceOnTheLiveRustList() throws {
        let source = "state rows = []\nScrollView { List(spacing: 0) { for row in rows key row { Rect().frame(height: 20).fillWidth().background(.accent).id(\"row\" + str(row)) }.rowHeight(20) } }"
        let view = try shown(openPage(source, width: 100, height: 100, state: ["rows": .list((0..<200).map(Value.int))], trust: .app))
        view.window?.orderFrontRegardless()
        view.structuralAnimation = 0.4
        view.updateNow()
        XCTAssertTrue(view.runtime.applyListOps("rows", [.move(key: .int(40), to: 1)]))

        view.updateNow()
        XCTAssertEqual(view.pageRect(id: "row40", skipHidden: false, layoutOnly: true)?.minY, 20)
        func enters(_ parent: CALayer) -> Bool {
            guard !parent.isHidden, parent.opacity > 0 else { return false }
            let fades = (parent.animationKeys() ?? []).compactMap { parent.animation(forKey: $0) as? CABasicAnimation }
            if fades.contains(where: { $0.keyPath == "opacity" && $0.fromValue as? NSNumber == 0 && $0.duration == 0.4 }) { return true }
            return (parent.sublayers ?? []).contains(where: enters)
        }
        XCTAssertTrue(enters(try XCTUnwrap(view.layer))); XCTAssertTrue(view.session.lazyForEaches.isEmpty)
    }

    func testANewRowDoesNotStartWhereTheRowWhoseLayersItTookWas() throws {
        let parts = "Rect().background(.accent).frame(width: 20, height: 10); Circle().fill(.accent).frame(width: 10, height: 10); Rect().background(.accent).frame(width: 30, height: 10)"
        let source = "state rows = []\nScrollView(anchor: .bottom) { List(spacing: 0) { for r in rows key r { VStack(spacing: 0) { \(parts) }.frame(height: 40).id(\"r\" + str(r)) }.rowHeight(40) } }"
        let view = try shown(openPage(source, width: 100, height: 160, state: ["rows": .list((0..<4).map(Value.int))], trust: .app))
        view.window?.orderFrontRegardless()
        view.updateNow()
        let root = try XCTUnwrap(view.layer), motion = LoomRowMotion(policy: .init(document: try LoomCompiler.compile(Self.fixture("rust-bottom-spacer"))))
        let removed = Set(view.attachmentLayers(id: "r0"))
        motion.begin(view: view, removing: [0]) { [0: view.element(id: "r0")].compactMapValues { $0 } }
        XCTAssertTrue(view.runtime.applyListOps("rows", [.remove(key: .int(0), at: 0), .insert(at: 2, record: .int(100))]))
        view.updateNow()
        motion.end(.init(slides: true, fadeOut: [0]), view: view, rows: { [:] })
        let added = view.attachmentLayers(id: "r100"), kept = view.attachmentLayers(id: "r1")
        XCTAssertFalse(removed.isDisjoint(with: added)); XCTAssertFalse(kept.isEmpty)
        for layer in added { XCTAssertNil(layer.animation(forKey: LoomRowMotion.positionKey), "\(layer.frame)") }
        for layer in kept { XCTAssertEqual(try XCTUnwrap(LoomLayerPresentation.frame(of: layer, in: root)).minY, layer.convert(layer.bounds, to: root).minY + 40, accuracy: 0.25) }
        let places = added.map { $0.convert($0.bounds, to: root).minY }
        motion.begin(view: view, removing: [19], rows: { [:] })
        XCTAssertTrue(view.runtime.applyListOps("rows", [.insert(at: 4, record: .int(101))])); view.updateNow()
        motion.end(.init(slides: true), view: view, rows: { [:] })
        XCTAssertEqual(view.attachmentLayers(id: "r100"), added)
        for (layer, place) in zip(added, places) {
            XCTAssertEqual(layer.convert(layer.bounds, to: root).minY, place - 40, accuracy: 0.25)
            XCTAssertEqual(try XCTUnwrap(LoomLayerPresentation.frame(of: layer, in: root)).minY, place, accuracy: 0.25)
        }
    }

    func testANewLastRowStartsBelowTheKeptRowsWhenARowAboveThemLeaves() throws {
        let source = "state rows = []\nScrollView(anchor: .bottom) { List(spacing: 0) { for r in rows key r { Rect().background(.accent).frame(width: 20, height: 40).id(\"r\" + str(r)) }.rowHeight(40) } }"
        let view = try shown(openPage(source, width: 100, height: 160, state: ["rows": .list((0..<4).map(Value.int))], trust: .app))
        view.window?.orderFrontRegardless()
        view.updateNow()
        let root = try XCTUnwrap(view.layer), motion = LoomRowMotion(policy: .init(document: try LoomCompiler.compile(Self.fixture("rust-bottom-spacer"))))
        func position(_ row: String) throws -> CGFloat { try XCTUnwrap(LoomLayerPresentation.frame(of: try XCTUnwrap(view.attachmentLayers(id: row).first), in: root)).minY }
        let last = try position("r3")
        motion.begin(view: view, removing: [0]) { [0: view.element(id: "r0")].compactMapValues { $0 } }
        XCTAssertTrue(view.runtime.applyListOps("rows", [.remove(key: .int(0), at: 0), .insert(at: 3, record: .int(100))]))
        view.updateNow()
        motion.end(.init(slides: true, fadeOut: [0]), view: view, rows: { [:] })
        XCTAssertEqual(try position("r3"), last, accuracy: 0.25)
        XCTAssertEqual(try position("r100"), last + 40, accuracy: 0.25)
    }

    func testRustListRetiresAtTheOldPositionAndKeepsItsBackdropOnEntry() throws {
        let source = "state rows = [\"rest\": []]\nScrollView { List(spacing: 0) { for r in rows.rest key r { Rect().background(.accent).frame(height: 20).fillWidth().id(\"r\" + str(r)) }.rowHeight(20) } }"
        let view = try shown(openPage(source, width: 100, height: 100, state: ["rows": .record(["rest": .list((0..<200).map(Value.int))])], trust: .app))
        view.window?.orderFrontRegardless()
        view.structuralAnimation = 0.4; view.listMoveBackdrop = "card"
        let root = try XCTUnwrap(view.layer)
        let rows = try XCTUnwrap(view.session.document.slot(named: "rows"))
        XCTAssertTrue(view.runtime.applyListOps(slot: rows, field: "rest", [.move(key: .int(1), to: 40)]))
        view.updateNow()
        XCTAssertEqual(try XCTUnwrap(view.pageRect(id: "r2", skipHidden: false, layoutOnly: true)).minY, 20)
        let ghost = try XCTUnwrap(pieces(root).first { $0.animation(forKey: "retire")?.duration == 0.4 && $0.opacity == 0 })
        let copy = try XCTUnwrap(ghost.sublayers?.first)
        XCTAssertEqual(copy.convert(copy.bounds, to: root).minY, 20, accuracy: 0.5); XCTAssertTrue(view.runtime.applyListOps(slot: rows, field: "rest", [.move(key: .int(40), to: 1)]))
        view.updateNow()
        XCTAssertEqual(try XCTUnwrap(view.pageRect(id: "r40", skipHidden: false, layoutOnly: true)).minY, 20)
        XCTAssertNotNil(pieces(root).first { layer in
            guard layer.animation(forKey: "loom.listMove.raise")?.duration == 0.4 else { return false }
            return (layer.sublayers ?? []).contains { $0.backgroundColor != nil && $0.animation(forKey: "retire")?.duration == 0.4 }
        })
    }

    func testBorrowedRowUsesTheListPublishedToTheLivePage() throws {
        let view = try shown(openPage(Self.fixture("rust-borrowed-list"), width: 180, height: 120, trust: .app))
        view.window?.orderFrontRegardless()
        for first in [5, 2] {
            view.publish("rows", .list((first..<50).map(Value.int)))
            view.updateNow()
            view.scroll(try XCTUnwrap(view.firstScroll()), toOffset: CGFloat(first * 40))
            let start = try XCTUnwrap(view.renderedRows().first { $0.rect.minY == 0 })
            let key = try XCTUnwrap(start.key.asInt)
            XCTAssertEqual(key, first + start.index)
            XCTAssertEqual(view.renderedRow(at: CGPoint(x: start.rect.midX, y: start.rect.midY))?.key, start.key)
            XCTAssertEqual(view.visibleRows().first?.key, start.key)
            XCTAssertEqual(view.rowPart(key: start.key, id: "m\(key)")?.frame, start.rect)
            let item = try XCTUnwrap(view.element(id: "m\(key)"))
            XCTAssertEqual(view.rect(of: item), start.rect)
                XCTAssertTrue(view.session.lazyForEaches.isEmpty)
        }
    }

    private final class FixtureList: LoomListHost {
        let root: any LoomPageView, rowScope: String?
        init(_ root: LoomMacPageView, _ scope: String? = nil) { (self.root, rowScope) = (root, scope) }
        func rowLocation(key: Int) -> (index: Int, count: Int, id: String)? { (key, 60, "m\(key)") }
    }

    func testBorrowedMotionUsesTheSelectedList() throws {
        let view = try shown(openPage(Self.fixture("row-owners"), width: 200, height: 90, state: ["rows": .list((0..<60).map(Value.int))], trust: .app))
        view.window?.orderFrontRegardless()
        let list = FixtureList(view, "right"), scroll = try XCTUnwrap(view.scrollElement(id: "right"))
        let row = try XCTUnwrap(list.realizedRowElement(key: 1, forMotion: true))
        XCTAssertEqual(view.rect(of: row).minX, 100)
        XCTAssertEqual(list.realizedRowFrames(key: 1).first?.1, view.rect(of: try XCTUnwrap(list.realizedRowPart(key: 1, id: "part"))))
        XCTAssertTrue(row.children.isEmpty && row.locals.isEmpty && view.session.handle != nil)
        view.scroll(scroll, toOffset: 900)
        XCTAssertTrue(view.layers(of: row)?.drawn.isEmpty != false)
        XCTAssertNil(list.realizedRowElement(key: 1, forMotion: true))
        XCTAssertTrue(view.session.lazyForEaches.isEmpty)
    }

    func testBorrowedControlsWithRepeatedIDsPressOnlyTheirOwnLayers() throws {
        let view = try shown(openPage(Self.fixture("rust-repeated-press"), width: 180, height: 120, trust: .app))
        view.window?.orderFrontRegardless()
        let list = FixtureList(view)
        view.scroll(try XCTUnwrap(view.firstScroll()), toOffset: 400)
        let row = try XCTUnwrap(list.realizedRowElement(key: 11))
        let parts = try [10, 11].map { i in try XCTUnwrap(list.realizedRowPart(key: i) { $0.style.id == "action" }) }
        XCTAssertNotEqual(view.rect(of: parts[0]), view.rect(of: parts[1]))
        XCTAssertEqual(view.rect(of: parts[1]), parts[1].frame)
        func first(_ element: Element) throws -> CALayer { try XCTUnwrap(view.layers(of: element)?.drawn.first) }
        let other = try first(parts[0]), button = try first(parts[1])
        XCTAssertTrue(try first(row) === button)
        let motion = try XCTUnwrap(list.realizedRows([AnyHashable(11)], id: \.self, key: { $0.base as? Int })[11])
        XCTAssertTrue(motion.children.isEmpty && motion.locals.isEmpty)
        XCTAssertEqual(view.rect(of: motion), view.rect(of: row))
        XCTAssertTrue(view.layers(of: motion)?.drawn.first === button)
        XCTAssertFalse(other === button)
        let point = CGPoint(x: parts[1].frame.midX, y: parts[1].frame.midY)
        send(.leftMouseDown, to: view, point, at: CACurrentMediaTime())
        let now = Date().timeIntervalSince1970
        view.updateNow()
        _ = view.display.advance(to: now + 0.4)
        XCTAssertTrue(CATransform3DIsIdentity(try XCTUnwrap(other.superlayer).transform))
        XCTAssertEqual(try XCTUnwrap(button.superlayer).transform.m11, 0.9, accuracy: 0.0001)
        XCTAssertEqual(try XCTUnwrap(button.superlayer).transform.m22, try XCTUnwrap(button.superlayer).transform.m11)
        send(.leftMouseUp, to: view, point, at: CACurrentMediaTime())
        view.updateNow()
        _ = view.display.advance(to: now + 0.8)
        XCTAssertTrue(CATransform3DIsIdentity(try XCTUnwrap(other.superlayer).transform))
        XCTAssertTrue(CATransform3DIsIdentity(try XCTUnwrap(button.superlayer).transform))
    }

    func testAFlightIsMirroredWhileTheSwiftLayoutStillSleeps() throws {
        let view = try shown(openPage("Rect().frame(width: 40, height: 20).keyframes(opacity: [1, 0], duration: 0.3).id(\"flight\")", width: 100, height: 60, trust: .app))
        view.window?.orderFrontRegardless()
        XCTAssertTrue(view.isLive)
        let layer = CALayer()
        XCTAssertTrue(view.playKeyframes(of: "flight", onto: layer))
        let track = try XCTUnwrap(layer.animation(forKey: "loom.mirror.opacity") as? CAKeyframeAnimation)
        XCTAssertEqual(track.values?.compactMap { ($0 as? NSNumber)?.doubleValue }, [1, 0])
        XCTAssertEqual(track.duration, 0.3, accuracy: 0.000_001)
        XCTAssertNotNil(view.element(id: "flight"))
    }

    func testCancelEntranceStopsTheFadeOnRustLayers() throws {
        let view = try shown(openPage(#"Text("message").id("row")"#, width: 160, height: 40, trust: .app))
        view.window?.orderFrontRegardless()
        let row = try XCTUnwrap(view.element(id: "row")), layer = try XCTUnwrap(view.attachmentLayers(id: "row").first)
        let motion = LoomRowMotion(policy: .init(document: try LoomCompiler.compile("state entryDirectives = map(range(128), bits => 4)\nSpacer()")))
        motion.begin(view: view, rows: { [:] })
        motion.end(LoomRowMotionPlan(fadeIn: [1]), view: view, rows: { [1: row] })
        XCTAssertNotNil(layer.animation(forKey: LoomRowMotion.fadeKey))
        motion.begin(view: view, rows: { [1: row] })
        motion.end(.init(), view: view, rows: { [1: row] })
        XCTAssertNil(layer.animation(forKey: LoomRowMotion.fadeKey))
    }

    func testPinnedPicturesStandAtTheirRowsOnTheRustPage() throws {
        let size = CGSize(width: 200, height: 300)
        let list = try shown(openPage("state rows = range(40)\nScrollView { List(spacing: 0) { for row in rows key row { Rect().fill(\"#808080\").frame(height: 50).fillWidth().id(\"r\\(row)\") }.rowHeight(50) } }.fillWidth().fillHeight()", width: size.width, height: size.height, trust: .app))
        list.window?.orderFrontRegardless()
        let pins = openPage(document: try LoomCompiler.compile(Self.fixture("rust-page-row-pins")), theme: .light, initialState: [:], frame: CGRect(origin: .zero, size: size), trust: .app, rendersInitially: false)
        list.addSubview(pins); pins.updateNow()
        pins.pinRows(to: list)
        list.window?.orderFrontRegardless()
        let scroll = try XCTUnwrap(list.firstScroll())
        let dates: [CGFloat] = [0, 500, 1000, 1500]
        func dateTop(_ start: CGFloat, _ offset: CGFloat) -> CGFloat {
            min(max(start, offset + 8), start + 480)
        }
        func topicTop(_ offset: CGFloat, _ height: CGFloat) -> CGFloat {
            let headers = dates.filter { $0 < offset + height && $0 + 500 > offset }.map { dateTop($0, offset) }
            var top = min(max(100, offset + 8), 1980)
            for _ in 0..<2 {
                guard let overlap = headers.filter({ $0 < top + 20 && $0 + 20 > top }).max() else { break }
                top = min(1980, overlap + 20)
            }
            return top - offset
        }
        func check(_ step: String, prepended: Int = 0, line: UInt = #line) throws {
            list.updateNow()
            CATransaction.flush()
            XCTAssertTrue(pins.isLive, step, line: line)
            let offset = try XCTUnwrap(list.shownScroll(in: scroll.style.id)).offset
            let index = Int(scroll.clampedScrollOffset(offset) / 50) + 1 - prepended
            let row = "r\(index)"
            XCTAssertTrue(list.isLive, step, line: line)
            XCTAssertNotNil(list.pageRect(id: row, skipHidden: true), step, line: line)
            let drawn = try XCTUnwrap(list.attachmentLayers(id: row).first, step)
            let top = CGFloat(index * 50), height = list.bounds.height
            let model = top - drawn.convert(CGPoint.zero, to: list.layer).y
            let shown = top - (try XCTUnwrap(drawn.presentation())).convert(CGPoint.zero, to: list.layer?.presentation()).y
            func pin(_ id: String, _ expected: (CGFloat) -> CGFloat) throws {
                let element = try XCTUnwrap(pins.element(id: id))
                let layer = try XCTUnwrap(pins.attachmentLayers(id: element.style.id).first, "\(step) \(id)", line: line)
                XCTAssertEqual(layer.convert(layer.bounds, to: list.layer).minY, expected(model), "\(step) \(id) model", line: line)
                XCTAssertEqual(try XCTUnwrap(layer.presentation()).convert(layer.bounds, to: list.layer?.presentation()).minY, expected(shown), "\(step) \(id) shown", line: line)
            }
            for (g, date) in dates.enumerated() {
                try pin("p\(g)") { max(date - $0, min(date + 466 - $0, height - 38)) }
                try pin("d\(g)") { dateTop(date, $0) - $0 }
            }
            try pin("topic") { topicTop($0, height) }
        }
        try check("open")
        for offset in [CGFloat(260), 730, 1400] {
            list.scroll(try XCTUnwrap(list.firstScroll()), toOffset: offset)
            try check("at \(offset)")
        }
        pins.publish("groups", .list([.int(0), .int(2), .int(1), .int(3)])); pins.updateNow()
        try check("changed")
        list.scroll(scroll, by: -500); try check("back")
        pins.holdRowPins()
        list.scroll(try XCTUnwrap(list.firstScroll()), toOffset: 180)
        pins.releaseRowPins(duration: 0.2)
        var clock = try startGlide(list, dy: -2600 / 120.0)
        XCTAssertEqual(list.shownScroll(in: scroll.style.id)?.glides, true)
        for frame in 1 ... 60 {
            clock += 1.0 / 120
            _ = list.display.advance(to: clock)
            XCTAssertEqual(list.shownScroll(in: scroll.style.id)?.glides, true)
            XCTAssertEqual(list.shownScroll(in: scroll.style.id)?.jumps, false)
            try check("fling \(frame)")
        }
        list.stopScroll(in: scroll.style.id)
        for y in [-24, 0, scroll.maxScrollOffset, scroll.maxScrollOffset + 24, scroll.maxScrollOffset] {
            list.scroll(try XCTUnwrap(list.firstScroll()), toOffset: scroll.clampedScrollOffset(y))
            if y != scroll.clampedScrollOffset(y) { list.scrollWheel(with: wheel(dy: y < 0 ? 24 : -24, phase: 1), at: CGPoint(x: 100, y: 120)) }
            try check("edge \(y)")
        }
        list.publish("rows", .list((0 ... 40).map(Value.int))); list.updateNow()
        try check("append")
        list.setFrameSize(CGSize(width: 240, height: 360)); list.updateNow()
        try check("resize")
        list.publish("rows", .list((-5 ... 40).map(Value.int))); list.updateNow()
        try check("earlier rows", prepended: 5)
        list.setFrameSize(CGSize(width: 240, height: 276)); list.updateNow()
        try check("growing composer", prepended: 5)
    }

}
