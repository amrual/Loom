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

    static func wait(_ seconds: Double, at index: Int) {
        let end = playsUntil ?? shownAt + seconds
        if screen?.playsGame == true, end - shownAt > gameFrame {
            (playsUntil, nextFrame) = (end, shownAt + gameFrame)
            steps.insert(.wait(seconds), at: index + 1)
        } else if playsUntil != nil {
            (playsUntil, nextFrame) = (nil, end)
        } else {
            ahead += seconds
        }
    }

    static func run(_ screen: Screen, _ options: Options) throws -> Bool {
        Desktop.screen = screen
        steps = options.steps
        element = options.element
        tree = options.tree
        let width = Float(screen.initialSize.width), height = Float(screen.initialSize.height)
        listen()
        if options.shot != nil, Shot.start == nil { Shot.begin(at: LoomHostClock.now, date: Date().timeIntervalSince1970, drivesTimers: pause == nil) }
        GlassHost.capturing = options.shot != nil
        Screen.rollsWheel = options.shot == nil
        defer {
            Shot.end()
            Screen.rollsWheel = false
        }
        if let shot = options.shot {
            #if LOOM_CAPTURE
            problem = nil
            if let page = main.lead() { loom_host_open_window(0, screen.title, width, height, false, false, page) }
            else { Log.warn("the app draws this capture: its window leads no page") }
            let captured = loom_host_capture(shot, width, height, Float(options.scale), { frame($0, $1, $2, $3) }, { mouse($0, $1, $2, $3, $4, $5) },
                                         scroll, { key($0, $1, $2) }, { index in
                deliverReplies()
                guard Int(index) < Desktop.steps.count else {
                    let extra = Int(index) - Desktop.steps.count
                    if extra < 16, Desktop.stage?.awaitsPictures() == true || extra == 0 && index > 0 { return 0 }
                    saveTree()
                    cutPicture()
                    return -1
                }
                let step = Desktop.steps[Int(index)]
                perform(step, at: Int(index))
                if case let .wait(seconds) = step { return max(0, seconds) }
                return 0
            })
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
                return loom_host_run(title, width, height, file?.path ?? "", { frame($0, $1, $2, $3) }, { mouse($0, $1, $2, $3, $4, $5) },
                                     scroll, { key($0, $1, $2) })
            }
        }
    }
}

func frame(_ width: Float, _ height: Float, _ scale: Float, _ time: Double) {
    defer { RunLoopAlarm.follow() }
    let size = CGSize(width: Double(width), height: Double(height))
    #if os(Android)
    Desktop.stage?.window.coveredHeight = CGFloat(loom_host_content_inset_bottom())
    #endif
    Desktop.window.size = size
    SystemDisplay.followRenderer()
    RenderWindows.parts[RenderWindows.current.id] = nil
    Desktop.drawsFrames = true
    let now = Desktop.now(at: time)
    Shot.advance(to: now)
    Desktop.stepFrames()
    if Desktop.screen?.rollWheel() == true { loom_host_redraw(34) }
    PointerLock.frame(scale: Double(scale))
    Desktop.stage?.arrange(in: size, scale: Double(scale), time: now)
    guard let screen = Desktop.screen else { return }
    screen.frame(size, scale: Double(scale), time: now)
    _ = PointerLock.active
    LeftTimers.stop()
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
        if stage.takesKey(name, modifiers: modifiers) { return true }
        guard name == "[" && modifiers & 28 == 16 && !stage.isWriting || name == "left" && modifiers & 30 == 4 && !stage.screen.editing && !stage.isTyping else { return false }
        goBack()
        return true
    default:
        stage.changesModifiers(to: modifiers)
        return false
    }
}

