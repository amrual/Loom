import CLoomBridge
import CLoomMacDisplay
import Foundation
import LoomCore

final class TextMorph {
    static let maxGlyphs = 600, maxBands = 160

    let container: CALayer
    fileprivate var suffix: CALayer?
    let target: UInt64
    let size: CGSize
    let total: Double
    let counts: Counts
    let drawn: Drawn?
    private(set) var ended = false

    #if DEBUG
    static var live = 0
    #endif

    struct Counts: Equatable {
        let moved: Int
        let removed: Int
        let inserted: Int
        let lines: Int
    }

    struct Side {
        let box: TextBox
        let color: CGColor
        let bounds: CGRect
        let inset: Insets
        let align: Align

        var at: CGPoint { TextLayer.origin(box, bounds: bounds, inset: inset, align: align) }
        var isHosted: Bool { box.key.host != nil }

        func matchesLines(of other: Side) -> Bool {
            !box.truncated && !other.box.truncated && CFEqual(color, other.color) && box.key.font == other.box.key.font
        }

        func atlas(scale: CGFloat, space: CGColorSpace, limit: Int, range: NSRange? = nil) -> LoomGlyphAtlas.BuildResult {
            LoomGlyphAtlas.makeResult(box: box, color: color, bounds: bounds, scale: scale, inset: inset, align: align, space: space, limit: limit, range: range)
        }

        func image(scale: CGFloat, space: CGColorSpace) -> CGImage? {
            TextRasterizer.draw(box, color: color, size: bounds.size, scale: scale, inset: inset, align: align, space: space)
        }

        func lines(ranged: Bool) -> [LoomTextMorphLine] {
            let at = at
            return zip(box.lines, box.origins).map { line, origin in
                let range = ranged ? line.characterRange : NSRange(), metrics = line.metrics
                return LoomTextMorphLine(start: range.location, end: NSMaxRange(range), x: at.x + origin.x, baseline: at.y + origin.y,
                                         ascent: metrics.ascent, descent: metrics.descent, mixed: !line.runsLeftToRight)
            }
        }
    }

    struct Drawn {
        let side: Side
        let ink: Int
        let atlas: LoomGlyphAtlas
        let scale: CGFloat
        let space: CGColorSpace

        func matches(_ other: Side, scale: CGFloat, space: CGColorSpace) -> Bool {
            side.box === other.box && ink == other.box.inkVersion && other.box.key.host == nil && side.bounds == other.bounds && side.inset == other.inset && side.align == other.align
                && self.scale == scale && self.space === space && CFEqual(side.color, other.color)
        }
    }

    fileprivate init(container: CALayer, target: UInt64, size: CGSize, total: Double, counts: Counts, drawn: Drawn? = nil) {
        self.container = container
        self.target = target
        self.size = size
        self.total = total
        self.counts = counts
        self.drawn = drawn
        #if DEBUG
        TextMorph.live += 1
        #endif
    }

    deinit {
        #if DEBUG
        TextMorph.live -= 1
        #endif
    }

