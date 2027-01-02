import Foundation
import LoomCore

extension LoomImageNames {
    static func drop(_ name: String) {
        ImageLayer.forget([name])
    }

    static func letGo(_ names: Set<String>) { ImageLayer.forget(names) }

    static func refresh(_ names: Set<String>) {
        LoomRustSession.pages.forEach { $0.resourcesChanged() }
        ImageLayer.forget(names)
        let pages = LoomRustSession.owners.compactMap { $0 as? LoomMacPageView }
        guard !pages.isEmpty else { return }
        LoomFrameCommit.deliver {
            pages.forEach { $0.repaintPictures(names) }
        }
    }
}

extension ImageLayer {
    static func forget(_ names: Set<String>) {
        if names.count == 1, let name = names.first {
            cache.remove { $0.name == name }
            placeholders.remove { $0.name == name }
        } else {
            cache.remove { names.contains($0.name) }
            placeholders.remove { names.contains($0.name) }
        }
        for name in names { themedNames[name] = nil }
    }
}
