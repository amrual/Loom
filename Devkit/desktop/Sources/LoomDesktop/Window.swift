import CLoomHost
import Foundation
import LoomCore
import LoomRenderer
import LoomUI

enum Desktop {
    static var retitle: (String) -> Void = { loom_host_title($0) }
    static var shield: (Bool) -> Void = { loom_host_shield($0) }
    static var signal: () -> Void = { loom_host_signal() }
    #if os(Android)
    static var leave: (() -> Void)? = { loom_android_leave() }
    #else
    static var leave: (() -> Void)?
    #endif
    static var move: (UInt32) -> Void = { loom_host_move_window($0) }
    static var drag: () -> Void = { loom_host_drag_window() }
    static var stayOnTop: (UInt32, Bool) -> Void = { loom_host_stay_on_top($0, $1) }
    static var limit: (UInt32, LoomWindowLimits) -> Void = { loom_host_limit_window($0, $1.hosted) }
    static var running: (@escaping () -> Bool) -> Bool = { $0() }
    static var steps: [Options.Step] = []
    static var element: String?
    static var tree: URL?
    static var ahead: Double {
        get { RenderWindows.ahead }
        set { RenderWindows.ahead = newValue }
    }
    private static let gameFrame = 1.0 / 60
    private static var shownAt = 0.0
    static var nextFrame: Double?
    private static var playsUntil: Double?
    static var drawsFrames: Bool {
        get { RenderWindows.drawsFrames }
        set { RenderWindows.drawsFrames = newValue }
    }
    static var pause: ((Double) -> Void)?
    static var problem: Error?

    static func beginShot() { Shot.begin(drivesTimers: pause == nil) }

    static func now(at hostTime: Double) -> Double {
        let hostTime = Shot.start == nil ? hostTime : 0
        if let nextFrame { ahead = nextFrame - hostTime }
        nextFrame = nil
        shownAt = hostTime + ahead
        return shownAt
    }

    @discardableResult static func wait(_ seconds: Double, at index: Int) -> Double {
        let end = playsUntil ?? shownAt + seconds
        if screen?.playsGame == true, end - shownAt > gameFrame {
            (playsUntil, shownAt) = (end, shownAt + gameFrame)
            nextFrame = shownAt
            steps.insert(.wait(seconds), at: index + 1)
            return gameFrame
        } else if playsUntil != nil {
            let rest = end - shownAt
            (playsUntil, shownAt, nextFrame) = (nil, end, end)
            return rest
        } else {
            ahead += seconds
            return seconds
        }
    }

    static func run(_ screen: Screen, _ options: Options) throws -> Bool {
        Desktop.screen = screen
        steps = options.steps
        element = options.element
        tree = options.tree
        let width = Float(screen.initialSize.width), height = Float(screen.initialSize.height)
        followWindows()
        if options.shot != nil, Shot.start == nil { Shot.begin(at: LoomHostClock.now, date: Date().timeIntervalSince1970, drivesTimers: pause == nil) }
        GlassHost.capturing = options.shot != nil
        defer { Shot.end() }
        if let page = main.lead() { loom_host_open_window(0, screen.title, width, height, false, false, page) }
        if let shot = options.shot {
            #if LOOM_CAPTURE
            problem = nil
            let captured = loom_host_capture(shot, width, height, Float(options.scale), { _, _, _, _ in }) { index in
                deliverReplies()
                guard Int(index) < Desktop.steps.count else {
                    let extra = Int(index) - Desktop.steps.count
                    if extra < 16, Desktop.stage?.awaitsPictures() == true || extra == 0 && index > 0 { return 0 }
                    saveTree()
                    cutPicture()
                    return -1
                }
                let step = Desktop.steps[Int(index)]
                return max(0, perform(step, at: Int(index)))
            }
            if let problem { throw problem }
            return captured
            #else
            throw Failure("this build cannot capture \(shot)")
            #endif
        } else {
            let title = screen.title
            let file = options.hasExplicitSize ? nil : options.place
            if file != nil { main.place = nil }
            main.start(at: nil, minimumSize: options.minimumSize)
            drivesFrames = true
            defer { drivesFrames = false }
            return running {
                #if os(Windows)
                defer { loom_host_hold_main_queue(true) }
                #endif
                return loom_host_run(title, width, height, file?.path ?? "")
            }
        }
    }
}

private func stageTypes(_ kind: UInt32, session: UInt32 = 0, range: Range<Int>? = nil, text: String, selected: Range<Int>? = nil, physical: UInt32) -> Bool {
    letterOffered(kind, text, physical: physical) || Desktop.stage?.menuTakesText(kind, text) == true
        || Desktop.stage?.takesText(kind, session: session, range: range, text: text, selected: selected, physical: physical) == true
}

