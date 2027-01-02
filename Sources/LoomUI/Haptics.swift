import Foundation
import LoomBridge
import LoomCore

final class LoomHapticState {
    let budget: LoomHapticBudget
    let rules: LoomBridgeObject

    init?(budget: LoomHapticBudget) {
        guard let rules = LoomBridgeObject.open("haptics"),
              rules.tell([budget.actionSeconds.map(Value.double) ?? .null, .int(budget.callsPerAction), .int(budget.tapsPerSecond),
                          .int(budget.patternTaps), .double(budget.patternSeconds), .double(budget.minimumGapSeconds)])?.firstFlag == true else { return nil }
        self.budget = budget
        self.rules = rules
    }

    var refusedTaps: Int? {
        var reply = rules.tell([.string("refusedTaps")])
        return reply?.integer(8).map { Int(truncatingIfNeeded: $0) }
    }
}

public enum LoomHaptics {
    public static var performer: LoomHapticPerformer = LoomSystemHapticPerformer()
    public static var schedule: (Double, @escaping () -> Void) -> Void = { delay, work in
        DispatchQueue.main.asyncAfter(deadline: .now() + delay, execute: work)
    }
    public static var presentedOverride: Bool?

    static let installed: Void = {
        LoomStandardLibrary.pluginActions["haptic.tap"] = { args, call in
            (call.origin as? LoomMacPageView)?.playHaptics(args, pattern: false)
        }
        LoomStandardLibrary.pluginActions["haptic.pattern"] = { args, call in
            (call.origin as? LoomMacPageView)?.playHaptics(args, pattern: true)
        }
    }()
}

extension LoomMacPageView {
    public var hapticBudget: LoomHapticBudget {
        get { storedHapticBudget ?? LoomHapticBudget.of(trust) }
        set {
            storedHapticBudget = newValue
            hapticState = nil
        }
    }

    private var presentsHaptics: Bool {
        LoomHaptics.presentedOverride ?? (LoomApplicationFocus.isActive && loomIsVisible)
    }

    fileprivate func playHaptics(_ args: [Value], pattern: Bool) {
        guard presentsHaptics else { return }
        if hapticState?.budget != hapticBudget { hapticState = LoomHapticState(budget: hapticBudget) }
        let now = ProcessInfo.processInfo.systemUptime
        guard let state = hapticState,
              var reply = state.rules.tell([.bool(runtime.isHandlingDirectInput), .int(Int(truncatingIfNeeded: runtime.userActions)),
                                            .double(now - runtime.userActionUptime), .double(now), .bool(pattern), .list(args)]),
              let generation = reply.integer(8) else { return }
        while let index = reply.byte(), let drawn = reply.byte(), let delay = reply.double() {
            let kind = LoomHapticKind.allCases[Int(index)]
            if delay > 0 {
                LoomHaptics.schedule(delay) { [weak self, weak state] in
                    guard let self, let state, self.hapticState === state, self.presentsHaptics,
                          state.rules.tell([.int(Int(truncatingIfNeeded: generation)), .double(ProcessInfo.processInfo.systemUptime)])?.firstFlag == true else { return }
                    LoomHaptics.performer.perform(kind, timing: .now)
                }
            } else {
                LoomHaptics.performer.perform(kind, timing: drawn == 0 ? .now : .drawCompleted)
            }
        }
    }
}
