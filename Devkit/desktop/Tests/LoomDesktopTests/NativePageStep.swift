import CLoomHost
@testable import LoomCore
@testable import LoomRenderer
import XCTest

extension PaintStage {
    func nativePageStep() throws -> (Double) -> Double? {
        let page = try XCTUnwrap(screen.hostedPage), surface = try XCTUnwrap(page.surface), handle = try XCTUnwrap(page.handle)
        let start = page.now, number = screen.frameNumber, timer = screen.document.has(.fireTimer)
        return { [screen] elapsed in
            let time = start + elapsed
            if timer { _ = page.observe([.string("timerWall"), .double(screen.painter.wall())]) }
            XCTAssertTrue(screen.runtime.render(surface.values(time), []))
            loom_host_page_begin_at(time, false, false, 0, false, false)
            XCTAssertTrue(loom_host_page_place(handle, Float(surface.size.width), Float(surface.size.height), Float(surface.scale), 0, 0, 1, 1, false, screen.paintsBackground ? screen.background.packed : 0, "", 0, 0, 0, 0, 0).success)
            XCTAssertEqual(screen.frameNumber, number)
            var reply = page.observe([.string("nextWake"), .double(time)])
            return reply?.double()
        }
    }
}
