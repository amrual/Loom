import LoomCore
import LoomGeometry

struct LoomCaptureCanvas: Equatable {
    let width: Int
    let height: Int
    let scale: CGFloat

    init(width: Int, height: Int, scale: CGFloat) {
        self.width = width
        self.height = height
        self.scale = scale
    }

    init(covering size: CGSize, scale: CGFloat) {
        let pixels = LoomCaptureCanvasGeometry.pixelSize(boundsSize: size, scale: scale)
        self.init(width: pixels.width, height: pixels.height, scale: scale)
    }

    var frame: CGRect { LoomElementCapturePlan.canvasFrame(pixelWidth: width, pixelHeight: height) }
    var holder: CGRect { LoomCaptureCanvasGeometry.holderFrame(pixelWidth: width, pixelHeight: height, scale: scale) }
    var transform: CGAffineTransform { CGAffineTransform(a: scale, b: 0, c: 0, d: -scale, tx: 0, ty: CGFloat(height)) }

    func transform(for bounds: CGRect) -> CGAffineTransform {
        let offset = LoomElementCapturePlan.drawOriginOffset(bounds: bounds)
        return transform.translatedBy(x: offset.x, y: offset.y)
    }
}
