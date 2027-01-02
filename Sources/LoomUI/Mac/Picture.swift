import Foundation
import LoomApp; import LoomCore
import LoomCoreAnimationCA

public final class LoomPicture {
    let context: CGContext
    public let isHighQuality: Bool

    public init(_ context: CGContext, isHighQuality: Bool = true) { (self.context, self.isHighQuality) = (context, isHighQuality) }

    public func makeImage() -> LoomPixelImage? { context.makeImage() }
    public func displayImage(target: DisplayColorTarget = .window, content: Bool = false) -> LoomPixelImage? { context.displayImage(target: target, content: content) }
    public func colorAt(_ point: CGPoint) -> LoomColor { context.colorAt(point) }
}

public extension LoomPictureDrawing {
    func render(corners: LoomImageOptions? = nil) -> LoomPicture? {
        let format = isOpaque ? CGImageAlphaInfo.noneSkipFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue : LoomBitmap.bgra
        guard let context = CGContext(data: nil, width: pixelWidth, height: pixelHeight, bitsPerComponent: 8, bytesPerRow: LoomBitmap.rowBytes(pixelWidth),
                                      space: space ?? deviceColorSpace, bitmapInfo: format) else { return nil }
        context.scaleBy(x: scale, y: scale)
        guard draw(in: context, corners: corners) else { return nil }
        return LoomPicture(context, isHighQuality: isHighQuality)
    }

    @discardableResult
    internal func draw(in context: CGContext, corners: LoomImageOptions? = nil) -> Bool {
        guard !steps.isEmpty else { return true }
        let space = context.colorSpace ?? deviceColorSpace
        guard let pixels = LoomSoftwarePicture(self, corners: corners, grid: { LoomPixelGrid($0, space: space) }),
              let image = LoomBitmap.image(pixels.pixels, width: pixels.width, height: pixels.height, bytesPerRow: pixels.bytesPerRow, space: space) else { return false }
        context.draw(image, in: CGRect(x: 0, y: 0, width: CGFloat(pixels.width) / scale, height: CGFloat(pixels.height) / scale))
        return true
    }

    func image(adjusting pixels: (_ pixels: inout [UInt8], _ width: Int, _ height: Int, _ bytesPerRow: Int) -> Void) -> LoomPixelImage? {
        guard let image = image(), let space = image.colorSpace, let data = image.dataProvider?.data else { return nil }
        var bytes = [UInt8](data as Data)
        pixels(&bytes, image.width, image.height, image.bytesPerRow)
        return LoomBitmap.image(bytes, width: image.width, height: image.height, bytesPerRow: image.bytesPerRow, space: space)
    }
}

extension LoomPictureDrawing.Quality {
    var native: CGInterpolationQuality {
        switch self {
        case .automatic: return .default
        case .none: return .none
        case .low: return .low
        case .medium: return .medium
        case .high: return .high
        }
    }
}

public extension LoomPictureDrawing.Page {
    func attachmentImage() -> LoomImage? {
        guard let drawing, size.width > 0, size.height > 0, size.width.isFinite, size.height.isFinite else { return nil }
        return LoomHostInk.flippedImage(size: size) { context, rect in
            drawing.drawPage(in: context, dirtyRect: rect, flipped: nil)
        }
    }

    func renderedImage(scale: CGFloat, colorSpace: LoomColorSpace = CGColorSpaceCreateDeviceRGB(), over previous: LoomPixelImage? = nil) -> LoomPixelImage? {
        guard let drawing, colorSpace.model == .rgb, let pixels = Self.renderPixels(in: drawing.bounds, scale: scale, over: previous),
              let context = LoomRasterSpace.context(width: pixels.width, height: pixels.height, space: colorSpace) else { return nil }
        if let previous {
            context.setBlendMode(.copy)
            context.draw(previous, in: CGRect(x: 0, y: 0, width: pixels.width, height: pixels.height))
            context.setBlendMode(.normal)
        }
        context.translateBy(x: 0, y: CGFloat(pixels.height))
        context.scaleBy(x: scale, y: -scale)
        return drawing.drawPage(in: context, dirtyRect: drawing.bounds, flipped: true) ? context.makeImage() : nil
    }

