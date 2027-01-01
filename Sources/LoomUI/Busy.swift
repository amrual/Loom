import Foundation
import LoomCore

extension LoomPlatformView {
    public static var busyAnnouncementDelay: Double = 0.25
}

extension LoomView {
    package func isBusy(_ e: Element) -> Bool { runtime.hasBusy && (rustPage?.isBusy(e) ?? e.isInBusySubtree) }

    public var hasBusyElement: Bool { rustPage?.isLive == true ? rustPage?.hasBusy == true : runtime.handle?.motion.map { $0.flags & 2 != 0 } == true }

}

protocol LoomBusyHost: AnyObject {
    var runtime: LoomRustSession { get }
    var window: LoomPlatformWindow? { get }
    var hasBusyElement: Bool { get }
    var busyAnnouncement: LoomBusyAnnouncement { get set }
    var busyAnnouncer: ((String) -> Void)? { get set }
}

extension LoomView: LoomBusyHost {}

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
