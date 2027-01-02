import Foundation
import LoomCore

extension LoomPlatformView {
    public static var busyAnnouncementDelay: Double = 0.25
}

protocol LoomBusyHost: AnyObject {
    var runtime: LoomRustSession { get }
    var window: LoomPlatformWindow? { get }
    var hasBusyElement: Bool { get }
    var busyAnnouncement: LoomBusyAnnouncement { get set }
    var busyAnnouncer: ((String) -> Void)? { get set }
}

extension LoomBusyHost {
    func syncBusyAnnouncement() {
        switch busyAnnouncement.update(busy: hasBusyElement, generation: runtime.busyGeneration) {
        case let .schedule(generation):
            DispatchQueue.main.asyncAfter(deadline: .now() + LoomPlatformView.busyAnnouncementDelay) { [weak self] in
                guard let self, self.busyAnnouncement.beginSpeaking(generation) else { return }
                self.announceBusy(LoomPlatformView.busyLoadingText)
            }
        case .done:
            announceBusyDone()
        case .none:
            break
        }
    }
}
