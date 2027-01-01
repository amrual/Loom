import CLoomHost
import Foundation
import LoomCore

public struct DraggedContent: Equatable {
    public struct Picture: Equatable {
        public let type: String
        public let data: Data

        public init?(mimeType: String, data: Data) {
            guard let type = Self.types[mimeType] else { return nil }
            (self.type, self.data) = (type, data)
        }

        static let types = ["image/png": "public.png", "image/tiff": "public.tiff", "image/jpeg": "public.jpeg", "image/webp": "org.webmproject.webp",
                            "image/gif": "com.compuserve.gif", "image/bmp": "com.microsoft.bmp"]
        public static let unread = Picture(mimeType: "image/png", data: Data())
    }

    public var text: String?
    public var picture: Picture?

    public init(text: String? = nil, picture: Picture? = nil) { (self.text, self.picture) = (text, picture) }
}

extension Screen {
    public var files: [String] {
        get { carried.files }
        set { carried = LoomDropContents(kinds: DropKinds.files, files: newValue, board: Self.dragBoard?.name ?? "") }
    }
    public static var dragBoard: (name: String, write: ([String], DraggedContent?) -> Void)?
    private static weak var boardOwner: Screen?
    private static var boardFiles: [String] = []

    private static func isPlainText(_ contents: LoomDropContents) -> Bool {
        contents.kinds == DropKinds.text && contents.files.isEmpty
    }

    private func shieldsDrops(at p: CGPoint, contents: LoomDropContents) -> Bool {
        guard runtime.dropTargets, document.uses(.aboveNatives) else { return false }
        var plan = LoomDropShieldPlan()
        func gather(_ e: Element) {
            if painter.look(e).hidden { return }
            if e.style.aboveNatives, LoomDropShieldPlan.covers(e, isShown: hostRaises(e)) { plan.cover(window(e).bounds(CGRect(origin: .zero, size: e.frame.size)), kinds: e.style.dropKinds) }
            for child in e.children where e.hostsChosenAlternative(child) { gather(child) }
        }
        gather(runtime.root)
        return plan.kinds & contents.kinds != 0 && plan.area(in: CGRect(origin: .zero, size: size))?.contains(p) == true
    }

    private func acceptsFieldText(at p: CGPoint, contents: LoomDropContents) -> Bool {
        guard Self.isPlainText(contents), isReached?(p) != false, let (e, _) = fieldDrop(at: p) else { return false }
        return !e.takesDrop(of: contents.kinds)
    }

    private func takesDrop(_ e: Element) -> Bool {
        Field.takes(e) && !Field.takesKeys(e) && !Field.secret(e) && !e.style.disabled && !e.style.declinesFocus
    }

    func fieldDrop(at p: CGPoint) -> (Element, CGPoint)? {
        guard let (e, local) = hit(p, Self.interactive), takesDrop(e), !clears(e, at: local) else { return nil }
        return (e, local)
    }

    private func takesDrops(at p: CGPoint, contents: LoomDropContents) -> Bool {
        acceptsFieldText(at: p, contents: contents) ||
            (passesThroughNonInteractive ? hit(p, { $0.takesDrop(of: contents.kinds) }) != nil : runtime.dropTargets) ||
            dropChild(at: p, contents: contents) != nil
    }

    private func dropChild(at p: CGPoint, contents: LoomDropContents, raisedOnly: Bool = false) -> Screen? {
        guard raisedOnly ? !raised.isEmpty : !nested.isEmpty && !shieldsDrops(at: p, contents: contents) else { return nil }
        var found: Screen?
        _ = hit(p) { e in
            guard e.kind == .media else { return false }
            let id = Painter.source(e)
            found = raised[id].flatMap { $0.presented == nil && $0.screen.shieldsDrops(at: $0.screen.local(p), contents: contents) ? $0.screen : nil }
            if found == nil, !raisedOnly, let child = nested[id], child.takesDrops(at: child.local(p), contents: contents) { found = child }
            return found != nil
        }
        return found
    }