func goBack() {
    guard LoomHostPointerButtons.pressed == 0, PointerLock.active == nil, Desktop.screen?.isComposingText != true, let stage = Desktop.stage, !stage.isComposingText else { return }
    if stage.takesBackAsEscape {
        key(0, UInt32(Screen.editKeys.firstIndex(of: "escape") ?? 0), 0)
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

func offered(_ told: [UInt8]) -> (flags: UInt8, cursor: String?) {
    defer { RunLoopAlarm.follow() }
    defer { Desktop.stage?.tellTyping() }
    let (whole, number) = (told.whole, told.number)
    var taken = false, keeps = false, cursor: String?
    switch (told.first, told.count) {
    case (0, 33):
        let (kind, button, p) = (whole(1), whole(5), CGPoint(x: number(17), y: number(25)))
        LoomHostPointerButtons.followMouse(kind: kind, button: button)
        switch kind {
        case 1 where button > 2, 2 where button > 2:
            if kind == 1, button == 3 { goBack() }
            taken = true
        case 4: Desktop.stage?.settlePress()
        case 5: Desktop.window.menu?.close()
        default: taken = stageTakesMouse(kind, p, button: button, clicks: whole(9), modifiers: whole(13))
        }
        keeps = taken && (kind == 1 && button < 3 || kind == 0 && button > 0)
        if kind < 3 { cursor = namedCursor(at: p) }
    case (1, 39):
        let (p, dx, dy, precise, modifiers) = (CGPoint(x: number(7), y: number(15)), number(23), number(31), told[2] != 0, whole(3))
        switch told[1] {
        case 0: taken = stageTakesWheel(p, dx: dx, dy: dy, precise: precise, modifiers: modifiers)
        case 1: taken = stageTurnsPicture(p, dx: dx, dy: dy, precise: precise, modifiers: modifiers, zooms: false)
        default: taken = Desktop.stage?.endScroll(told[1] == 2 ? .ended : .cancelled) == true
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
    case (5, 1): taken = Desktop.stage?.mayMoveText != false
    case (6, 9), (6, 25):
        if told.count > 9 { Desktop.stage?.stopTyping() }
        Desktop.stage?.screen.pageTypes(told)
    default: break
    }
    return ((taken ? 1 : 0) | (keeps ? 2 : 0) | (Desktop.stage?.isTyping == true ? 4 : 0), cursor)
}

func mouse(_ told: UInt32, _ x: Float, _ y: Float, _ button: UInt32, _ clicks: UInt32, _ modifiers: UInt32) {
    defer { RunLoopAlarm.follow() }
    let kind = told == 6 ? 0 : told == 7 ? 1 : told
    if kind == 1 || kind == 2, button > 2 {
        if kind == 1, button == 3 { goBack() }
        return
    }
    Desktop.screen?.scrollingByTouch = false
    LoomHostPointerButtons.followMouse(kind: kind, button: button)
    if kind == 4 {
        Desktop.stage?.settlePress()
        Desktop.screen?.settlePress()
        return
    }
    if kind == 1 { Desktop.screen?.stopWheel() }
    var p = CGPoint(x: Double(x), y: Double(y))
    let lifted = told == 7 ? document(at: p)?.screen : nil
    defer { lifted?.liftHeldRow() }
    if kind == 5 {
        Desktop.window.menu?.close()
        for open in [Desktop.screen].compactMap({ $0 }) + (Desktop.stage?.embeddedScreens ?? []) where open.showsMenu {
            open.down(p, button: 0, clicks: 1, modifiers: 0)
        }
        return
    }
    if let look = PointerLock.active {
        guard let spot = look.route(kind, p, button: button) else { return }
        p = spot
    }
    guard !stageTakesMouse(kind, p, button: button, clicks: clicks, modifiers: modifiers), told != 6, let screen = Desktop.screen else { return }
    let selected = Desktop.stage?.isTyping == true ? screen.selectedText : nil
    defer { if kind == 0 || button == 0 { Desktop.stage?.yieldTyping(to: screen, selected: selected) } }
    let drawn = Desktop.stage?.drawn(p, held: kind == 2 || (kind == 0 && button == 1)) ?? p
    func handle() {
        switch kind {
        case 0: screen.move(drawn, held: button == 1, modifiers: modifiers)
        case 1:
            let moves = button == 0 && Desktop.window.movesByBackground && screen.isBackground(at: drawn)
            screen.down(drawn, button: button, clicks: Int(clicks), modifiers: modifiers)
            PointerLock.current?.start(at: p)
            if moves, Desktop.window.isBorderless {
                if PointerLock.active == nil { Desktop.drag() }
            } else if moves {
                screen.up(drawn, button: button, clicks: Int(clicks), modifiers: modifiers)
                Desktop.move(clicks)
            }
        case 2: screen.up(drawn, button: button, clicks: Int(clicks), modifiers: modifiers)
        default: screen.exit()
        }
    }
    guard let stage = Desktop.stage else { return handle() }
    stage.handling(kind, p, button: button, clicks: clicks, modifiers: modifiers, handle)
}

func scroll(_ x: Float, _ y: Float, _ dx: Float, _ dy: Float, _ precise: Bool, modifiers: UInt32 = 0) {
    defer { RunLoopAlarm.follow() }
    if let look = PointerLock.active { return look.scroll(dx: Double(dx), dy: Double(dy), precise: precise) }
    let p = CGPoint(x: Double(x), y: Double(y))
    if precise { Desktop.screen?.stopWheel() }
    let handled = {
        if stageTakesWheel(p, dx: Double(dx), dy: Double(dy), precise: precise, modifiers: modifiers) { return true }
        if Desktop.screen?.scroll(p, dx: Double(dx), dy: Double(dy), precise: precise, modifiers: modifiers) == true { return true }
        return stageTurnsPicture(p, dx: Double(dx), dy: Double(dy), precise: precise, modifiers: modifiers, zooms: false)
    }()
    Desktop.window.noteScroll(precise: precise, handled: handled)
}

private func there(_ type: @escaping () -> Void) -> () -> Void {
    let window = Desktop.window
    return { if Desktop.windows[window.id] === window { window.perform(type) } }
}

func key(_ kind: UInt32, _ code: UInt32, _ modifiers: UInt32) {
    defer { RunLoopAlarm.follow() }
    Desktop.screen?.stopWheel()
    if kind == 1 { Desktop.stage?.changesModifiers(to: modifiers) }
    if kind == 0, Int(code) < Screen.keys.count {
        let name = Screen.keys[Int(code)], isReturn = name == "enter"
        if isReturn || modifiers & 30 == 0 && name != "escape", LoomTypingHold.keeps(isReturn: isReturn, there { key(kind, code, modifiers) }) { return }
        defer { Desktop.stage?.forgetOfferedKey() }
        if name == "enter", Desktop.dropsReturn(isRepeat: modifiers & 32 != 0) { return }
        if PointerLock.takesKey(name, modifiers: modifiers) { return }
        if Desktop.stage?.menuTakesKey(name, modifiers: modifiers) == true { return }
        if name == "menu" {
            if modifiers & 32 == 0, Desktop.stage?.openFocusedMenu() != true { Desktop.screen?.openFocusedMenu() }
            return
        }
        if Desktop.stage?.offersKey(name, modifiers: modifiers) == true { return }
        let isTyping = Desktop.stage?.takesTyping == true
        if name == "space", modifiers & 30 == 0, isTyping || Desktop.screen?.editing == true { return typeText(0, session: 0, text: " ") }
        if !isTyping || !["a", "c", "x", "z"].contains(name), Desktop.screen?.takesShortcut(name, modifiers: modifiers) == true { return }
        if name == "escape" {
            if let screen = Desktop.screen, screen.keepsShortcuts { return screen.key(name, modifiers: modifiers) }
            if Desktop.screen?.cancelDrag() == true { return }
        }
        if let stage = Desktop.stage, let screen = Desktop.screen, screen === stage.screen, screen.editing, name != "escape", Screen.fieldKey(name) != nil {
            return screen.key(name, modifiers: modifiers) { stage.takesKey(name, modifiers: modifiers) }
        }
        let windowFirst = modifiers & 14 != 0 || isTyping || name == "escape" || Int(code) >= Screen.editKeys.count
        if windowFirst, Desktop.stage?.takesKey(name, modifiers: modifiers) == true { return }
        if name == "[" && modifiers & 28 == 16 && Desktop.stage?.isWriting != true && Desktop.screen?.isWriting != true || name == "left" && modifiers & 30 == 4 && !isTyping && Desktop.screen?.editing != true { return goBack() }
        if Int(code) >= Screen.editKeys.count { return }
        if Desktop.screen?.editing != true {
            if Desktop.screen?.takes(name, modifiers: modifiers) == true { return }
            if name == "escape" { Desktop.leave?() } else if !windowFirst, Desktop.stage?.takesKey(name, modifiers: modifiers) == true { return }
        }
        Desktop.screen?.key(name, modifiers: modifiers)
    }
}

func letterOffered(_ kind: UInt32, _ text: String, physical: UInt32 = 0) -> Bool {
    guard kind == 0 || kind == Screen.repeatedText, text.count == 1, let letter = text.first, letter.isLetter || letter.isNumber else { return false }
    defer { Desktop.stage?.forgetOfferedKey() }
    return Desktop.stage?.offersLetter(text.lowercased(), modifiers: (letter.isUppercase ? 1 : 0) | (kind == 0 ? 0 : 32), physical: physical) == true
}

func typeText(_ kind: UInt32, session: UInt32, range: Range<Int>? = nil, text: String, selected: Range<Int>? = nil, physical: UInt32 = 0) {
    if kind == 0, session == 0, text.count > 1 { return text.forEach { typeText(kind, session: 0, text: String($0), physical: physical) } }
    defer { RunLoopAlarm.follow() }
    if kind == 0 || kind == Screen.repeatedText, range == nil, !text.isEmpty, Desktop.stage?.mayMoveText != false, LoomTypingHold.keeps(there { text.forEach { typeText(kind, session: 0, text: String($0), physical: physical) } }) { return }
    if kind == 0, Desktop.stage?.isOffered(session) == true, !text.isEmpty, text.allSatisfy(\.isWhitespace), let space = Screen.keys.firstIndex(of: "space") {
        return key(0, UInt32(space), 0)
    }
    if stageTypes(kind, session: session, range: range, text: text, selected: selected, physical: physical) { return }
    Desktop.screen?.edit(kind, session: session, range: range, text: text, selected: selected)
}

func keyUp(_ name: String, physical: UInt32 = 0) {
    if LoomTypingHold.hasTyped, LoomTypingHold.keeps(there { keyUp(name, physical: physical) }) { return }
    Desktop.screen?.releaseFieldKey(name)
    if Desktop.stage?.offersKeyUp(name.count == 1 ? name.lowercased() : name, physical: physical) != true { Desktop.screen?.keyUp(name) }
}

func span(_ start: UInt32, _ end: UInt32) -> Range<Int>? { start == .max || end < start ? nil : Int(start)..<Int(end) }

func listen() {
    Desktop.followWindows()
    loom_host_text_input({ kind, session, start, end, text, from, to, physical in
        Desktop.screen?.stopWheel()
        typeText(kind, session: session, range: span(start, end), text: String(cString: text), selected: span(from, to), physical: physical)
    }, { session, start, end in
        let rect = fieldPlace(session, span(start, end))
        return LoomHostRect(x: Float(rect?.minX ?? 0), y: Float(rect?.minY ?? 0), w: Float(rect?.width ?? 0), h: Float(rect?.height ?? 0), found: rect != nil)
    }, { session, x, y in
        fieldIndex(session, CGPoint(x: Double(x), y: Double(y))) ?? .max
    })
    loom_host_on_drop({ Desktop.screen?.files.append(String(cString: $0)) }, { kind, x, y in
        defer { RunLoopAlarm.follow() }
        let p = CGPoint(x: Double(x), y: Double(y))
        switch kind {
        case 0: Desktop.screen?.dragFiles(to: p)
        case 1: Desktop.screen?.dropFiles(at: p)
        default: Desktop.screen?.dragFiles(to: nil)
        }
    })
    loom_host_on_drop_content { hasText, text, hasPicture, type, count in
        var bytes = [UInt8](repeating: 0, count: count)
        let picture = loom_host_drop_picture(&bytes, count) ? DraggedContent.Picture(mimeType: String(cString: type), data: Data(bytes)) : .unread
        Desktop.screen?.carry(DraggedContent(text: hasText ? String(cString: text) : nil, picture: hasPicture ? picture : nil))
    }
    loom_host_access { id, part, action, value, text in
        defer { RunLoopAlarm.follow() }
        Desktop.screen?.perform(id, part: part, action: action, value: value, text: String(cString: text))
    }
    loom_host_on_key_up { keyUp(String(cString: $0), physical: $1) }
    loom_host_on_glide { Desktop.screen?.glide(CGPoint(x: Double($0), y: Double($1)), dx: Double($2), dy: Double($3)) ?? false }
    loom_host_on_lift { Desktop.window.lift(velocity: CGPoint(x: $0, y: $1), sample: $2) }
    loom_host_on_scroll_reset { started, touch, sample in
        Desktop.screen?.scrollingByTouch = false
        Desktop.window.cancelScroll()
        if Desktop.stage?.endScroll(.cancelled, sample: sample) != true { Desktop.screen?.cancelScroll() }
        if started { Desktop.screen?.scrollingByTouch = touch }
    }
    loom_host_on_pinch { rotation, kind, x, y, amount in pinched(rotation ? .rotate : .magnify, kind, x, y, amount) }
    loom_host_on_finger(fingerTarget)
    loom_host_on_wheel_press { scrolls(at: CGPoint(x: Double($0), y: Double($1))) }
}

private func document(at p: CGPoint, wheel: Bool = false) -> (screen: Screen, point: CGPoint, isInScroll: Bool)? {
    guard PointerLock.active == nil, let screen = Desktop.screen, !screen.showsMenu else { return nil }
    return Desktop.stage?.document(at: p, wheel: wheel) ?? (screen, Desktop.stage?.drawn(p, held: false) ?? p, false)
}

func scrolls(at p: CGPoint) -> Bool { !Desktop.window.tookWheelPress && document(at: p, wheel: true).map { $0.screen.scrolls(at: $0.point, isInScroll: $0.isInScroll) } == true }

func fingerTarget(_ kind: UInt32, _ x: Float, _ y: Float) -> LoomHostFingerTarget {
    if kind == 0 { Desktop.screen?.stopWheel() }
    guard let target = document(at: CGPoint(x: Double(x), y: Double(y))) else { return .init() }
    return target.screen.fingerTarget(at: target.point, isInScroll: target.isInScroll)
}

private func pinched(_ gesture: LoomEventKind, _ kind: UInt32, _ x: Float, _ y: Float, _ amount: Float) {
    guard let phase = Screen.Pinch(rawValue: kind) else { return }
    if let look = PointerLock.active {
        if gesture == .rotate { look.twist(by: Double(amount), phase) } else { look.pinch(by: Double(amount), phase) }
        return
    }
    let p = CGPoint(x: Double(x), y: Double(y))
    guard Desktop.stage?.offersPinch(gesture, p, by: Double(amount), phase) != true else { return }
    if gesture == .rotate { Desktop.screen?.twist(p, by: Double(amount), phase) } else { Desktop.screen?.pinch(p, by: Double(amount), phase) }
}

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

func perform(_ step: Options.Step, at index: Int) {
    func press(_ x: Double, _ y: Double, _ secondary: Bool) {
        for kind: UInt32 in 0...2 { loom_host_send_mouse(kind, Float(x), Float(y), secondary, 1) }
    }
    switch step {
    case let .click(x, y): press(x, y, false)
    case let .tap(id):
        do {
            guard let p = try Desktop.holder(of: id)?.tapPoint(id) else { return }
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
        Desktop.wait(seconds, at: index)
        Desktop.pause?(seconds)
    }
}
#endif