    func renderedImage(pixelWidth: Int, pixelHeight: Int, space: LoomColorSpace, quality: LoomPictureDrawing.Quality = .automatic, isOpaque: Bool = false) -> LoomPixelImage? {
        guard let drawing, size.width > 0, size.height > 0, pixelWidth > 0, pixelHeight > 0,
              LoomRuntimeLimits.bitmap(width: CGFloat(pixelWidth), height: CGFloat(pixelHeight), scale: 1) != nil,
              let picture = LoomPictureDrawing(size: CGSize(width: pixelWidth, height: pixelHeight), space: space, isOpaque: isOpaque).render() else { return nil }
        picture.context.translateBy(x: 0, y: CGFloat(pixelHeight))
        picture.context.scaleBy(x: CGFloat(pixelWidth) / size.width, y: -CGFloat(pixelHeight) / size.height)
        picture.context.interpolationQuality = quality.native
        return drawing.drawPage(in: picture.context, dirtyRect: drawing.bounds, flipped: true) ? picture.makeImage() : nil
    }

    @discardableResult
    func draw(in context: CGContext, dirtyRect: CGRect, flipped: Bool? = nil) -> Bool {
        drawing?.drawPage(in: context, dirtyRect: dirtyRect, flipped: flipped) == true
    }
}

private extension LoomRustReader {
    mutating func radii() -> LoomCornerRadii? {
        guard let a = double(), let b = double(), let c = double(), let d = double() else { return nil }
        var corners = LoomCornerRadii()
        corners.topLeading = a
        corners.topTrailing = b
        corners.bottomLeading = c
        corners.bottomTrailing = d
        return corners
    }

    mutating func shape(_ frame: CGRect, _ kind: UInt8) -> LoomContextShape? {
        switch kind {
        case 0: return .rect(frame)
        case 1: return .native(LoomContextNativeShape(ovalIn: frame))
        case 2: return double().map { .native(LoomContextNativeShape(roundedRect: frame, xRadius: $0, yRadius: $0)) }
        case 3: return double().map { .path(CGPath(roundedRect: frame, cornerWidth: $0, cornerHeight: $0, transform: nil)) }
        case 4, 5: return radii().map { .path($0.path(frame)) }
        default: return nil
        }
    }
}

extension LoomPictureDrawing {
    private enum Command: UInt8 {
        case push = 1, pop, shadowGroup, shadow, endShadow, pathMask, imageMask, contentMask, circleMask, capsuleMask
        case pathClip, layer, path, text, gradient, cutout, fill, clip, image, border, mask, endMask
    }

