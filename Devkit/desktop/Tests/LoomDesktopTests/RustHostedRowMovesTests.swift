#if os(Linux) || os(Windows)
import LoomCompiler
import LoomCore
@testable import LoomDesktop
@testable import LoomRenderer
import XCTest

final class RustHostedRowMovesTests: XCTestCase {
    private var reference = HostedFrames()
    private let size = CGSize(width: 200, height: 240)
    private let source = """
    state rows = [1, 2, 3, 4]
    state head = 0
    ZStack(alignment: .topLeading) {
        VStack(alignment: .leading, spacing: 4) {
            Rect().frame(width: 10, height: head)
            for row in rows key row {
                HStack(spacing: 6) {
                    ZStack { }.frame(width: 30, height: 20).background("#c0\\(row + 10)20").id("part-\\(row)")
                    ZStack { }.frame(width: 60, height: 12).background("#10\\(row + 10)a0").cornerRadius(row == 3 ? 0 : 6)
                }.padding(5).background(row % 2 == 0 ? "#50\\(row + 10)40" : "#00000000").opacity(row == 2 ? 0.6 : 1).id("row-\\(row)")
            }
        }
    }.fillWidth().fillHeight().background("#ffffff")
    """

    private let steps = ["slide", "wait 0.1", "wait 0.1", "again", "wait 0.1", "part", "wait 0.2", "wait 0.4", "cut", "wait 0.1", "wait 0.2", "wait 0.2", "leave", "wait 0.1", "wait 0.1", "back", "wait 0.1", "wait 0.5"]

    private func picture(after count: Int) throws -> Data {
        let screen = try Screen(document: LoomCompiler.compile(source), title: "", size: size, state: [:])
        screen.clock.uptime = { 0 }
        var time = 1.0, ghost: AnyObject?, frame = CGRect.zero
        func element(_ id: String) throws -> Element { try LoomDesktopTests.element(screen, id) }
        func move(_ id: String, by offset: CGPoint?, fades: Bool = false, from height: CGFloat? = nil, _ curve: String) throws {
            screen.moveRow(try element(id), by: offset, fades: fades, from: height, duration: 0.4, curve: curve)
        }
        func act(_ step: String) throws {
            time += step.hasPrefix("wait") ? Double(step.dropFirst(5))! : 0.001
            switch step {
            case "slide":
                try move("row-1", by: CGPoint(x: 0, y: 60), "easeInOut")
                try move("row-3", by: CGPoint(x: 12, y: -40), fades: true, "linear")
            case "again": try move("row-1", by: CGPoint(x: 0, y: -30.5), fades: true, "easeOut")
            case "part": try move("part-1", by: CGPoint(x: -5, y: 0), "linear")
            case "cut": try move("row-2", by: CGPoint(x: 0, y: 20), from: 8, "easeInOut")
            case "leave":
                let row = try element("row-3")
                (ghost, frame) = (screen.ghost(of: row), screen.shownFrame(of: row).frame)
                screen.runtime.set("rows", .list([.int(1), .int(2), .int(4)]))
                screen.relayout()
                screen.removeGhosts([1, 2, 4])
                try move("row-4", by: CGPoint(x: 0, y: 34), "easeInOut")
                screen.fade(try XCTUnwrap(ghost), as: 3, in: frame, duration: 0.4)
            case "back":
                screen.runtime.set("rows", .list([.int(1), .int(2), .int(3), .int(4)]))
                screen.relayout()
                screen.removeGhosts([1, 2, 3, 4])
                try move("row-4", by: CGPoint(x: 0, y: -34), "easeInOut")
            default: break
            }
        }
        return try captureData(size, 1, frame: { screen.frame(self.size, scale: $0, time: time) }, step: { at in
            XCTAssertTrue(screen.drawsRustPage, "\(at)")
            guard at < count else { return false }
            do { try act(self.steps[at]) } catch { XCTFail("\(at) \(error)") }
            return true
        })
    }

    func testMovedRowsAreDrawnAsInSwift() throws {
        for (at, step) in steps.enumerated() {
            let recorded = try reference.next(name).picture
            XCTAssertEqual(try picture(after: at + 1), recorded, "\(at) \(step)")
        }
    }
}
#endif