private func takesOfferedKey(_ turn: UInt8, _ name: String, modifiers: UInt32) -> Bool {
    guard let stage = Desktop.stage else { return false }
    switch turn {
    case 0:
        defer { stage.forgetOfferedKey() }
        if name == "enter", Desktop.dropsReturn(isRepeat: modifiers & 32 != 0) { return true }
        if stage.menuTakesKey(name, modifiers: modifiers) { return true }
        return name == "menu" ? modifiers & 32 == 0 && stage.openFocusedMenu() : stage.offersKey(name, modifiers: modifiers)
    case 1:
        if stage.takesKey(name, modifiers: modifiers) || stage.passesKey(name, modifiers: modifiers) { return true }
        guard name == "[" && modifiers & 28 == 16 && !stage.isWriting || name == "left" && modifiers & 30 == 4 && !stage.screen.editing && !stage.isTyping else { return false }
        goBack()
        return true
    default:
        stage.changesModifiers(to: modifiers)
        return false
    }
}

func goBack() {
    guard LoomHostPointerButtons.pressed == 0, Desktop.screen?.isComposingText != true, let stage = Desktop.stage, !stage.isComposingText else { return }
    if stage.takesBackAsEscape {
        _ = takesOfferedKey(1, "escape", modifiers: 0)
    } else {
        _ = stage.goBack()
    }
}

private func stageTakesMouse(_ kind: UInt32, _ p: CGPoint, button: UInt32, clicks: UInt32, modifiers: UInt32) -> Bool {
    let taken = Desktop.stage?.takesMouse(kind, p, button: button, clicks: clicks, modifiers: modifiers) == true
    if button == 2 { Desktop.window.tookWheelPress = kind == 1 && (taken || Desktop.screen?.showsMenu == true) }
    return taken
}

private func namedCursor(at p: CGPoint) -> String? {
    guard let hit = Desktop.stage?.window.root.hitTest(p) else { return nil }
    let views = sequence(first: hit, next: { $0.superview }).lazy.compactMap { $0 as? LoomView }
    return views.first { $0.pointerCursor != nil }.flatMap { $0.pointerCursor?($0.convert(p, from: nil)) }
}

private func stageTakesWheel(_ p: CGPoint, dx: Double, dy: Double, precise: Bool, modifiers: UInt32) -> Bool {
    if !precise, Desktop.stage?.offersWheel(p, dx: dx, dy: dy, modifiers: modifiers) == true { return true }
    if Desktop.stage?.scrollsPane(at: p, dx: dx, dy: dy, modifiers: modifiers) == true { return true }
    if precise, Desktop.stage?.takesScroll(p, dx: dx, dy: dy, modifiers: modifiers) == true { return true }
    return stageTurnsPicture(p, dx: dx, dy: dy, precise: precise, modifiers: modifiers, zooms: true)
}

private func stageTurnsPicture(_ p: CGPoint, dx: Double, dy: Double, precise: Bool, modifiers: UInt32, zooms: Bool) -> Bool {
    !precise && zooms == (modifiers & 16 != 0) && Desktop.stage?.turnsPicture(at: p, dx: dx, dy: dy, modifiers: modifiers) == true
}

private extension [UInt8] {
    func whole(_ at: Int) -> UInt32 { self[at ..< at + 4].reversed().reduce(0) { $0 << 8 | UInt32($1) } }
    func number(_ at: Int) -> Double { Double(bitPattern: self[at ..< at + 8].reversed().reduce(0) { $0 << 8 | UInt64($1) }) }
}

private func fieldPlace(_ session: UInt32, _ range: Range<Int>?) -> CGRect? {
    range.map { Desktop.stage?.caret(session, $0) ?? Desktop.screen?.caret(session, $0) } ?? Desktop.stage?.fieldFrame(session) ?? Desktop.screen?.fieldFrame(session)
}

private func fieldIndex(_ session: UInt32, _ point: CGPoint) -> UInt32? { (Desktop.stage?.index(session, point) ?? Desktop.screen?.index(session, point)).map(UInt32.init) }

func located(_ asked: [UInt8]) -> [UInt8]? {
    func bytes(_ number: some FixedWidthInteger) -> [UInt8] { stride(from: 0, to: number.bitWidth, by: 8).map { UInt8(truncatingIfNeeded: number >> $0) } }
    switch (asked.first, asked.count) {
    case (6, 13): return fieldPlace(asked.whole(1), span(asked.whole(5), asked.whole(9))).map { [$0.minX, $0.minY, $0.width, $0.height].flatMap { bytes(Double($0).bitPattern) } }
    case (7, 21): return fieldIndex(asked.whole(1), CGPoint(x: asked.number(5), y: asked.number(13))).map(bytes)
    default: return nil
    }
}

