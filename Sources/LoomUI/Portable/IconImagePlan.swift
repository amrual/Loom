import CLoomBridge
import Foundation
import LoomGeometry

enum LoomIconDisplayStep: Equatable {
    case keep, relabel, redraw(opaque: Bool)

    init(width: Int, height: Int, bitsPerComponent: Int, isRGB: Bool, matchesDisplay: Bool, isOpaque: Bool,
         isDeviceRGB: @autoclosure () -> Bool, displayIsSRGB: @autoclosure () -> Bool) {
        guard isRGB, !matchesDisplay, bitsPerComponent == 8, width > 0, height > 0 else {
            self = .keep
            return
        }
        self = isDeviceRGB() && displayIsSRGB() ? .relabel : .redraw(opaque: isOpaque)
    }
}

enum LoomIconImagePlan {
    static func acceptsVectorSize(_ size: CGSize) -> Bool {
        var icon = LoomIconRequest()
        icon.size = (Double(size.width), Double(size.height))
        _ = loom_picture_layer_open(.init(), 1, false, nil, &icon)
        return icon.valid
    }
}