    fileprivate final class Build {
        let old: Side
        let new: Side
        let shift: CGPoint
        let scale: CGFloat
        let space: CGColorSpace
        let curve: LoomCurve?
        private let units: [UInt16]
        private lazy var keepsLines = old.matchesLines(of: new)
        private lazy var oldLines = old.lines(ranged: keepsLines)
        private lazy var lines = oldLines + new.lines(ranged: keepsLines)
        private lazy var size = LoomTextMorphSize(old_units: old.box.string.length, new_units: new.box.string.length, old_lines: oldLines.count, new_lines: lines.count - oldLines.count, keeps_lines: keepsLines)
        private lazy var edit = loom_text_morph_edit(units, units.count, lines, lines.count, size, LoomTextMorphRequest())

        init(old: Side, new: Side, shift: CGPoint, scale: CGFloat, space: CGColorSpace, curve: LoomCurve?) {
            (self.old, self.new, self.shift, self.scale, self.space, self.curve) = (old, new, shift, scale, space, curve)
            units = Array((old.box.string as String).utf16) + Array((new.box.string as String).utf16)
        }

        func letters(_ drawn: Drawn?) -> TextMorph? {
            func count(_ box: TextBox) -> Int { box.lines.reduce(0) { $0 + $1.glyphCount } }
            guard LoomGlyphAtlas.supports(old.box), LoomGlyphAtlas.supports(new.box), count(old.box) + count(new.box) <= maxGlyphs + maxGlyphs / 2 else { return nil }
            let kept = drawn.flatMap { $0.matches(old, scale: scale, space: space) ? $0.atlas : nil }
            guard case .atlas(let a) = kept.map(LoomGlyphAtlas.BuildResult.atlas) ?? old.atlas(scale: scale, space: space, limit: maxGlyphs),
                  case .atlas(let b) = new.atlas(scale: scale, space: space, limit: maxGlyphs - a.glyphs.count) else { return nil }
            return play(0, a, b, drawn: Drawn(side: new, ink: new.box.inkVersion, atlas: b, scale: scale, space: space))
        }

        func window() -> TextMorph? {
            guard keepsLines, edit.windowed else { return nil }
            let redrawn = edit.redrawn, a = NSRange(redrawn.old_start..<redrawn.old_end), b = NSRange(redrawn.new_start..<redrawn.new_end)
            guard LoomGlyphAtlas.supports(old.box), LoomGlyphAtlas.supports(new.box),
                  let before = atlas(old, a, limit: maxGlyphs), let after = atlas(new, b, limit: maxGlyphs - (before.atlas?.glyphs.count ?? 0)),
                  let image = new.image(scale: scale, space: space) else { return nil }
            return play(1, before.atlas, after.atlas, pictures: (image, image))
        }

        func bands() -> TextMorph? {
            guard [old.box, new.box].allSatisfy({ $0.emojis.isEmpty && $0.spoilers.isEmpty && !$0.lines.isEmpty && $0.origins.count >= $0.lines.count }),
                  let b = new.image(scale: scale, space: space) else { return nil }
            let a = edit.needs_old ? old.image(scale: scale, space: space) : nil
            guard !edit.needs_old || a != nil else { return nil }
            return play(2, nil, nil, pictures: (a ?? b, b))
        }

        private func atlas(_ side: Side, _ range: NSRange, limit: Int) -> (atlas: LoomGlyphAtlas?, Void)? {
            guard range.length > 0 else { return (nil, ()) }
            switch side.atlas(scale: scale, space: space, limit: limit, range: range) {
            case .atlas(let built): return (built, ())
            case .empty: return (nil, ())
            case .failed: return nil
            }
        }

        private func raster(_ side: Side, _ image: CGImage) -> LoomTextMorphRaster {
            LoomTextMorphRaster(width: image.width, height: image.height, scale: max(1, scale), outset_x: side.box.outset.width, outset_y: side.box.outset.height)
        }

        private func carets(windowed: Bool) -> [Double] {
            var carets = [Double](repeating: 0, count: units.count + lines.count)
            if windowed, !edit.whole {
                for (side, changed, start) in [(old, edit.lines.old_start..<edit.lines.old_end, 0), (new, edit.lines.new_start..<edit.lines.new_end, size.old_units + size.old_lines)] {
                    for index in changed {
                        let line = side.box.lines[index], range = line.characterRange
                        for unit in range.location...NSMaxRange(range) { carets[start + index + unit] = line.caret(at: unit).primary }
                    }
                }
            }
            return carets
        }

        /// The animation of the view as the display plays it.
        private var settings: LoomMacMorphCurve {
            var settings = LoomMacMorphCurve()
            guard let curve else { return settings }
            (settings.duration, settings.delay) = (curve.duration, curve.delay)
            let points: (Double, Double, Double, Double)
            switch curve.kind {
            case let .spring(mass, stiffness, damping, settle):
                (settings.kind, settings.mass, settings.stiffness, settings.damping, settings.settle) = (2, Double(mass), Double(stiffness), Double(damping), Double(settle))
                return settings
            case let .timing(name): points = LoomCurve.presetPoints[Int(LoomCurve.presetIndex(name))]
            case let .bezier(x1, y1, x2, y2): points = (x1, y1, x2, y2)
            }
            (settings.kind, settings.x1, settings.y1, settings.x2, settings.y2) = (1, Float(points.0), Float(points.1), Float(points.2), Float(points.3))
            return settings
        }

        private func play(_ mode: UInt32, _ a: LoomGlyphAtlas?, _ b: LoomGlyphAtlas?, pictures: (old: CGImage, new: CGImage)? = nil, drawn: Drawn? = nil) -> TextMorph? {
            let glyphs = (a?.glyphs ?? []) + (b?.glyphs ?? [])
            let letters = glyphs.map {
                LoomTextMorphLetter(unit: $0.location, line: $0.line, x: $0.ink.x, y: $0.ink.y, width: $0.frame.width, height: $0.frame.height, style: Int64($0.style))
            }
            let cells = glyphs.map {
                LoomTextMorphCell(x: $0.frame.minX, y: $0.frame.minY, width: $0.frame.width, height: $0.frame.height,
                                  part_x: $0.cell.minX, part_y: $0.cell.minY, part_width: $0.cell.width, part_height: $0.cell.height)
            }
            var fills: [LoomTextMorphFill] = [], colors: [CGColor] = []
            for (side, isNew) in [(old, false), (new, true)] where mode < 2 && side.isHosted {
                let at = side.at
                for (found, isBehind) in [(side.box.backgroundFills, true), (side.box.fills, false)] {
                    for fill in found {
                        let rect = fill.rect.offsetBy(dx: at.x, dy: at.y)
                        fills.append(LoomTextMorphFill(next: isNew, behind: isBehind, x: rect.minX, y: rect.minY, width: rect.width, height: rect.height))
                        colors.append(fill.color)
                    }
                }
            }
            let settings = settings
            let change = LoomTextMorphChange(old_units: old.box.string.length, new_units: new.box.string.length, old_letters: a?.glyphs.count ?? 0, new_letters: b?.glyphs.count ?? 0,
                                             window: mode == 1 ? edit.redrawn : LoomTextWindow(), mode: mode, x: shift.x, y: shift.y, duration: curve?.duration ?? 0, delay: curve?.delay ?? 0,
                                             recolors: mode == 0 && !CFEqual(old.color, new.color), curved: settings.kind != 0, springs: settings.kind == 2)
            let none = LoomTextMorphRaster(), carets = carets(windowed: mode == 1)
            var layers = [LoomTextMorphLayer](repeating: LoomTextMorphLayer(), count: glyphs.count * 2 + size.new_lines * 2 + maxGlyphs + TextMorph.maxBands * 2 + fills.count * (lines.count + 1))
            let plan = loom_text_morph_tracks(units, units.count, lines, lines.count, carets, carets.count, size,
                                              pictures.map { raster(mode == 2 ? old : new, $0.old) } ?? none, pictures.map { raster(new, $0.new) } ?? none,
                                              letters, letters.count, cells, cells.count, fills, fills.count, old.isHosted, change, &layers, layers.count)
            guard plan.total > 0 else { return nil }
            let container = LetterLayer()
            container.frame = new.bounds
            container.contentsScale = max(1, scale)
            LoomMacPlayMorph(container, layers, plan, old.bounds.height, a?.image, b?.image, pictures?.old, pictures?.new, colors, settings)
            let counts = Counts(moved: plan.moved, removed: plan.removed, inserted: plan.inserted, lines: plan.lines)
            return TextMorph(container: container, target: new.box.serial, size: new.bounds.size, total: plan.total, counts: counts, drawn: drawn)
        }
    }