func offered(_ told: [UInt8]) -> (flags: UInt8, cursor: String?, pages: [UInt8]) {
    defer { RunLoopAlarm.follow() }
    defer { Desktop.stage?.tellTyping() }
    LoomPortableInput.shared.passedPress = nil
    let (whole, number) = (told.whole, told.number)
    var taken = false, keeps = false, cursor: String?, keepsFocus = false, pages: [UInt8] = []
    Screen.passedToPage = false
    switch (told.first, told.count) {
    case (0, 33):
        let (kind, button, p) = (whole(1), whole(5), CGPoint(x: number(17), y: number(25)))
        LoomHostPointerButtons.followMouse(kind: kind, button: button)
        Desktop.screen?.scrollingByTouch = false
        switch kind {
        case 1 where button > 2, 2 where button > 2:
            if kind == 1, button == 3 { goBack() }
            taken = true
        case 4: Desktop.stage?.settlePress()
        case 5: Desktop.window.menu?.close()
        default:
            taken = stageTakesMouse(kind, p, button: button, clicks: whole(9), modifiers: whole(13))
            if !taken, kind == 1, button == 1, let screen = Desktop.screen, !screen.showsMenu { taken = screen.opensTextMenuOfHost(at: Desktop.stage?.drawn(p, held: false) ?? p) }
            if kind == 1, button == 0, !taken { keepsFocus = Desktop.stage?.focusesPressed(p) == true }
        }
        keeps = taken && (kind == 1 && button < 3 || kind == 0 && button > 0)
        if kind < 3 { cursor = namedCursor(at: p) }
    case (1, 39):
        let (p, dx, dy, precise, modifiers) = (CGPoint(x: number(7), y: number(15)), number(23), number(31), told[2] != 0, whole(3))
        switch told[1] {
        case 0:
            Desktop.screen?.scrollingByTouch = told[2] == 3
            taken = stageTakesWheel(p, dx: dx, dy: dy, precise: precise, modifiers: modifiers)
        case 1: taken = stageTurnsPicture(p, dx: dx, dy: dy, precise: precise, modifiers: modifiers, zooms: false)
        case 4: taken = Desktop.stage?.offersGlide(p, dx: dx, dy: dy, began: told[2] & 2 != 0) == true
        default:
            taken = Desktop.stage?.endScroll(told[1] == 2 ? .ended : .cancelled) == true
            Desktop.screen?.scrollingByTouch = false
        }
    case (2, 6...):
        guard let name = String(bytes: told[6...], encoding: .utf8) else { break }
        let page = Desktop.stage?.screen
        page?.keyTurn = told[1]
        defer { page?.keyTurn = 0 }
        taken = takesOfferedKey(told[1] & 15, name, modifiers: whole(2))
    case (3, 6...):
        taken = String(bytes: told[5...], encoding: .utf8).map { Desktop.stage?.offersKeyUp($0, physical: whole(1)) == true } ?? false
    case (4, 29...):
        guard let text = String(bytes: told[29...], encoding: .utf8) else { break }
        let (kind, physical, session) = (whole(1), whole(5), whole(9))
        taken = kind == 4 || session != 0 ? stageTypes(kind, session: session, range: span(whole(13), whole(17)), text: text, selected: span(whole(21), whole(25)), physical: physical) : text.reduce(false) { stageTypes(kind, text: String($1), physical: physical) || $0 }
    case (8, 18...): taken = String(bytes: told[18...], encoding: .utf8).map { Desktop.stage?.dropExternalText(told[1], $0, at: CGPoint(x: number(2), y: number(10))) == true } ?? false
    case (9, 27): taken = Screen.Pinch(rawValue: UInt32(told[2])).map { Desktop.stage?.offersPinch(told[1] != 0 ? .rotate : .magnify, CGPoint(x: number(3), y: number(11)), by: number(19), $0) == true } ?? false
    case (5, 1): taken = Desktop.stage?.mayMoveText != false
    case (10, 1): (taken, pages) = Desktop.stage?.keyPages ?? (false, [])
    case (6, 9), (6, 25):
        if told.count > 9 { Desktop.stage?.stopTyping() }
        Desktop.stage?.screen.pageTypes(told)
    default: break
    }
    if Screen.passedToPage { (taken, keeps) = (false, false) }
    let asked = told.first == 2 && told.count > 1 && told[1] & 15 == 1 && Desktop.stage?.askedDocument == true
    return ((taken ? 1 : 0) | (keeps ? 2 : 0) | (Desktop.stage?.isTyping == true ? 4 : 0) | (keepsFocus || asked || told.first == 1 && Desktop.stage?.hearsGlide == true ? 8 : 0), cursor, pages)
}

