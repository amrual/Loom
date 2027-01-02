import CLoomBridge

final class LoomTexturePoolModel<Texture> {
    private var target = LoomPictureTarget()
    private var idle: [Texture] = []
    var bytes: Int { target.bytes }
    var created: Int { target.created }
    var idleCount: Int { idle.count }

    init(byteLimit: Int, idleLimit: Int) {
        target.limit = max(0, byteLimit)
        target.idleLimit = max(0, idleLimit)
    }

    deinit { if target.pool != 0 { _ = loom_bridge_free(target.pool) } }

    static func cost(width: Int, height: Int) -> Int { width * height * 4 }

    private func apply(_ action: UInt32, width: Int, height: Int) {
        target.action = action
        target.width = width
        target.height = height
        _ = loom_picture_layer_open(.init(), 1, false, &target, nil)
        if target.discard > 0 { idle.removeFirst(target.discard) }
    }

    func acquire(width: Int, height: Int, make: () -> Texture?) -> Texture? {
        apply(LOOM_TARGET_ACQUIRE, width: width, height: height)
        guard target.accepted else { return nil }
        if target.reuse > 0 { return idle.remove(at: target.reuse - 1) }
        if let made = make() { return made }
        apply(LOOM_TARGET_CANCEL, width: width, height: height)
        return nil
    }

    func release(_ textures: some Sequence<(Texture, Int, Int)>) {
        for (texture, width, height) in textures {
            idle.append(texture)
            apply(LOOM_TARGET_RETURN, width: width, height: height)
            if !target.accepted { idle.removeLast() }
        }
    }

    func drain() { apply(LOOM_TARGET_DRAIN, width: 0, height: 0) }
}
