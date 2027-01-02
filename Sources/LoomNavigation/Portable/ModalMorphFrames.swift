import CLoomBridge
import Foundation
import LoomCore
import LoomGeometry

package typealias ModalMorphStyle = LoomModalStyle

extension LoomModalStyle {
    package init(cornerRadius: CGFloat, controlCornerRadius: CGFloat, controlCorners: UInt, borderWidth: CGFloat, backgroundAlpha: CGFloat?, hasControl: Bool) {
        self.init(radius: cornerRadius, controlRadius: controlCornerRadius, border: borderWidth, alpha: Double(backgroundAlpha ?? 1),
                  shadow: NavigationLayout.shadowOpacity, corners: UInt8(truncatingIfNeeded: controlCorners), hasControl: hasControl)
    }
}

package typealias ModalMorphFrame = LoomModalFrame

extension LoomModalFrame {
    package var rect: CGRect { box.tokenRect }
    package var contentPosition: CGPoint { CGPoint(x: position.x, y: position.y) }
    package var landingOffset: CGPoint? { landed ? CGPoint(x: offset.x, y: offset.y) : nil }
    var controlSize: CGSize { CGSize(width: control.width, height: control.height) }
    var bounds: CGRect { CGRect(origin: .zero, size: rect.size) }
    package var controlPosition: CGPoint { CGPoint(x: rect.width / 2, y: rect.height / 2) }
    package var controlBounds: CGRect { CGRect(origin: .zero, size: controlSize) }

    func position(anchor: CGPoint) -> CGPoint {
        CGPoint(x: rect.minX + anchor.x * rect.width, y: rect.minY + anchor.y * rect.height)
    }

    static func displayedBounds(_ bounds: CGRect, layerSize: CGSize, anchor: CGPoint, transform t: CGAffineTransform) -> CGRect {
        let x = layerSize.width * (0.5 - anchor.x), y = layerSize.height * (0.5 - anchor.y)
        guard abs(t.b) < 0.001, abs(t.c) < 0.001, t.a > 0, t.d > 0,
              abs(t.a * x + t.c * y + t.tx - x) < 1, abs(t.b * x + t.d * y + t.ty - y) < 1 else { return bounds }
        let dx = bounds.width * (1 - t.a) / 2, dy = bounds.height * (1 - t.d) / 2
        return CGRect(x: bounds.minX + dx, y: bounds.minY + dy, width: bounds.width - 2 * dx, height: bounds.height - 2 * dy)
    }
}