    init?(page: Page, steps r: inout LoomRustReader, labels: [String: LoomCoreTextBackend.Label]) {
        self.init(size: page.size)
        let theme = page.measurer.theme
        while let byte = r.byte() {
            guard let tag = Command(rawValue: byte) else { return nil }
            switch tag {
            case .push:
                guard let a = r.double(), let b = r.double(), let c = r.double(), let d = r.double(), let x = r.double(), let y = r.double() else { return nil }
                add(.push(CGAffineTransform(a: a, b: b, c: c, d: d, tx: x, ty: y)))
            case .pop: add(.pop)
            case .shadowGroup, .shadow:
                guard let box = r.rect(), let corner = r.double(), let dx = r.double(), let dy = r.double(), let blur = r.double(),
                      let alpha = r.double(), let themed = r.flag(), let ref = r.value() else { return nil }
                let color = themed ? theme.color(ColorRef(ref), default: "black") : LoomTheme.rgb(0)
                guard let tint = color.copy(alpha: color.alpha * alpha) else { return nil }
                let path = tag == .shadowGroup ? nil : CGPath(roundedRect: box, cornerWidth: min(box.width / 2, corner), cornerHeight: min(box.height / 2, corner), transform: nil)
                let area = box.offsetBy(dx: dx, dy: dy).insetBy(dx: -1.5 * blur, dy: -1.5 * blur)
                add(.shadow(area, path, CGSize(width: dx, height: dy), blur, tint))
            case .endShadow: add(.endShadow)
            case .pathMask, .pathClip:
                guard let box = r.rect(), case let .record(fields)? = r.value(), let data = fields["path"]?.asString,
                      let source = LoomPathData.path(data) else { return nil }
                var shift = CGAffineTransform(translationX: box.minX, y: box.minY)
                let outline = LoomPathOutlineSpec(fields)
                guard let path = (outline?.path(around: source) ?? source).copy(using: &shift) else { return nil }
                let width = outline == nil ? max(0, fields["stroke"]?.asCoordinate ?? 0) : 0
                if tag == .pathClip { add(.clip(.rect(box), false)) }
                add(.path(path, width == 0 ? .black : nil, width > 0 ? .black : nil, width, Self.cap(fields["cap"]?.asString),
                          Self.join(fields["join"]?.asString), fields["fillRule"]?.asString == "evenOdd" ? .evenOdd : .winding, tag == .pathClip, false))
            case .imageMask:
                guard let box = r.rect(), case let .record(fields)? = r.value(), let name = fields["image"]?.text else { return nil }
                if let image = theme.images?(name) {
                    draw(image, in: LoomImagePlacement.fit.rect(of: image.pixelSize, in: box), quality: .high)
                }
            case .circleMask, .capsuleMask:
                guard let box = r.rect() else { return nil }
                let radius = min(box.width, box.height) / 2
                let path = tag == .circleMask ? LoomContextNativeShape(ovalIn: box) : LoomContextNativeShape(roundedRect: box, xRadius: radius, yRadius: radius)
                add(.shape(box, .native(path), .black, 1))
            case .layer:
                guard let box = r.rect() else { return nil }
                add(.layer(box))
            case .path, .text, .image:
                guard let box = r.rect(), let length = r.count(), var leaf = r.slice(length),
                      let element = leaf.target(page.document, 0, nil, true, locals: []) else { return nil }
                let style = element.style
                if tag == .image {
                    add(.asset(element, box, theme))
                } else if tag == .path {
                    guard let source = LoomPathData.path(style.pathData) else { return nil }
                    var placement = LoomPathPlacement.transform(boundingBox: source.boundingBoxOfPath, in: box.size, contentMode: style.contentMode)
                    placement.tx += box.minX
                    placement.ty += box.minY
                    guard let path = source.copy(using: &placement) else { return nil }
                    let fill = theme.colorOrNil(style.background ?? style.foreground)
                    let stroke = style.borderWidth > 0 ? theme.color(style.borderColor, default: "separator") : nil
                    if fill != nil || stroke != nil {
                        add(.path(path, fill, stroke, style.borderWidth, Self.cap(style.lineCap), Self.join(style.lineJoin),
                                  style.fillRule == "evenOdd" ? .evenOdd : .winding, false, false),
                            style.blend == "destinationOut" ? .destinationOut : style.blend == "copy" ? .copy : .normal)
                    }
                } else {
                    let color = theme.color(element.effectiveForeground, default: "text")
                    if !style.id.isEmpty, let label = labels[style.id] {
                        add(.label(label.replacingForeground(color), box.origin))
                        continue
                    }
                    guard style.spans.isNull, !style.strikethrough, !style.underline else { return nil }
                    if !style.markdown.isEmpty {
                        let plain = style.markdown == LoomRichMarkdown.mode ? LoomRichMarkdown.parse(style.text).string : LoomMarkdown.parse(style.text, bold: style.markdown != LoomMarkdown.linksOnly).string
                        guard plain == style.text else { return nil }
                    }
                    let label = LoomCoreTextBackend.Label(style.text, font: page.measurer.cachedFont(element.effectiveFont), color: color, kern: style.kerning != 0 ? style.kerning : nil)
                    if style.lineLimit == 1 {
                        let flush: CGFloat = style.textAlign == .end ? 1 : style.textAlign == .center ? 0.5 : 0
                        if let line = LoomInkTextLine(label: label, frame: box, flush: flush) { add(.glyphs(line, box, style.smoothFonts)) }
                    } else {
                        let size = label.size
                        guard size.width <= box.width + 1 || box.height < size.height * 1.5 else { return nil }
                        add(.label(label, box.origin))
                    }
                }
            case .gradient, .cutout, .fill, .clip:
                guard let box = r.rect(), let kind = r.byte(), let shape = r.shape(box, kind) else { return nil }
                if tag == .clip {
                    add(.clip(shape, kind == 4))
                } else if tag == .gradient {
                    guard let radial = r.flag(), let x = r.double(), let y = r.double(), let u = r.double(), let v = r.double(),
                          let colors = r.items({ reader in reader.value().map { theme.color(ColorRef($0), default: "clear") } }),
                          let stops = r.items(minimum: 8, { $0.double().map { CGFloat($0) } }), !colors.isEmpty, stops.isEmpty || stops.count == colors.count,
                          let gradient = CGGradient(colorsSpace: LoomRasterSpace.sRGB, colors: colors as CFArray, locations: stops.isEmpty ? nil : stops) else { return nil }
                    add(.shading(box, shape, gradient, CGPoint(x: x, y: y), CGPoint(x: u, y: v), radial, kind == 4))
                } else {
                    guard let ref = r.value() else { return nil }
                    guard let color = theme.colorOrNil(ColorRef(ref)) else { continue }
                    if kind == 0 && tag == .fill { fill(box, color) }
                    else { add(.shape(box, shape, color, kind), tag == .cutout ? .destinationOut : .normal) }
                }
            case .border:
                guard let box = r.rect(), let width = r.double(), let drawn = r.flag(), let arcs = r.flag(),
                      let radii = r.radii(), let ref = r.value() else { return nil }
                let inset = width / 2
                let frame = box.insetBy(dx: inset, dy: inset)
                let radius = max(0, min(radii.topLeading - inset, min(frame.width, frame.height) / 2))
                let path = arcs ? radii.path(box, inset: inset) : radius > 0
                    ? CGPath(roundedRect: frame, cornerWidth: radius, cornerHeight: radius, transform: nil)
                    : CGPath(rect: frame, transform: nil)
                add(.path(path, nil, theme.color(ColorRef(ref), default: "separator"), width, .butt, .miter, .winding, false, !drawn))
            case .mask: add(.mask)
            case .endMask: add(.endMask)
            case .contentMask: return nil
            }
        }
    }

