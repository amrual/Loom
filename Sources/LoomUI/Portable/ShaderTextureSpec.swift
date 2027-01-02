import CLoomBridge

package final class LoomTextureReservation {
    private let id: UInt64

    static var allocated: Int {
        var target = LoomPictureTarget()
        target.action = LOOM_TARGET_USAGE
        _ = loom_picture_layer_open(.init(), 1, false, &target, nil)
        return target.bytes
    }

    package init?(width: Int, height: Int, mipmapped: Bool = false) {
        var target = LoomPictureTarget()
        target.width = width
        target.height = height
        target.action = mipmapped ? LOOM_TARGET_MIPMAP : LOOM_TARGET_RESERVE
        id = loom_picture_layer_open(.init(), 1, false, &target, nil).answer.id
        guard id != 0 else { return nil }
    }

    deinit { _ = loom_bridge_free(id) }
}
