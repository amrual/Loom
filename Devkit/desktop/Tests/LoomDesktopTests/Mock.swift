import Foundation
@testable import LoomRenderer
@_spi(LoomDesktop) import LoomTools

typealias Scenario = LoomScenario

extension LoomScenario {
    var rightToLeft: Bool { direction == "rtl" }

    init(_ file: URL?, name: String?) throws {
        guard let file else {
            if let name { throw Failure("no mock file for scenario \(name)") }
            self.init()
            return
        }
        self = try LoomScenarioFile(desktopFile: file).resolve(name)
    }
}
