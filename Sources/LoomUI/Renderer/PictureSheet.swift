import CLoomHost
import Foundation

public final class PictureSheet {
    public enum Result {
        case failed, unchanged
        case drawn(width: Int, height: Int, rgba: [UInt8])
    }

    private static var last: UInt32 = 0
    private let id: UInt32

    public init() {
        Self.last &+= 1
        id = Self.last
    }

    deinit { loom_panel_close(id) }

    public func draw(_ size: CGSize, scale: Double, _ paint: (Canvas) -> Void) -> Result {
        loom_panel_begin(Float(size.width), Float(size.height))
        paint(Canvas())
        let made = loom_panel_end(id, Float(scale))
        guard made.state != 0 else { return .failed }
        guard made.state == 2 else { return .unchanged }
        let width = Int(made.width), height = Int(made.height)
        var rgba = [UInt8](repeating: 0, count: width * height * 4)
        return loom_panel_copy(id, &rgba, rgba.count) ? .drawn(width: width, height: height, rgba: rgba) : .failed
    }
}
