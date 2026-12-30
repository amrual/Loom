import CLoomBridge
import Foundation
import LoomCore
import LoomGeometry

public final class LoomMenuShadowLayer: CALayer {
    public static let inset = LoomMenuPlacement.shadowInset

    private let shadow = CALayer()
    private let cutout = CAShapeLayer()

    public init(radius: CGFloat, opacity: Float, drop: CGFloat = 0) {
        super.init()
        shadow.shadowColor = CGColor(gray: 0, alpha: 1)
        shadow.shadowOpacity = opacity
        shadow.shadowRadius = radius
        shadow.shadowOffset = CGSize(width: 0, height: drop)
        cutout.fillRule = .evenOdd
        mask = cutout
        addSublayer(shadow)
    }

    public override init(layer: Any) {
        super.init(layer: layer)
    }

    public required init?(coder: NSCoder) { nil }

    fileprivate func unfold(_ player: LoomMenuPlayer, in shape: CGRect, radius: CGFloat) {
        let outline = { (frame: LoomMenuFrame) in CGPath.rounded(frame.rect.tokenRect.offsetBy(dx: -shape.minX, dy: -shape.minY), radius) }
        let area = cutout.bounds, origin = shadow.frame.origin
        player.play("shadowPath", on: shadow, as: "unfold", outline)
        player.play("path", on: cutout, as: "unfold") { frame in
            let path = CGMutablePath()
            path.addRect(area)
            path.addPath(outline(frame), transform: CGAffineTransform(translationX: origin.x, y: origin.y))
            return path
        }
    }

    public func update(roundedRect shape: CGRect, cornerRadius: CGFloat) {
        update(shape: .rounded(shape, cornerRadius), in: shape)
    }

    public func update(shape: CGPath, in bounds: CGRect) {
        let inset = LoomMenuShadowLayer.inset
        LoomLayerTransaction.begin(animated: false)
        frame = bounds.insetBy(dx: -inset, dy: -inset)
        cutout.frame = self.bounds
        let path = CGMutablePath()
        path.addRect(self.bounds)
        path.addPath(shape, transform: CGAffineTransform(translationX: inset - bounds.minX, y: inset - bounds.minY))
        cutout.path = path
        shadow.frame = CGRect(x: inset, y: inset, width: bounds.width, height: bounds.height)
        shadow.shadowPath = shape.copy(using: [CGAffineTransform(translationX: -bounds.minX, y: -bounds.minY)])
        LoomLayerTransaction.commit()
    }
}

extension CGPath {
    fileprivate static func rounded(_ rect: CGRect, _ radius: CGFloat) -> CGPath {
        let corner = min(radius, rect.width / 2, rect.height / 2)
        return CGPath(roundedRect: rect, cornerWidth: corner, cornerHeight: corner, transform: nil)
    }
}

struct LoomMenuPlayer {
    let grown: LoomMenuGrown
    private let frames: [LoomMenuFrame], times: [NSNumber]

    init(_ growth: LoomMenuGrowth, _ reveal: [UInt8] = []) {
        let (grown, frames) = growth.frames(reveal)
        (self.grown, self.frames, times) = (grown, frames, frames.map { NSNumber(value: $0.fraction) })
    }

    fileprivate func play(_ path: String, on layer: CALayer, as key: String, _ value: (LoomMenuFrame) -> Any) {
        let animation = CAKeyframeAnimation(path, values: frames.map(value), times: times, seconds: grown.seconds)
        animation.fillMode = .forwards
        layer.add(animation, forKey: key)
    }

    func grow(_ layer: CALayer, scale: String = "bubbleScale", opacity: String = "bubbleAlpha", parts: [CALayer] = [], hairline: CALayer? = nil) {
        LoomLayerTransaction.begin(animated: false)
        defer { LoomLayerTransaction.commit() }
        play("transform", on: layer, as: scale) { NSValue(caTransform3D: LoomPluginLayerPose.scale(x: $0.scale, y: $0.scale, movedBy: CGPoint(x: $0.x, y: $0.y))) }
        play("opacity", on: layer, as: opacity) { NSNumber(value: $0.opacity) }
        guard grown.morphs else { return }
        for part in parts + [layer] {
            part.cornerRadius = layer.cornerRadius
            play("cornerRadius", on: part, as: "bubbleCorner") { NSNumber(value: $0.radius) }
        }
        if let hairline { play("cornerRadius", on: hairline, as: "bubbleCorner") { NSNumber(value: $0.outer) } }
    }

    func unfold(_ layer: CALayer, shadow: LoomMenuShadowLayer?, shape: CGRect, radius: CGFloat, fill: CGColor?, targets: [(layer: CALayer, size: CGSize, local: (CGRect) -> CGRect)]) {
        guard let last = frames.last else { return }
        var targets = targets, masks: [(CALayer, CAShapeLayer)] = [], veil: CAGradientLayer?
        LoomLayerTransaction.begin(animated: false)
        if grown.band > 0, let fill {
            let gradient = CAGradientLayer()
            gradient.frame = shape
            gradient.colors = [fill.copy(alpha: 0) ?? fill, fill]
            (gradient.startPoint, gradient.endPoint) = (CGPoint(x: 0.5, y: last.fadeStart), CGPoint(x: 0.5, y: last.fadeEnd))
            play("startPoint", on: gradient, as: "unfoldFade") { NSValue(point: CGPoint(x: 0.5, y: $0.fadeStart)) }
            play("endPoint", on: gradient, as: "unfoldFadeEnd") { NSValue(point: CGPoint(x: 0.5, y: $0.fadeEnd)) }
            layer.addSublayer(gradient)
            targets.append((gradient, shape.size, { $0.offsetBy(dx: -shape.minX, dy: -shape.minY) }))
            veil = gradient
        }
        CATransaction.setCompletionBlock {
            veil?.removeFromSuperlayer()
            for (target, mask) in masks where target.mask === mask { target.mask = nil }
        }
        for (target, size, local) in targets where target.mask == nil {
            let mask = CAShapeLayer()
            mask.frame = CGRect(origin: .zero, size: size)
            mask.fillColor = CGColor(gray: 0, alpha: 1)
            mask.path = .rounded(local(last.rect.tokenRect), radius)
            play("path", on: mask, as: "unfold") { CGPath.rounded(local($0.rect.tokenRect), radius) }
            target.mask = mask
            masks.append((target, mask))
        }
        play("opacity", on: layer, as: "bubbleAlpha") { NSNumber(value: $0.opacity) }
        shadow?.unfold(self, in: shape, radius: radius)
        LoomLayerTransaction.commit()
    }
}
