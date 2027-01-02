import LoomCore
import LoomGeometry

extension LoomVariableBlur {
    typealias Fade = LoomVariableBlurMask.Fade

    private static let gradient = LoomVariableBlurMask.makeGradient(colorSpace: CGColorSpaceCreateDeviceRGB()) {
        CGColor(gray: 0, alpha: $0)
    }

    static func maskImage(height: CGFloat, edgeSize: CGFloat, fade: Fade, maskHeight: CGFloat, pixelWidth: Int, pixelHeight: Int) -> CGImage? {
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

    func update(size: CGSize, radius: CGFloat, edgeSize: CGFloat, changes: UInt8, backdropScale: CGFloat, maskHeight: CGFloat, width: Int, rows: Int) {
        if (layer.value(forKey: "scale") as? CGFloat) != backdropScale {
            layer.setValue(backdropScale, forKey: "scale")
        }
        if changes & 4 != 0 {
            let image = Self.maskImage(height: size.height, edgeSize: edgeSize, fade: changes & 1 != 0 ? .top : .bottom,
                                       maskHeight: maskHeight, pixelWidth: width, pixelHeight: rows)
            updateMask(image, radius: radius)
        }
        let rect = CGRect(origin: .zero, size: size)
        layer.bounds = rect
        maskSource?.bounds = rect
    }
}

extension LoomEffectHost {
    func applyVariableBlur(_ l: LoomLayer, _ reader: inout LoomRustReader) -> Bool {
        guard let radius = reader.double(), let edge = reader.double(), let changes = reader.byte(),
              let scale = reader.double(), let height = reader.double(), let width = reader.count(), let rows = reader.count() else { return false }
        let current = l.surface?.variableBlur
        let replace = changes & 2 != 0 || current?.layer.superlayer !== l
        if replace { current?.layer.removeFromSuperlayer() }
        guard let blur = replace ? LoomVariableBlur(radius: radius) : current else { return true }
        if replace {
            l.surfaceIfNeeded().variableBlur = blur
            l.insertSublayer(blur.layer, at: 0)
        }
        blur.update(size: l.bounds.size, radius: radius, edgeSize: edge, changes: replace ? changes | 4 : changes,
                    backdropScale: scale, maskHeight: height, width: width, rows: rows)
        return true
    }

    func applyDisplacement(_ l: LoomLayer, amount: CGFloat, blur: CGFloat, changes: UInt8) {
        let current = l.surface?.displacement
        guard let lens = current ?? LoomBackdropDisplacement(delegate: LoomActionlessDelegate.shared) else { return }
        if current == nil { l.surfaceIfNeeded().displacement = lens }
        lens.update(on: l, amount: amount, blur: blur, scale: scale, changes: current == nil ? 3 : changes)
    }

    func removeDisplacement(_ l: LoomLayer) {
        guard let lens = l.surface?.displacement else { return }
        lens.remove(from: l)
        l.surface?.displacement = nil
    }
}