    private static func cap(_ name: String?) -> CGLineCap { name == "round" ? .round : name == "square" ? .square : .butt }
    private static func join(_ name: String?) -> CGLineJoin { name == "round" ? .round : name == "bevel" ? .bevel : .miter }
}

private extension LoomPictureDrawing {
    func drawPage(in context: CGContext, dirtyRect: CGRect, flipped: Bool?) -> Bool {
        LoomHostInk.drawing(in: context, flipped: flipped) {
            context.saveGState()
            defer { context.restoreGState() }
            let partial = !dirtyRect.contains(bounds)
            if partial { context.clip(to: dirtyRect) }
            for step in steps {
                switch step.content {
                case let .push(matrix):
                    context.saveGState()
                    context.concatenate(matrix)
                case .pop:
                    context.restoreGState()
                case let .clip(shape, flat):
                    context.saveGState()
                    if flat { context.setFlatness(LoomHostInk.defaultFlatness) }
                    shape.addClip(in: context)
                case let .layer(frame):
                    context.saveGState()
                    context.clip(to: frame)
                    context.beginTransparencyLayer(auxiliaryInfo: nil)
                case .mask:
                    context.setBlendMode(.destinationIn)
                    context.beginTransparencyLayer(auxiliaryInfo: nil)
                case .endMask:
                    context.endTransparencyLayer()
                    context.endTransparencyLayer()
                    context.restoreGState()
                case let .shadow(frame, caster, offset, blur, color):
                    let t = context.userSpaceToDeviceSpaceTransform
                    let scale = max(hypot(t.a, t.b), hypot(t.c, t.d))
                    if let caster {
                        if partial && !context.boundingBoxOfClipPath.intersects(frame) { continue }
                        let pixels = frame.applying(CGAffineTransform(scaleX: scale, y: scale)).integral
                        guard scale.isFinite, scale > 0,
                              let size = LoomRuntimeLimits.bitmap(width: pixels.width, height: pixels.height, scale: 1),
                              let layer = LoomRasterSpace.context(width: size.width, height: size.height, space: LoomRasterSpace.sRGB) else { continue }
                        let area = pixels.applying(CGAffineTransform(scaleX: 1 / scale, y: 1 / scale))
                        let away = 2 * (area.width + abs(offset.width))
                        layer.translateBy(x: -pixels.minX, y: pixels.maxY)
                        layer.scaleBy(x: scale, y: -scale)
                        layer.setShadow(offset: CGSize(width: (away + offset.width) * scale, height: -offset.height * scale), blur: blur * scale, color: color)
                        layer.translateBy(x: -away, y: 0)
                        layer.addPath(caster)
                        layer.fillPath()
                        if let shadow = layer.makeImage() { context.drawUpright(shadow, in: area) }
                    } else {
                        context.saveGState()
                        context.setShadow(offset: CGSize(width: offset.width * scale, height: -offset.height * scale), blur: blur * scale, color: color)
                        context.beginTransparencyLayer(auxiliaryInfo: nil)
                    }
                case .endShadow:
                    context.endTransparencyLayer()
                    context.restoreGState()
                case let .fill(color, box):
                    context.setFillColor(color ?? .black)
                    context.fill(box)
                case let .shape(box, shape, color, kind):
                    context.saveGState()
                    if step.blend == .destinationOut {
                        context.setBlendMode(color.alpha == 1 ? .copy : .destinationOut)
                        context.setFillColor(gray: 0, alpha: color.alpha == 1 ? 0 : color.alpha)
                    } else { context.setFillColor(color) }
                    if kind == 4 { context.setFlatness(LoomHostInk.defaultFlatness) }
                    if kind == 5 {
                        context.beginTransparencyLayer(in: box, auxiliaryInfo: nil)
                        shape.addClip(in: context)
                        context.fill(box)
                        context.endTransparencyLayer()
                    } else if step.blend == .destinationOut && kind == 1 {
                        context.fillEllipse(in: box)
                    } else { shape.fill(in: context) }
                    context.restoreGState()
                case let .shading(box, shape, gradient, start, end, radial, flat):
                    if partial && !context.boundingBoxOfClipPath.intersects(box) { continue }
                    context.saveGState()
                    if flat { context.setFlatness(LoomHostInk.defaultFlatness) }
                    shape.addClip(in: context)
                    if radial {
                        if end.x > 0, end.y > 0 {
                            context.translateBy(x: start.x, y: start.y)
                            context.scaleBy(x: end.x, y: end.y)
                            context.drawRadialGradient(gradient, startCenter: .zero, startRadius: 0, endCenter: .zero, endRadius: 1, options: [.drawsAfterEndLocation])
                        }
                    } else {
                        context.drawLinearGradient(gradient, start: start, end: end, options: [.drawsBeforeStartLocation, .drawsAfterEndLocation])
                    }
                    context.restoreGState()
                case let .path(path, fill, stroke, width, cap, join, rule, clip, flat):
                    if !clip { context.saveGState() }
                    if flat { context.setFlatness(LoomHostInk.defaultFlatness) }
                    context.setBlendMode(step.blend == .destinationOut ? .destinationOut : step.blend == .copy ? .copy : .normal)
                    context.beginPath()
                    context.addPath(path)
                    if let fill { context.setFillColor(fill) }
                    if let stroke {
                        context.setStrokeColor(stroke)
                        context.setLineWidth(width)
                        context.setLineCap(cap)
                        context.setLineJoin(join)
                        context.setMiterLimit(10)
                        context.setLineDash(phase: 0, lengths: [])
                    }
                    if clip {
                        if stroke != nil { context.replacePathWithStrokedPath() }
                        context.clip(using: stroke == nil ? rule : .winding)
                    } else {
                        if stroke == nil { context.fillPath(using: rule) }
                        else if fill == nil { context.strokePath() }
                        else { context.drawPath(using: rule == .evenOdd ? .eoFillStroke : .fillStroke) }
                        context.restoreGState()
                    }
                case let .label(label, origin):
                    if partial && !context.boundingBoxOfClipPath.intersects(CGRect(origin: origin, size: label.size)) { continue }
                    label.draw(at: origin)
                case let .glyphs(line, box, smooth):
                    if partial && !context.boundingBoxOfClipPath.intersects(box) { continue }
                    context.saveGState()
                    let matrix = context.textMatrix
                    let position = context.textPosition
                    context.configureGlyphs(smooth: smooth || abs(context.userSpaceToDeviceSpaceTransform.d) == 1)
                    context.translateBy(x: line.origin.x, y: line.origin.y)
                    context.scaleBy(x: 1, y: -1)
                    context.textMatrix = .identity
                    context.textPosition = .zero
                    line.draw(in: context)
                    context.textMatrix = matrix
                    context.textPosition = position
                    context.restoreGState()
                case let .asset(element, box, theme):
                    if partial && !context.boundingBoxOfClipPath.intersects(box) { continue }
                    let style = element.style
                    let image: CGImage
                    if let input = theme.contextImages?[style.image] {
                        let source = style.linearGray ? LoomLinearGray.image(input) : input
                        if let color = ImageLayer.ownTint(element, theme: theme) {
                            guard let tinted = ImageLayer.tinted(source, color, grey: style.greyTint) else { continue }
                            image = tinted
                        } else { image = source }
                    } else {
                        let t = context.userSpaceToDeviceSpaceTransform
                        let scale = max(1, ceil(max(hypot(t.a, t.b), hypot(t.c, t.d)) * 4) / 4)
                        guard let resolved = ImageLayer.image(for: element, size: box.size, theme: theme, scale: scale) else { continue }
                        image = resolved
                    }
                    let mode = LoomImagePlacement(style.contentMode) ?? .fit
                    let scale = mode == .center ? theme.resolvedImageScale(fallback: 2) : 1
                    let size = CGSize(width: CGFloat(image.width) / scale, height: CGFloat(image.height) / scale)
                    context.drawUpright(image, in: mode.rect(of: size, in: box))
                case let .image(image, box, _):
                    context.drawUpright(image, in: box)
                default: break
                }
            }
        }
    }
}

private extension CGContext {
    func drawUpright(_ image: CGImage, in rect: CGRect) {
        saveGState()
        interpolationQuality = .high
        translateBy(x: rect.minX, y: rect.maxY)
        scaleBy(x: 1, y: -1)
        draw(image, in: CGRect(origin: .zero, size: rect.size))
        restoreGState()
    }
}
