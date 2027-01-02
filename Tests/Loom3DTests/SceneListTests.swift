import AppKit
import CLoomMacDisplay
import Loom3D
import LoomCompiler
import LoomCore
import Metal
@_spi(LoomTools) @testable import LoomUI
import XCTest

final class SceneListTests: XCTestCase {
    private typealias Draw = @convention(block) (LoomSceneLayer, UnsafePointer<UInt64>, Int, UnsafePointer<UInt8>, Int, LoomSceneStore) -> Bool
    private typealias Call = @convention(c) (LoomSceneLayer, Selector, UnsafePointer<UInt64>, Int, UnsafePointer<UInt8>, Int, LoomSceneStore) -> Bool

    private final class ReadLayer: LoomSceneLayer {
        var pictures: [CAMetalDrawable] = []

        override func nextDrawable() -> CAMetalDrawable? {
            let next = super.nextDrawable()
            if let next { pictures.append(next) }
            return next
        }
    }

    private struct Frame {
        let layer: LoomSceneLayer, store: LoomSceneStore, view: LoomMacPageView
        var words: [UInt64], bytes: [UInt8]

        var isShown: Bool { autoreleasepool { layer.draw(words, count: words.count, bytes: bytes, length: bytes.count, store: store) } }

        func last(_ kind: UInt64) throws -> Int {
            let sizes = [0, 1, 2, 5, 1, 1, 1, 2, 2, 2, 2, 1, 1, 2, 2, 2]
            var place = 0, found: Int?
            while place < words.count {
                if words[place] & 0xff == kind { found = place }
                place += sizes[Int(words[place] & 0xff)]
            }
            return try XCTUnwrap(found, "no command \(kind)")
        }
    }

    private func frame(of source: String, painted: ((LoomMacPageView) -> Void)? = nil) throws -> Frame {
        Loom3D.install()
        let ready = try XCTUnwrap(class_getClassMethod(LoomSceneLayer.self, #selector(LoomSceneLayer.hasPipelines(_:text:length:display:))))
        let isReady = method_getImplementation(ready)
        var display: LoomMacDisplay?
        let never: @convention(block) (AnyObject, UInt64, UnsafePointer<UInt8>, Int, LoomMacDisplay?) -> Bool = { _, _, _, _, asking in
            display = asking
            return false
        }
        if painted != nil { method_setImplementation(ready, imp_implementationWithBlock(never)) }
        defer { method_setImplementation(ready, isReady) }
        let selector = #selector(LoomSceneLayer.draw(_:count:bytes:length:store:))
        let method = try XCTUnwrap(class_getInstanceMethod(LoomSceneLayer.self, selector))
        let original = method_getImplementation(method), call = unsafeBitCast(original, to: Call.self)
        let spark = CGContext(data: nil, width: 8, height: 8, bitsPerComponent: 8, bytesPerRow: 32, space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
        spark?.setFillColor(CGColor(srgbRed: 1, green: 160 / 255, blue: 40 / 255, alpha: 1))
        spark?.fill(CGRect(x: 0, y: 0, width: 8, height: 8))
        let picture = spark?.makeImage()
        var theme = LoomTheme.light
        theme.images = { $0 == "spark" ? picture : nil }
        let view = LoomMacPageView.chrome(try LoomCompiler.compile(source), context: .init(theme: theme, localize: { $0 }), frame: CGRect(x: 0, y: 0, width: 200, height: 160))
        var frame: Frame?, first = Date.distantFuture, last = Date.distantFuture
        let record: Draw = { layer, words, count, bytes, length, store in
            let isShown = call(layer, selector, words, count, bytes, length, store)
            if isShown, painted == nil || frame == nil {
                last = Date()
                first = min(first, last)
                frame = Frame(layer: layer, store: store, view: view, words: Array(UnsafeBufferPointer(start: words, count: count)), bytes: Array(UnsafeBufferPointer(start: bytes, count: length)))
            }
            return isShown
        }
        method_setImplementation(method, imp_implementationWithBlock(record))
        defer { method_setImplementation(method, original) }
        let window = NSWindow(contentRect: view.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = view
        window.orderFrontRegardless()
        addTeardownBlock { window.close() }
        if let painted {
            let end = Date(timeIntervalSinceNow: 1)
            while end.timeIntervalSinceNow > 0 {
                view.updateNow()
                RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.02))
            }
            painted(view)
            method_setImplementation(ready, isReady)
            display?.sceneChanged?()
        }
        let end = Date(timeIntervalSinceNow: 30)
        while last.timeIntervalSinceNow > -0.3, first.timeIntervalSinceNow > -2, end.timeIntervalSinceNow > 0 {
            view.updateNow()
            RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.02))
        }
        return try XCTUnwrap(frame, "the scene never came to the GPU")
    }