func letterOffered(_ kind: UInt32, _ text: String, physical: UInt32 = 0) -> Bool {
    guard kind == 0 || kind == Screen.repeatedText, text.count == 1, let letter = text.first, letter.isLetter || letter.isNumber else { return false }
    defer { Desktop.stage?.forgetOfferedKey() }
    return Desktop.stage?.offersLetter(text.lowercased(), modifiers: (letter.isUppercase ? 1 : 0) | (kind == 0 ? 0 : 32), physical: physical) == true
}

func span(_ start: UInt32, _ end: UInt32) -> Range<Int>? { start == .max || end < start ? nil : Int(start)..<Int(end) }

#if LOOM_CAPTURE
func deliverReplies() {
    for _ in 0..<4 { _ = RunLoop.main.run(mode: .default, before: .distantPast) }
}

func saveTree() {
    guard let file = Desktop.tree, let screen = Desktop.screen else { return }
    screen.wakeForReading()
    let hosted = Desktop.stage?.screen === screen ? Desktop.stage?.embeddedScreens ?? [] : []
    do { try screen.elementTree(with: hosted).write(to: file) } catch { Desktop.problem = Desktop.problem ?? error }
}

func cutPicture() {
    guard let id = Desktop.element, let screen = Desktop.holder(of: id) else { return }
    do {
        let cut = try screen.elementCut(id, scale: GlassHost.scale)
        loom_host_cut(UInt32(cut.x), UInt32(cut.y), UInt32(cut.width), UInt32(cut.height))
    } catch {
        loom_host_cut(0, 0, 0, 0)
        Desktop.problem = Desktop.problem ?? error
    }
}

func perform(_ step: Options.Step, at index: Int) -> Double {
    func press(_ x: Double, _ y: Double, _ secondary: Bool) {
        for kind: UInt32 in 0...2 { loom_host_send_mouse(kind, Float(x), Float(y), secondary, 1) }
    }
    switch step {
    case let .click(x, y): press(x, y, false)
    case let .tap(id):
        do {
            guard let p = try Desktop.holder(of: id)?.tapPoint(id) else { return 0 }
            press(Double(p.x), Double(p.y), false)
        } catch {
            Desktop.problem = Desktop.problem ?? error
        }
    case let .select(from, to, clicks):
        for (kind, p) in [(0, from), (1, from), (3, to), (2, to)] as [(UInt32, CGPoint)] { loom_host_send_mouse(kind, Float(p.x), Float(p.y), false, clicks) }
    case let .menu(x, y): press(x, y, true)
    case let .mouse(kind, x, y):
        if kind == 1 { loom_host_send_mouse(0, Float(x), Float(y), false, 1) }
        loom_host_send_mouse(kind, Float(x), Float(y), false, 1)
    case let .hover(x, y): loom_host_send_mouse(0, Float(x), Float(y), false, 1)
    case let .scroll(x, y, dx, dy): loom_host_send_scroll(Float(x), Float(y), Float(dx), Float(dy))
    case let .swipe(x, y, dx): loom_host_send_swipe(Float(x), Float(y), Float(dx))
    case let .pinch(x, y, scale): loom_host_send_pinch(Float(x), Float(y), Float(scale))
    case let .type(text): for character in text { _ = loom_host_send_key(String(character), true, false) }
    case let .preedit(text, start, end): loom_host_send_text(1, text, start, end)
    case let .commit(text): loom_host_send_text(0, text, .max, .max)
    case let .key(name): if !loom_host_send_key(HostKeystroke.name(name), false, false) { Log.warn("unknown key \(name)") }
    case let .keyDown(name): if !loom_host_send_key(HostKeystroke.name(name), false, true) { Log.warn("unknown key \(name)") }
    case let .keyUp(name): if !loom_host_send_key_up(HostKeystroke.name(name)) { Log.warn("unknown key \(name)") }
    case let .files(x, y, paths, released): loom_host_send_files(Float(x), Float(y), paths.joined(separator: "\n"), released)
    case let .wait(seconds):
        let moved = Desktop.wait(seconds, at: index)
        Desktop.pause?(moved)
        return moved
    }
    return 0
}
#endif