    private func fillBoard() {
        guard parent == nil, Self.boardOwner !== self || Self.boardFiles != files else { return }
        (Self.boardOwner, Self.boardFiles) = (self, files)
        Self.dragBoard?.write(files, nil)
    }

    public func carry(_ content: DraggedContent) {
        carried = LoomDropContents(files: [], hasImage: content.picture != nil, text: content.text, board: Self.dragBoard?.name ?? "")
        (Self.boardOwner, Self.boardFiles) = (self, [])
        Self.dragBoard?.write([], content)
    }

    public func letGoOfFiles() {
        _ = dropInput?(nil, nil)
        files = []
        guard Self.boardOwner === self else { return }
        Self.boardFiles = []
        Self.dragBoard?.write([], nil)
        Self.boardOwner = nil
    }

    private func leaveRustDrop() {
        _ = rustDropPage?.drop(carried, phase: "leave", at: .zero)
        rustDropPage = nil
    }

    private func hoverRustDrop(_ page: RustHostedPage, _ contents: LoomDropContents, at p: CGPoint) -> Bool {
        if rustDropPage !== page { leaveRustDrop() }
        rustDropPage = page
        return page.drop(contents, phase: "over", at: p)
    }

    public func dragFiles(to p: CGPoint?) {
        if p != nil, carried.kinds != DropKinds.app { fillBoard() }
        let contents = carried
        let shielded = p.map { shieldsDrops(at: $0, contents: contents) || dropChild(at: $0, contents: contents, raisedOnly: true) != nil } ?? false
        let page = p == nil ? nil : hostedPage.flatMap { $0.takesDrops() ? $0 : nil }
        if let p, !shielded, drawsRustPage, let page {
            if !hoverRustDrop(page, contents, at: p), acceptsFieldText(at: p, contents: contents) { leaveRustDrop() }
            return requestHostFrame(167)
        }
        if page == nil { leaveRustDrop() }
        let takesEditor = !shielded && Self.isPlainText(contents) && (p.map { dropInput?($0, nil) == true } ?? false)
        if !takesEditor { _ = dropInput?(nil, nil) }
        let under = takesEditor ? nil : p.flatMap { dropChild(at: $0, contents: contents) }
        if draggedChild !== under { draggedChild?.dragFiles(to: nil) }
        draggedChild = under
        if let under, let p {
            under.carried = contents
            under.dragFiles(to: under.local(p))
        }
        let takesField = !takesEditor && under == nil && !shielded && (p.map { acceptsFieldText(at: $0, contents: contents) } ?? false)
        if let p, let page, !takesEditor, !takesField { _ = hoverRustDrop(page, contents, at: p) }
        else { leaveRustDrop() }
        if p == nil { letGoOfFiles() }
        requestHostFrame(168)
    }

    @discardableResult
    public func dragApp(_ token: String, to p: CGPoint?, lands: Bool) -> Bool {
        carried = LoomDropContents(kinds: DropKinds.app, text: token)
        if lands, let p { return dropFiles(at: p) }
        dragFiles(to: p)
        return false
    }

    @discardableResult
    public func dropFiles(at p: CGPoint) -> Bool {
        dragFiles(to: p)
        defer { dragFiles(to: nil) }
        let contents = carried
        let shielded = shieldsDrops(at: p, contents: contents) || dropChild(at: p, contents: contents, raisedOnly: true) != nil
        if !shielded, drawsRustPage, let page = rustDropPage { return page.drop(contents, phase: "land", at: p) }
        if !shielded, Self.isPlainText(contents), dropInput?(p, contents.text) == true { return true }
        if let under = draggedChild {
            if under.dropFiles(at: under.local(p)) { return true }
        } else if !shielded, acceptsFieldText(at: p, contents: contents), let (e, _) = fieldDrop(at: p) {
            if landText(contents.text, on: e, at: p) { return true }
        }
        return hostedPage?.drop(contents, phase: "land", at: p) ?? false
    }
}
