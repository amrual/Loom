import CLoomBridge
import Foundation
import LoomCore
import LoomUI

public protocol LoomAudioHost: AnyObject {
    var trust: LoomTrust { get }
    var runtime: LoomRustSession { get }
    var sounds: LoomAudioAssetSource? { get }
    var loomIsVisible: Bool { get }
}

public enum LoomAudio {
    public static var muted = false
    public static var soundLoader: ((_ name: String, _ completion: @escaping (Data?) -> Void) -> Void)?

    public static func install() {
        LoomStandardLibrary.scopedPluginQueries["audio.source"] = { args, view in
            guard let view = view as? LoomAudioHost, let session = args.first?.asInt.map(UInt64.init) else { return .null }
            let follower = AudioFollower.of(session, view)
            let source = view.sounds, isAllowed = follower.isAllowed
            if isAllowed, args.count == 3, let name = args[1].asString, let ticket = args[2].asInt {
                give(name, to: UInt64(ticket), from: view)
            }
            wakeCard()
            return .list([.bool(isAllowed), source.map { .string($0.audioAssetScope) } ?? .null])
        }
        wakeCard()
    }

    fileprivate static func wakeCard() {
        #if !LOOM_PORTABLE
        SoundCard.shared?.wake()
        #endif
    }

    private static func give(_ name: String, to ticket: UInt64, from view: LoomAudioHost) {
        let send = { (data: Data?) in
            let bytes = [UInt8](data ?? Data())
            _ = loom_mixer_clip(ticket, bytes, bytes.count)
        }
        if let source = view.sounds {
            source.loadAudioPayload(named: name, send)
        } else {
            guard view.trust == .app, let soundLoader else { return send(nil) }
            soundLoader(name, send)
        }
    }
}

private final class AudioFollower: LoomStepFollower {
    private let session: UInt64
    private weak var view: LoomAudioHost?
    private weak var source: LoomAudioAssetSource?
    private var hasSource = false
    private var wasVisible = true
    private var timer: DispatchSourceTimer?
    private(set) var isAllowed = false

    private init(_ session: UInt64, _ view: LoomAudioHost) {
        (self.session, self.view, wasVisible) = (session, view, view.loomIsVisible || (view as? LoomFramePlayback)?.playbackActive == false)
        _ = look()
    }
    deinit { timer?.cancel() }

    static func of(_ session: UInt64, _ view: LoomAudioHost) -> AudioFollower {
        let follower = (view.runtime.stepFollower as? AudioFollower).flatMap { $0.session == session ? $0 : nil } ?? AudioFollower(session, view)
        view.runtime.stepFollower = follower
        follower.willStep()
        follower.start()
        return follower
    }

    func willStep() {
        let changed = look(), visible = view?.loomIsVisible ?? false
        guard changed || visible != wasVisible else { return }
        if tell(isChanged: changed) {
            wasVisible = visible
            if view != nil { start(); LoomAudio.wakeCard() }
        } else if visible {
            wasVisible = true
        }
    }

    private func look() -> Bool {
        guard let view else { return false }
        let next = view.sounds, allowed = !LoomAudio.muted && next?.audioAllowed ?? true
        guard next !== source || (next != nil) != hasSource || allowed != isAllowed else { return false }
        (source, hasSource, isAllowed) = (next, next != nil, allowed)
        return true
    }

    private func tell(isChanged: Bool) -> Bool {
        LoomRustReader.observe(session, [.string("pageAudio"), .bool(isChanged), .bool(isAllowed), .bool(view?.loomIsVisible ?? false)])?.firstFlag == true
    }

    private func start() {
        guard timer == nil else { return }
        let timer = DispatchSource.makeTimerSource(queue: .main)
        timer.setEventHandler { [weak self] in self?.check() }
        timer.schedule(deadline: .now() + 0.25, repeating: 0.25, leeway: .milliseconds(25))
        timer.resume(); self.timer = timer
    }

    private func check() {
        let visible = view?.loomIsVisible ?? false
        if tell(isChanged: look()) {
            wasVisible = visible
            if view != nil { return LoomAudio.wakeCard() }
        }
        timer?.cancel(); timer = nil
    }
}
