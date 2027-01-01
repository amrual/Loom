import Foundation
import LoomCore

extension Painter {
    var pressLook: Element? {
        guard let pressed, pressed !== leftPress else { return nil }
        return pressed
    }
}