    private func pixels(of frame: Frame) throws -> (bytes: [UInt8], width: Int, height: Int) {
        var words = frame.words
        words[try frame.last(1)] |= 1 << 16
        let layer = ReadLayer()
        for _ in 0 ..< 2 {
            XCTAssertTrue(autoreleasepool { layer.draw(words, count: words.count, bytes: frame.bytes, length: frame.bytes.count, store: frame.store) })
        }
        let end = Date(timeIntervalSinceNow: 10)
        while !layer.takesFrame(), end.timeIntervalSinceNow > 0 { RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.01)) }
        let picture = try XCTUnwrap(layer.pictures.first).texture, row = (picture.width * 4 + 255) & ~255
        let device = picture.device
        let buffer = try XCTUnwrap(device.makeBuffer(length: row * picture.height, options: .storageModeShared))
        let commands = try XCTUnwrap(device.makeCommandQueue()?.makeCommandBuffer()), copy = try XCTUnwrap(commands.makeBlitCommandEncoder())
        copy.copy(from: picture, sourceSlice: 0, sourceLevel: 0, sourceOrigin: MTLOrigin(), sourceSize: MTLSize(width: picture.width, height: picture.height, depth: 1),
                  to: buffer, destinationOffset: 0, destinationBytesPerRow: row, destinationBytesPerImage: row * picture.height)
        copy.endEncoding()
        commands.commit()
        commands.waitUntilCompleted()
        let bytes = buffer.contents().assumingMemoryBound(to: UInt8.self)
        var result: [UInt8] = []
        for y in 0 ..< picture.height {
            for x in 0 ..< picture.width { result += [2, 1, 0].map { bytes[y * row + x * 4 + $0] } }
        }
        return (result, picture.width, picture.height)
    }

    func testTheGraphicsCardDrawsWhatTheProcessorPaints() throws {
        let folder = URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("../Fixtures/scene3d")
        let files = try FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: nil).sorted { $0.path < $1.path }
        XCTAssertEqual(files.count, 19)
        let maps = try Data(contentsOf: folder.appendingPathComponent("../models/maps.payload")), loader = Loom3D.modelLoader
        Loom3D.modelLoader = { name, done in done(name == "maps.glb" ? maps : nil) }
        defer { Loom3D.modelLoader = loader }
        for file in files {
            let name = file.lastPathComponent
            var painting: CGImage?
            let frame = try frame(of: String(contentsOf: file, encoding: .utf8)) { painting = $0.snapshotImage(scale: $0.window?.backingScaleFactor ?? 1) }
            let card = try pixels(of: frame)
            frame.view.removeFromSuperview()
            let image = try XCTUnwrap(painting, name)
            XCTAssertEqual([image.width, image.height], [card.width, card.height], name)
            let data = try XCTUnwrap(image.dataProvider?.data) as Data
            var sum = 0, far = 0, painted = 0
            for pixel in 0 ..< card.width * card.height {
                let place = pixel / card.width * image.bytesPerRow + pixel % card.width * 4
                let most = (0 ..< 3).map { (channel: Int) -> Int in abs(Int(card.bytes[pixel * 3 + channel]) - Int(data[place + channel])) }.max() ?? 0
                sum += most
                far += most > 48 ? 1 : 0
                painted += card.bytes[pixel * 3 ..< pixel * 3 + 3] == card.bytes[0 ..< 3] ? 0 : 1
            }
            let count = Double(card.width * card.height)
            let mean = Double(sum) / count, share = Double(far) / count
            print("\(name): mean difference \(mean), far pixels \(share)")
            XCTAssertGreaterThan(Double(painted) / count, 0.05, name)
            XCTAssertLessThan(mean, 4, name)
            XCTAssertLessThan(share, 0.04, name)
        }
    }

    func testAHiddenSceneGivesItsDrawablesAndItsShadowMapBackAfterTheDelay() throws {
        let frame = try frame(of: "Scene3D(shadows: true) { Mesh(.box).position([0, 1, 0]); Mesh(.plane).size([9, 1, 9]) }.frame(width: 200, height: 160)")
        var words = frame.words
        words[try frame.last(1)] |= 5 << 24
        let delay = LoomSceneLayer.coveredDelay, layer = ReadLayer(), start = Date()
        XCTAssertEqual(delay, 3)
        LoomSceneLayer.coveredDelay = 1
        defer { LoomSceneLayer.coveredDelay = delay }
        XCTAssertTrue(layer.draw(words, count: words.count, bytes: frame.bytes, length: frame.bytes.count, store: frame.store))
        let size = layer.drawableSize
        XCTAssertGreaterThan(size.width, 1)
        XCTAssertGreaterThan(layer.targetCount, 0)
        let wait = { (seconds: Double) in RunLoop.main.run(until: start.addingTimeInterval(seconds)) }
        layer.isCovered = true
        wait(0.8)
        XCTAssertEqual(layer.targetCount, 0)
        XCTAssertEqual(layer.drawableSize, size)
        layer.isCovered = false
        layer.isCovered = true
        wait(1.4)
        XCTAssertEqual(layer.drawableSize, size, "hiding again starts the delay anew")
        wait(2.2)
        XCTAssertEqual(layer.drawableSize, CGSize(width: 1, height: 1))
        XCTAssertEqual(layer.pictures.count, 1)
        layer.pictures = []
        layer.isCovered = false
        wait(3.6)
        XCTAssertEqual(layer.pictures.count, 1, "the last picture is drawn again")
        XCTAssertEqual(layer.drawableSize, size)
    }

    func testAWindowTellsItsSceneWhenItIsCovered() throws {
        let frame = try frame(of: "Scene3D(shadows: false) { Mesh(.box) }.frame(width: 200, height: 160)")
        let window = try XCTUnwrap(frame.view.window)
        for isCovered in [true, false] {
            if isCovered { window.orderOut(nil) } else { window.orderFrontRegardless() }
            let end = Date(timeIntervalSinceNow: 10)
            while frame.layer.isCovered != isCovered, end.timeIntervalSinceNow > 0 {
                let event = NSApplication.shared.nextEvent(matching: .any, until: Date(timeIntervalSinceNow: 0.02), inMode: .default, dequeue: true)
                if let event { NSApplication.shared.sendEvent(event) }
            }
            XCTAssertEqual(frame.layer.isCovered, isCovered)
        }
    }

    @MainActor
    func testAFullDrawablePoolSkipsTheFrameWithoutWaitingOnTheMainThread() throws {
        let source = try frame(of: "Scene3D(shadows: false) { Mesh(.box) }.frame(width: 200, height: 160)")
        let layer = LoomSceneLayer()
        let frame = Frame(layer: layer, store: source.store, view: source.view, words: source.words, bytes: source.bytes)
        XCTAssertTrue(frame.isShown)
        let display = LoomMacDisplay(root: CALayer())
        layer.owner = display
        defer { layer.owner = nil }
        var wakes = 0
        display.sceneChanged = { wakes += 1 }
        var held: [CAMetalDrawable] = []
        for _ in 0 ..< 3 {
            guard let drawable = autoreleasepool(invoking: { layer.nextDrawable() }) else { break }
            held.append(drawable)
        }
        XCTAssertFalse(held.isEmpty)
        let start = CACurrentMediaTime()
        let shown = layer.takesFrame() && frame.isShown
        XCTAssertLessThan(CACurrentMediaTime() - start, 0.05)
        XCTAssertFalse(shown)
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.3))
        XCTAssertEqual(wakes, 1)
        let again = CACurrentMediaTime()
        XCTAssertFalse(layer.takesFrame() && frame.isShown)
        XCTAssertLessThan(CACurrentMediaTime() - again, 0.05)
        held.removeAll()
        let deadline = Date(timeIntervalSinceNow: 3)
        while wakes == 1, deadline.timeIntervalSinceNow > 0 {
            RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.01))
        }
        XCTAssertEqual(wakes, 2)
        XCTAssertTrue(layer.takesFrame() && frame.isShown)
        withExtendedLifetime(display) {}
    }

    func testASceneThatOpensInACoveredWindowKnowsIt() throws {
        let frame = try frame(of: "Scene3D(shadows: false) { Mesh(.box) }.frame(width: 200, height: 160)")
        let window = NSWindow(contentRect: frame.view.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        addTeardownBlock { window.close() }
        let content = try XCTUnwrap(window.contentView), layer = LoomSceneLayer()
        content.wantsLayer = true
        try XCTUnwrap(content.layer).addSublayer(layer)
        XCTAssertTrue(layer.draw(frame.words, count: frame.words.count, bytes: frame.bytes, length: frame.bytes.count, store: frame.store))
        let end = Date(timeIntervalSinceNow: 3)
        while !layer.isCovered, end.timeIntervalSinceNow > 0 { RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.02)) }
        XCTAssertTrue(layer.isCovered)
    }

    func testASnapshotShowsTheSceneAsTheCardDrewIt() throws {
        let folder = URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("../Fixtures/scene3d")
        for name in ["plain", "linear", "terrain", "small-letters", "blurred-edge"] {
            let frame = try frame(of: String(contentsOf: folder.appendingPathComponent(name + ".loom"), encoding: .utf8))
            let card = try pixels(of: frame), layers = frame.layer.superlayer?.sublayers?.count, size = frame.layer.drawableSize
            for isGivenBack in [false, true] {
                if isGivenBack { frame.layer.drawableSize = CGSize(width: 1, height: 1) }
                let image = try XCTUnwrap(frame.view.snapshotImage(scale: CGFloat(card.width) / 200), name)
                XCTAssertEqual([image.width, image.height], [card.width, card.height], name)
                let data = try XCTUnwrap(image.dataProvider?.data) as Data
                var sum = 0
                for pixel in 0 ..< card.width * card.height {
                    let place = pixel / card.width * image.bytesPerRow + pixel % card.width * 4
                    sum += (0 ..< 3).map { abs(Int(card.bytes[pixel * 3 + $0]) - Int(data[place + $0])) }.max() ?? 0
                }
                XCTAssertLessThan(Double(sum) / Double(card.width * card.height), 1, name)
                XCTAssertEqual(frame.layer.superlayer?.sublayers?.count, layers, name)
                XCTAssertEqual(frame.layer.targetCount, 0, name)
                if !isGivenBack { XCTAssertEqual(frame.layer.drawableSize, size, name) }
            }
        }
    }

    func testASnapshotKeepsTheShaderOfASceneAtRest() throws {
        let file = URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("../Fixtures/scene3d/own-material.loom")
        let frame = try frame(of: String(contentsOf: file, encoding: .utf8))
        let snapshot = { try XCTUnwrap(frame.view.snapshotImage(scale: 1)?.dataProvider?.data) as Data }
        let before = try snapshot(), program = frame.words[try frame.last(15) + 1]
        let has = { (id: UInt64) in [UInt8(120)].withUnsafeBufferPointer { LoomSceneLayer.hasProgram(id, text: $0.baseAddress!, length: 1, display: nil) } }
        XCTAssertTrue(has(program))
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 5.2))
        for other in 0 ..< 32 { XCTAssertFalse(has(.max - UInt64(other))) }
        XCTAssertFalse(has(program))
        XCTAssertEqual(try snapshot(), before)
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 5.2))
    }

    func testAListWithOneWrongNumberShowsNothing() throws {
        let frame = try frame(of: "Scene3D(shadows: true) { Mesh(.box).position([0, 1, 0]); Mesh(.plane).size([9, 1, 9]) }.frame(width: 200, height: 160)")
        XCTAssertTrue(frame.isShown)
        let (surface, target, pass, end) = try (frame.last(1), frame.last(2), frame.last(3), frame.last(4))
        let (pipeline, buffer, mesh, draw) = try (frame.last(5), frame.last(8), frame.last(9), frame.last(14))
        let wrong: [(String, (inout Frame) -> Void)] = [
            ("three more indices than the mesh has", { $0.words[draw] += 3 << 32 }),
            ("a part of a triangle", { $0.words[draw] -= 1 << 32 }),
            ("more instances than records", { $0.words[draw + 1] += 1 }),
            ("no instances", { $0.words[draw + 1] = 0 }),
            ("a buffer that starts at the end of the numbers", { $0.words[buffer] = $0.words[buffer] & 0xffff_ffff | UInt64($0.bytes.count + 15 & ~15) << 32 }),
            ("a buffer with records of another size", { $0.words[buffer] ^= 16 << 16 }),
            ("a buffer that starts between two places", { $0.words[buffer] += 4 << 32 }),
            ("more records than there are numbers", { $0.words[buffer + 1] = .max }),
            ("fewer numbers than the list needs", { $0.bytes.removeLast($0.bytes.count - 1000) }),
            ("no numbers", { $0.bytes = [] }),
            ("a mesh that nobody gave", { $0.words[mesh + 1] = .max }),
            ("a pipeline that is not there", { $0.words[pipeline] = 5 | 63 << 8 }),
            ("a pipeline for a map of shadows", { $0.words[pipeline] = 5 }),
            ("a program that nobody built", { $0.words.replaceSubrange(pipeline ... pipeline, with: [15 | 33 << 8, .max]) }),
            ("a strip with a pipeline for triangles", { $0.words[draw] = 13 | 1 << 8 | 4 << 32 }),
            ("a target of another size", { $0.words[target] += 1 << 32 }),
            ("a target of an unknown format", { $0.words[target + 1] = 9999 }),
            ("a surface without a side", { $0.words[surface] &= 0xffff_ffff }),
            ("a pass into nothing", { $0.words[pass] = 3 | 0xff_ffff_ffff << 8 }),
            ("a pass that nobody ends", { $0.words.remove(at: end) }),
            ("a scissor outside the picture", { $0.words.insert(contentsOf: [7, 9999 << 32 | 1 << 48], at: draw) }),
            ("a command that does not exist", { $0.words[end] = 200 }),
            ("half a command", { $0.words.removeLast($0.words.count - draw - 1) }),
            ("no commands", { $0.words = [] }),
        ]
        for (name, change) in wrong {
            var changed = frame
            change(&changed)
            XCTAssertFalse(changed.isShown, name)
        }
        XCTAssertTrue(frame.isShown)
    }

    func testAMeshOrPictureThatDoesNotFitItsShapeIsNotKept() throws {
        let store = try frame(of: "Scene3D(shadows: false) { Mesh(.box) }.frame(width: 100, height: 100)").store
        func keeps(_ shape: [Double], _ bytes: [UInt8]) -> Bool { store.keep(1 << 60, shape: shape, bytes: bytes, length: bytes.count) }
        let corners = [UInt8](repeating: 0, count: 60)
        let indices = { (numbers: [UInt32]) in numbers.flatMap { number in withUnsafeBytes(of: number.littleEndian, Array.init) } }
        XCTAssertTrue(keeps([0, 20, 3, 3, 0], corners + indices([0, 1, 2])))
        XCTAssertFalse(keeps([0, 20, 3, 3, 0], corners + indices([0, 1, 3])))
        XCTAssertFalse(keeps([0, 20, 3, 6, 0], corners + indices([0, 1, 2])))
        XCTAssertFalse(keeps([0, 20, 4e9, 3, 0], corners + indices([0, 1, 2])))
        XCTAssertFalse(keeps([0, -20, 3, 3, 0], corners + indices([0, 1, 2])))
        XCTAssertTrue(keeps([70, 2, 2, 1, 2], [UInt8](repeating: 9, count: 20)))
        XCTAssertFalse(keeps([70, 2, 2, 1, 3], [UInt8](repeating: 9, count: 20)))
        XCTAssertTrue(keeps([55, 2, 1, 1, 1], [UInt8](repeating: 0, count: 8)))
        XCTAssertFalse(keeps([55, 2, 1, 1, 1], [UInt8](repeating: 0, count: 2)))
        XCTAssertFalse(keeps([70, 2, 2, 2, 1], [UInt8](repeating: 9, count: 20)))
        XCTAssertFalse(keeps([70, 1e5, 1, 1, 1], [UInt8](repeating: 9, count: 400_000)))
        XCTAssertFalse(keeps([71, 2, 2, 1, 2], [UInt8](repeating: 9, count: 20)))
        store.forget(1 << 60)
    }
}
