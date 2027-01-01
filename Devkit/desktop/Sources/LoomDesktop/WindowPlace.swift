import CLoomHost
import Foundation
import LoomCore
import LoomRenderer

extension LoomWindowPlace {
    enum State: UInt32 { case normal, maximized, fullScreen }

    init(frame: CGRect, state: State = .normal) {
        self.init(state: state.rawValue, x: Float(frame.minX), y: Float(frame.minY), width: Float(frame.width), height: Float(frame.height))
    }

    var frame: CGRect { CGRect(x: Double(x), y: Double(y), width: Double(width), height: Double(height)) }
}

extension LoomWindowLimits {
    var hosted: LoomHostLimits {
        LoomHostLimits(least_width: Float(minimum.width), least_height: Float(minimum.height), most_width: Float(maximum.width), most_height: Float(maximum.height),
                       ratio_width: Float(aspectRatio.width), ratio_height: Float(aspectRatio.height))
    }
}

extension HostWindow {
    func start(at place: LoomWindowPlace?, minimumSize: CGSize?) {
        if let place { Desktop.placeWindow(id, place) }
        guard let minimumSize else { return }
        var limits = presented?.limits ?? LoomWindowLimits()
        limits.minimum = minimumSize
        Desktop.limit(id, limits)
    }

    func coverTitleBar(buttons: CGPoint) {
        loom_host_cover_title_bar(id, Float(buttons.x), Float(buttons.y))
        movesByBackground = true
    }

    func setFullScreen(_ wanted: Bool? = nil) {
        perform {
            guard loom_host_select_window(id) == id else { return Log.warn("window \(id) is not open yet") }
            Desktop.turnFullScreen(wanted)
        }
    }

    func stands(at corner: CGPoint) {
        stage?.window.origin = corner
    }

    func moved(to place: LoomWindowPlace) {
        guard self.place?.state != place.state || self.place?.frame != place.frame else { return }
        let old = self.place ?? place
        self.place = place
        if old.frame.size == place.frame.size { movedBySystem() }
        stage?.moved(fullScreen: place.state == LoomWindowPlace.State.fullScreen.rawValue)
    }
}

extension Desktop {
    static var turnFullScreen: (Bool?) -> Void = { loom_host_full_screen($0.map { $0 ? 1 : 0 } ?? 2) }
    static var placeWindow: (UInt32, LoomWindowPlace) -> Void = loom_host_place_window
    static var reframeWindow: (UInt32, LoomWindowPlace) -> Void = loom_host_reframe_window

}