    func run(in layer: CALayer, _ done: @escaping () -> Void) {
        container.opacity = 0
        container.masksToBounds = true
        if layer.mask !== container { layer.addSublayer(container) }
        let clock = CABasicAnimation("opacity", from: 1, to: 1, seconds: total)
        container.add(clock, forKey: "morph.clock")
        guard SnapshotReplay.time == nil else { return SnapshotReplay.queue.schedule(after: total, done) }
        LoomFrameCommit.afterAnimations(on: container, keys: ["morph.clock"], done)
    }

    func finish() {
        guard !ended else { return }
        ended = true
        suffix?.removeFromSuperlayer()
        container.retireFromSuperlayer()
    }
}

final class LoomMorphingText: LoomInlineEmoji {
    private static let restKey = "morph.rest"
    private static let clear = CGContext(data: nil, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4, space: LoomRasterSpace.sRGB, bitmapInfo: LoomBitmap.bgra)?.makeImage()
    private(set) var shown: (side: TextMorph.Side, position: CGPoint)?
    private weak var layer: CALayer?
    private(set) var morph: TextMorph?

    func show(_ side: TextMorph.Side, in layer: CALayer, scale: CGFloat, space: CGColorSpace, curve: LoomCurve?, morphs: Bool, prefix: Int, slides: Bool, plain: Bool) {
        let old = shown, place = layer.presentation()?.position ?? shown?.position ?? layer.position
        self.layer = layer
        shown = (side, layer.position)
        guard let old else { return end() }
        let changed = old.side.box.string != side.box.string
        guard changed || morph != nil else { return }
        let edge = prefix >= 0 ? layer.mask?.sublayers?.first : nil
        let shownEdge: CGFloat = edge?.presentation()?.bounds.width ?? edge?.bounds.width ?? CGFloat.nan
        let caret = prefix > 0 ? side.box.lines.first?.caret(at: prefix).primary : nil
        let request = LoomTextMorphRequest(x: place.x, y: place.y, width: old.side.bounds.width, height: old.side.bounds.height,
                                           to_x: layer.position.x, to_y: layer.position.y, to_width: side.bounds.width, to_height: side.bounds.height,
                                           changed: changed, same_target: morph?.target == side.box.serial && morph?.size == side.bounds.size,
                                           slides: slides, plain: plain, empty: isEmpty, uncovered: covers.isEmpty, reduced: changed && TextLayer.reducesMotion(), attached: layer.superlayer != nil,
                                           morphs: morphs, stream: prefix >= 0, caret: caret ?? 0, shown: shownEdge,
                                           suffix: prefix < old.side.box.string.length)
        let plan = loom_text_morph_edit(nil, 0, nil, 0, LoomTextMorphSize(), request)
        if plan.keep, let morph { return rest(layer, morph) }
        if plan.cancel { layer.removeAnimation(forKey: kCATransition) }
        let drawn = morph?.drawn
        end()
        let build = plan.build ? TextMorph.Build(old: old.side, new: side, shift: CGPoint(x: plan.x, y: plan.y), scale: scale, space: space, curve: curve) : nil
        let next: TextMorph
        if plan.stream {
            next = TextMorph(container: LetterLayer(), target: side.box.serial, size: side.bounds.size, total: plan.delay + plan.duration,
                             counts: .init(moved: 0, removed: 0, inserted: 0, lines: 0))
            next.suffix = LoomMacPlayStream(layer, next.container, plan.leave > 0 ? old.side.image(scale: scale, space: space) : nil, plan)
        } else if let build, let letters = build.letters(drawn) ?? build.window() ?? build.bands() {
            next = letters
        } else {
            if plan.fallback, let swap = LoomContentTransition.text("textMorph", from: old.side.box.string as String, to: side.box.string as String, reducesMotion: request.reduced) {
                layer.add(CATransition(swap), forKey: kCATransition)
            }
            return
        }
        morph = next
        next.run(in: layer) { [weak self, weak next] in
            if let self, let next, self.morph === next { self.end() }
        }
        rest(layer, next)
    }

    private func rest(_ layer: CALayer, _ morph: TextMorph) {
        guard layer.mask !== morph.container else { return }
        guard let left = LoomFrameCommit.timeLeft(on: morph.container, keys: ["morph.clock"]) ?? (layer.animation(forKey: Self.restKey) == nil ? morph.total : nil) else { return }
        if layer.animation(forKey: Self.restKey) == nil {
            layer.add(CABasicAnimation("contents", from: Self.clear, to: Self.clear, seconds: left), forKey: Self.restKey)
        }
        for ink in layer.sublayers ?? [] where ink !== morph.container && ink.animation(forKey: Self.restKey) == nil {
            ink.add(CABasicAnimation("opacity", from: 0, to: 0, seconds: left), forKey: Self.restKey)
        }
    }

    func end() {
        guard let morph else { return }
        self.morph = nil
        LoomLayerTransaction.still {
            if layer?.mask === morph.container { layer?.mask = nil }
            morph.finish()
            layer?.removeAnimation(forKey: Self.restKey)
            layer?.sublayers?.forEach { $0.removeAnimation(forKey: Self.restKey) }
        }
    }

    override func removeAll() {
        end()
        shown = nil
        super.removeAll()
    }
}
