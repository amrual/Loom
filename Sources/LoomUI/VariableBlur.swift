import LoomCore
import LoomGeometry

extension LoomVariableBlur {
    typealias Fade = LoomVariableBlurMask.Fade

    struct MaskKey: Equatable {
        let height: CGFloat
        let edgeSize: CGFloat
        let fade: Fade
        let scale: CGFloat
    }

    private static let gradient = LoomVariableBlurMask.makeGradient(colorSpace: CGColorSpaceCreateDeviceRGB()) {
        CGColor(gray: 0, alpha: $0)
    }

    static func maskImage(height: CGFloat, edgeSize: CGFloat, fade: Fade, scale: CGFloat) -> CGImage? {
        let maskHeight = LoomVariableBlurMask.maskHeight(for: height)
        let (pixelWidth, pixelHeight) = LoomVariableBlurPlan.pixelDimensions(maskHeight: maskHeight, scale: scale)
        guard let ctx = CGContext(data: nil, width: pixelWidth, height: pixelHeight, bitsPerComponent: 8, bytesPerRow: LoomBitmap.rowBytes(pixelWidth), space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: LoomBitmap.bgra) else { return nil }
        ctx.scaleBy(x: CGFloat(pixelWidth), y: CGFloat(pixelHeight) / maskHeight)
        ctx.translateBy(x: 0, y: maskHeight)
        ctx.scaleBy(x: 1, y: -1)
        let size = CGSize(width: 1, height: maskHeight)
        LoomVariableBlurMask.draw(in: ctx, size: size, height: height, edgeSize: edgeSize, fade: fade, gradient: gradient, solidColor: CGColor(gray: 0, alpha: 1))
        return ctx.makeImage()
    }

    convenience init?(radius: CGFloat) {
        self.init(radius: radius, delegate: LoomActionlessDelegate.shared)
    }

    func update(size: CGSize, edgeSize: CGFloat, fade: Fade, scale: CGFloat) {
        let backdropScale = LoomVariableBlurPlan.backdropScale(captureDensity: LoomVariableBlurMask.captureDensity, scale: scale)
        if (layer.value(forKey: "scale") as? CGFloat) != backdropScale {
            layer.setValue(backdropScale, forKey: "scale")
        }
        let key = MaskKey(height: size.height, edgeSize: LoomVariableBlurPlan.clampedEdgeSize(requested: edgeSize, height: size.height), fade: fade, scale: scale)
        updateMask(key) {
            LoomVariableBlur.maskImage(height: key.height, edgeSize: key.edgeSize, fade: fade, scale: scale)
        }
        let rect = CGRect(origin: .zero, size: size)
        for l in [layer, maskSource].compactMap({ $0 }) where l.bounds != rect {
            l.bounds = rect
        }
        if layer.position != .zero { layer.position = .zero }
        if let maskSource, maskSource.position != .zero { maskSource.position = .zero }
    }
}

extension LoomEffectHost {
    func applyVariableBlur(_ l: LoomLayer, _ v: Value) {
        guard LoomVariableBlurPlan.isVariableBlur(material: LoomSurfaceValues.field(v, "material")?.text) else {
            guard let current = l.surface?.variableBlur else { return }
            current.layer.removeFromSuperlayer()
            l.surface?.variableBlur = nil
            return
        }
        let existing = l.sublayers?.first { $0.name == LoomVariableBlur.layerName }
        let radius = LoomVariableBlurPlan.clampedRadius(requested: LoomSurfaceValues.number(v, "blur", "radius", default: 1), limit: LoomLimits.of(trust).blur)
        let blur: LoomVariableBlur
        if let current = l.surface?.variableBlur, current.radius == radius, current.layer === existing {
            blur = current
        } else {
            existing?.removeFromSuperlayer()
            guard let created = LoomVariableBlur(radius: radius) else { return }
            blur = created
            l.surfaceIfNeeded().variableBlur = created
            l.insertSublayer(created.layer, at: 0)
        }
        let fade: LoomVariableBlur.Fade = LoomVariableBlurPlan.isTopFade(fade: LoomSurfaceValues.field(v, "fade")?.text) ? .top : .bottom
        let edgeSize = LoomSurfaceValues.number(v, "edgeSize", default: l.bounds.height)
        blur.update(size: l.bounds.size, edgeSize: edgeSize, fade: fade, scale: scale)
    }

    func applyDisplacement(_ l: LoomLayer, _ backdrop: Value) {
        guard let plan = LoomDisplacementPlan(backdrop, limit: LoomLimits.of(trust).blur) else {
            removeDisplacement(l)
            return
        }
        guard let lens = l.surface?.displacement ?? LoomBackdropDisplacement(delegate: LoomActionlessDelegate.shared) else { return }
        if l.surface?.displacement == nil {
            l.surfaceIfNeeded().displacement = lens
        }
        lens.update(on: l, amount: plan.amount, blur: plan.blur, scale: scale)
    }

    func removeDisplacement(_ l: LoomLayer) {
        guard let lens = l.surface?.displacement else { return }
        lens.remove(from: l)
        l.surface?.displacement = nil
    }
}
