import Foundation
import LoomCore
@_spi(LoomTools) import LoomUI

extension LoomDeveloperSession {
    static func measureBudget(_ document: Document, open: () throws -> LoomDeveloperSession) throws -> [String: Any] {
        try autoreleasepool { _ = try open() }
        var scrolled = false
        let samples = try (0..<3).map { _ in
            try autoreleasepool { () throws -> [String: Double] in
                LoomProcessLoad.commitFrame()
                let memory = LoomProcessLoad.footprintKB(), cpu = LoomProcessLoad.cpuMilliseconds(), start = LoomHostClock.now
                let session = try open()
                LoomProcessLoad.commitFrame()
                let first = (LoomHostClock.now - start) * 1000
                var peak = LoomProcessLoad.footprintKB()
                try session.playScenario()
                var frames = [Double]()
                func frame(_ action: () throws -> Void) rethrows {
                    let begin = LoomHostClock.now
                    try action()
                    LoomProcessLoad.commitFrame()
                    frames.append((LoomHostClock.now - begin) * 1000)
                    peak = max(peak, LoomProcessLoad.footprintKB())
                }
                if let scroll = session.firstScrollable() {
                    scrolled = true
                    for step in 0..<12 { frame { session.scroll(scroll, by: step < 6 ? 37 : -37); session.update() } }
                }
                var next: LoomDeveloperSession?
                try frame { next = try open() }
                withExtendedLifetime(next) {}
                let cpuTime = max(0, LoomProcessLoad.cpuMilliseconds() - cpu)
                var values = ["cpuMs": cpuTime, "firstFrameMs": first, "prepareMs": session.prepareMs,
                              "frameMs": frames.max() ?? 0, "hitches": Double(frames.filter { $0 > 1000 / 60 }.count)]
                if memory > 0, peak > 0 { values["memoryMB"] = max(0, peak - memory) / 1024 }
                return values
            }
        }
        let request: [String: Any] = ["kind": document.meta["presentation"]?.asString ?? "screen", "samples": samples]
        var result: [String: Any]
        do {
            guard let report = try JSONSerialization.jsonObject(with: LoomToolRequest.run("budget", request)) as? [String: Any] else { throw LoomToolError("invalid budget report") }
            result = report
        } catch {
            result = ["passed": false, "regressions": [String(describing: error)]]
        }
        result["scroll"] = scrolled
        result["switch"] = "reopen"
        return result
    }
}
