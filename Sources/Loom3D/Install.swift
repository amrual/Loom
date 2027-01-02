import Foundation
import LoomCore
import LoomUI

public extension Loom3D {
    private static var installed = false

    static func install() {
        guard !installed else { return }
        installed = true
        LoomPlugins.sceneModel = { name, complete in
            guard let load = Loom3D.modelLoader else { return complete(nil) }
            load(name, complete)
        }
        for function in LoomStandardLibrary.g3d.functions where function.kind == .action {
            LoomStandardLibrary.pluginActions[function.name] = { _, call in
                guard let view = call.origin as? LoomMacPageView, view.runtime.document.uses(.scene3d) else { return }
                view.resourcesChanged()
            }
        }
    }
}
