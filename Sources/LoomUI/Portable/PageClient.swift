import Foundation
import LoomBridge
import LoomCore

extension LoomBridgeObject {
    package func focusTakes(_ name: String, from target: Value = .null) -> Bool? {
        guard var reply = observe([.string("focusRoute"), target, .string(name)]), let takes = reply.byte(), reply.isAtEnd else { return nil }
        return takes == 1
    }
    func pageRect(_ id: String, _ skipHidden: Bool, _ layoutOnly: Bool) -> CGRect? {
        id.isEmpty ? nil : readFrame(layoutOnly ? [.string("frame"), .string(id)] : [.string("rect"), .string(id), .bool(skipHidden), .null, .double(0)])
    }
    func readFrame(_ request: [Value]) -> CGRect? {
        guard var reply = observe(request), let frame = reply.rect(), reply.isAtEnd else { return nil }
        return frame
    }
}

public extension LoomDocumentHost {
    var pageSession: any LoomStateSession { runtime }
    func value(of name: String) -> Value? { pageSession.value(of: name) }
    func listCount(of name: String) -> Int? { runtime.listCount(of: name) }
    func set(_ name: String, _ value: Value) { pageSession.set(name, value) }
    func set(_ name: String, _ value: Value, animation: Double) { runtime.set(name, value, animation: animation) }
    @discardableResult func dispatch(_ name: String, _ arguments: [Value] = [], directInput: Bool = false) -> Bool {
        pageSession.handle(name, arguments, directInput: directInput)
    }
}

#if LOOM_PORTABLE
public extension LoomView {
    func redactor() -> LoomRedactor { runtime.redactor() }
    func measurePage(in size: CGSize) -> CGSize { layoutEngine.proposedSize(runtime, size) }
    func layoutPage(in size: CGSize) -> CGSize {
        guard layoutEngine.placePage(runtime, in: size) else { return .zero }
        return runtime.root.frame.size
    }
    func clearTextSelection(inID id: String) { if let item = element(id: id) { clearTextSelection(in: item) } }
    func attachmentLayer(id: String) -> LoomPlatformLayer? {
        return element(id: id).flatMap(attachmentLayer(for:))
    }

    func attachmentLayer(for element: Element) -> LoomPlatformLayer? {
        return layer(of: element)
    }
}

#endif

public extension LoomPageView {
    func shownOpacity(id: String) -> Double? {
        #if LOOM_PORTABLE
        let view = self as? LoomView
        return view?.element(id: id).flatMap { view?.shownOpacity(of: $0) }
        #else
        guard let layer = attachmentLayer(id: id) else { return nil }
        return Double((layer.presentation() ?? layer).opacity)
        #endif
    }
}

public extension LoomLayerHost {
    func attachmentLayer(id: String) -> LoomHostLayer? { element(id: id)?.appKitLayer }
}

public protocol LoomScrollMetrics: AnyObject {
    var frame: CGRect { get }
    var contentSize: CGSize { get }
    var scrollOffset: CGPoint { get }
    var contentInsetTop: CGFloat { get }
    var contentInsetBottom: CGFloat { get }
    var contentLead: CGFloat { get }
}

public extension LoomScrollMetrics {
    var maxScrollOffset: CGFloat { max(0, contentSize.height - frame.height) }
    func clampedScrollOffset(_ offset: CGFloat) -> CGFloat { min(max(0, offset), maxScrollOffset) }
    internal var rowMotionOrigin: CGFloat { contentInsetTop + contentLead - scrollOffset.y }
}

extension Element: LoomScrollMetrics {}

final class LoomPageScroll: LoomScrollMetrics {
    let identity: UInt64, scrollOffset: CGPoint, contentSize: CGSize, frame: CGRect, contentInsetTop: CGFloat, contentInsetBottom: CGFloat, contentLead: CGFloat
    let goal: CGFloat?
    let flags: UInt8
    init?(_ page: LoomBridgeObject?, named name: String = "", report: Value? = nil) {
        let target: Value = name.isEmpty ? .null : .string(name)
        guard var reply = page?.observe(report.map { [.string("scrollView"), target, $0] } ?? [.string("scrollView"), target]),
              let status = report == nil ? 0 : reply.byte(), let id = reply.integer(8),
              let x = reply.double(), let y = reply.double(), let content = reply.size(), let size = reply.size(),
              let top = reply.double(), let bottom = reply.double(), let lead = reply.double() else { return nil }
        flags = status
        (identity, scrollOffset, contentSize, frame) = (id, CGPoint(x: x, y: y), content, CGRect(origin: .zero, size: size))
        (contentInsetTop, contentInsetBottom, contentLead, goal) = (top, bottom, lead, reply.double().map { CGFloat($0) })
    }
}

extension Element {
    #if LOOM_PORTABLE
    public func placement(in view: LoomView) -> LoomPlacement { view.placement(of: self) }
    #endif
}

#if LOOM_PORTABLE
public struct LoomPlacement {
    fileprivate let view: LoomView
    public let target: Element
    public var isActive: Bool {
        guard !target.style.hidden, target.style.opacity > 0 else { return false }
        guard let parent = target.parent else { return view.isPageRoot(target) }
        return parent.hostsChosenAlternative(target) && parent.children.contains { $0 === target }
    }
    public var identity: ObjectIdentifier { ObjectIdentifier(target) }
    public func descendants() -> [ObjectIdentifier: LoomPlacement] {
        var result: [ObjectIdentifier: LoomPlacement] = [:]
        target.forEachDescendant { result[ObjectIdentifier($0)] = LoomPlacement(view: view, target: $0) }
        return result
    }
    public var id: String { target.style.id }
    public var image: String { target.style.image }
    public var text: String { target.style.text }
    public var attachment: LoomPlatformLayer? { view.attachmentLayer(for: target) }
    public func firstBaseline(in system: TextSystem) -> CGFloat? { system.firstBaseline(target) }
    public var isTextField: Bool { target.kind == .textField }
    public var isRendered: Bool { view.isRendered(target) }
    public var frame: CGRect { view.absoluteFrame(target) }
    public var rect: CGRect { view.rect(of: target) }
    public var nativeView: LoomPlatformView? { view.nativeView(for: target) }
}
#endif

#if LOOM_PORTABLE
public extension LoomView {
    var showsRustRows: Bool { presentedPage != nil }
    func attachmentLayers(id: String) -> [LoomPlatformLayer] { attachmentLayer(id: id).map { [$0] } ?? [] }
    fileprivate func part(_ query: String, _ id: String) -> LoomRustReader? { presentedPage?.observe([.string(query), .string(id)]) }
    func placement(of item: Element) -> LoomPlacement { LoomPlacement(view: self, target: item) }
    func placement(id: String) -> LoomPlacement? { element(id: id).map(placement(of:)) }
    func placements(_ ids: Set<String>) -> [String: LoomPlacement] {
        var found: [String: LoomPlacement] = [:]
        func collect(_ item: Element) {
            guard found.count < ids.count else { return }
            let id = item.style.id
            if !id.isEmpty, ids.contains(id), found[id] == nil { found[id] = placement(of: item) }
            for child in item.children where item.hostsChosenAlternative(child) { collect(child) }
        }
        collect(runtime.root)
        return found
    }
}
#endif

final class LoomRowReference {
    var parent: Element?
    let handle: [Value]
    init(_ handle: [Value]) { self.handle = handle }
}

public protocol LoomListHost: AnyObject {
    var root: any LoomPageView { get }
    var rowScope: String? { get }
    func rowLocation(key: Int) -> (index: Int, count: Int, id: String)?
}

public extension LoomListHost {
    var rowScope: String? { nil }
    #if LOOM_PORTABLE
    var scrollElement: Element? { (root as? LoomView).flatMap { view in rowScope.map { view.scrollElement(id: $0) } ?? view.firstScroll() } }
    #else
    var scrollElement: Element? { nil }
    #endif
    func realizedRowRect(key: Int) -> CGRect? { rowLocation(key: key).flatMap { root.rowPart(key: .int(key), id: $0.id, within: rowScope)?.frame } }
    private func request(_ key: Int, _ query: Value, id: String? = nil) -> [Value]? {
        guard let location = rowLocation(key: key) else { return nil }
        return [.string("motionRow"), rowScope.map(Value.string) ?? .null, .int(key), .string(id ?? location.id), .null, .double(0), query]
    }
    func realizedRowElement(key: Int, forMotion: Bool = false) -> Element? {
        request(key, .string(forMotion ? "target" : "inspect")).flatMap { root.rowTarget($0, inspect: !forMotion) }
    }
    func realizedRowPart(key: Int, id: String) -> Element? { request(key, .string("part"), id: id).flatMap { root.rowTarget($0) } }
    func realizedRowPress(key: Int, at point: CGPoint) -> Element? {
        return request(key, .list([.double(point.x), .double(point.y)])).flatMap { root.rowTarget($0) }
    }
    func realizedRowFrames(key: Int) -> [(String, CGRect)] {
        guard let query = request(key, .string("frames")), var r = root.presentedPage?.observe(query) else { return [] }
        return r.items(minimum: 36) { r in
            guard let id = r.text(), let rect = r.rect() else { return nil }
            return (id, rect)
        } ?? []
    }
    func realizedRowPart(key: Int, last: Bool = false, matching matches: (Element) -> Bool) -> Element? {
        guard let row = realizedRowElement(key: key), let ref = row.renderObject as? LoomRowReference else { return nil }
        var offset = 0, part: (Element, Int)?
        row.forEachDescendant { offset += 1; if (last || part == nil) && matches($0) { part = ($0, offset) } }
        guard let (item, index) = part else { return nil }
        item.renderObject = LoomRowReference(ref.handle + [.int(index)])
        #if LOOM_PORTABLE
        withExtendedLifetime(row) { item.adoptSlot((root as? LoomView)?.drawnFrameInRoot(item) ?? item.frameInRoot(from: LoomView.pose(item).map(item.frame.applying) ?? item.frame, pose: LoomView.pose), under: nil) }
        #else
        withExtendedLifetime(row) { item.adoptSlot(item.frameInRoot(from: LoomLayerHost.pose(item).map(item.frame.applying) ?? item.frame, pose: LoomLayerHost.pose), under: nil) }
        #endif
        return item
    }
    func realizedRows<T>(_ items: ArraySlice<T>, id: KeyPath<T, AnyHashable>, key: (T) -> Int?) -> [AnyHashable: Element] {
        items.reduce(into: [:]) { rows, item in rows[item[keyPath: id]] = key(item).flatMap { realizedRowElement(key: $0, forMotion: true) } }
    }
}

public struct LoomRenderedRow {
    let node: Int32
    public let index: Int, key: Value, rect: CGRect
}

public struct LoomListLayout {
    public let originY: CGFloat
    public let rowOffsets, rowHeightList: [CGFloat]
    public let displayedKeys: [Int: Value]
    public var count: Int? { rowOffsets.count }
}

#if LOOM_PORTABLE
public extension LoomView {
    internal var presentedPage: LoomBridgeObject? { (runtime.pageSession ?? layoutEngine.hostedSession)?.handle }
}
#endif

public extension LoomPageView {
    var pageRightToLeft: Bool {
        #if LOOM_PORTABLE
        return (self as? LoomView)?.layoutEngine.rightToLeft == true
        #else
        return userInterfaceLayoutDirection == .rightToLeft
        #endif
    }
    @discardableResult func bindRowResources(prepare: @escaping (LoomLazyRowLifetime, Value) -> Void, retire: @escaping (LoomLazyRowLifetime) -> Void) -> Bool {
        #if LOOM_PORTABLE
        if let view = self as? LoomView { return view.bindLazyRowResources(prepare: prepare, retire: retire) }
        #endif
        return runtime.bindPageRows(prepare: prepare, retire: retire)
    }
    #if LOOM_PORTABLE
    func rowRect(of element: Element) -> CGRect { (self as? LoomView)?.rect(of: element) ?? element.frame }
    #else
    func rowRect(of element: Element) -> CGRect { element.frame }
    #endif
    internal func rowTarget(_ request: [Value], inspect: Bool = false) -> Element? {
        guard let page = presentedPage, var r = page.observe(request), let revision = r.integer(8), let identity = r.integer(8),
              let node = r.count(), let frame = r.rect() else { return nil }
        let document = runtime.document
        #if LOOM_PORTABLE
        let target = inspect ? r.readTree(document) : r.target(document, node, nil, true)
        #else
        let target = inspect ? r.readTree(document, pose: { LoomLayerHost.notePose($0, LoomLayerHost.localPose($0) != nil) }) : r.target(document, node, nil, true)
        #endif
        guard let target, r.isAtEnd else { return nil }
        target.adoptSlot(frame, under: nil)
        target.renderObject = LoomRowReference([page.id, revision, identity].map { .int(Int(truncatingIfNeeded: $0)) })
        return target
    }

    func rowPart(key: Value, id: String, within scope: String? = nil) -> (frame: CGRect, visible: CGRect)? {
        guard var reader = presentedPage?.observe([.string("motionRow"), scope.map(Value.string) ?? .null, key, .string(id), .null, .double(0)]),
              reader.integer(8) != nil, let frame = reader.rect(), let visible = reader.rect(), reader.isAtEnd else { return nil }
        return (frame, visible)
    }

    typealias DisplayedPart = (identity: UInt64, frame: CGRect, visible: CGRect, movable: Bool)
    #if LOOM_PORTABLE
    private func shownPart(_ query: String, _ id: String) -> LoomRustReader? { (self as? LoomView).map { $0.part(query, id) } ?? runtime.handle?.observe([.string(query), .string(id)]) }
    #else
    private func shownPart(_ query: String, _ id: String) -> LoomRustReader? { runtime.handle?.observe([.string(query), .string(id)]) }
    #endif
    func displayedPart(id: String) -> DisplayedPart? {
        guard var r = shownPart("surface", id), let key = r.integer(8), let frame = r.rect(), let visible = r.rect(), let movable = r.byte() else { return nil }
        return (key, frame, visible, movable != 0)
    }
    func namedParts(in id: String) -> [String] {
        guard var r = shownPart("namedParts", id) else { return [] }
        var ids: [String] = []
        while !r.isAtEnd, let name = r.text() { ids.append(name) }
        return ids
    }
    func cancelPress() {
        #if os(macOS) && !LOOM_PORTABLE
        (self as? LoomMacPageView)?.dropPress()
        #endif
    }
    func keepSpokenRow(_ id: String) { _ = runtime.handle?.observe([.string("keepSpokenRow"), .string(id)]) }
    internal var rowSession: LoomRustSession? { runtime }

    var pageDocument: Document? { runtime.document }
    internal func pressedInstance(at point: CGPoint, id: String? = nil) -> Value? {
        guard let page = presentedPage,
              var hit = page.observe([.string("tap"), .double(point.x), .double(point.y), id.map(Value.string) ?? .null]),
              let identity = hit.integer(8), hit.isAtEnd else { return nil }
        return .list([.int(Int(truncatingIfNeeded: page.id)), .int(Int(truncatingIfNeeded: identity))])
    }
    internal func hitQuery(_ name: String, _ point: CGPoint) -> LoomRustReader? {
        presentedPage?.observe([.string(name), .double(point.x), .double(point.y)])
    }
    func hitID(at point: CGPoint, where matches: (String) -> Bool) -> String? {
        guard var reply = hitQuery("hitIDs", point) else { return nil }
        while let id = reply.text() { if matches(id) { return id } }
        return nil
    }
    internal func hitsControl(at point: CGPoint) -> Bool { hitQuery("control", point)?.firstFlag == true }
    func pageTakesClick(at point: CGPoint) -> Bool { hitQuery("takesClick", point)?.firstFlag == true }
    func hitsDrag(at point: CGPoint) -> Bool { hitQuery("hitDrag", point)?.firstFlag == true }
    func hitsHorizontalScroll(at point: CGPoint) -> Bool { hitQuery("hitStrip", point)?.firstFlag == true }
    func linkTarget(at point: CGPoint) -> String? {
        #if LOOM_PORTABLE
        return (self as? LoomView)?.textLink(at: point)?.target
        #else
        return (self as? LoomMacPageView)?.link(at: point)?.target
        #endif
    }
    func link(at point: CGPoint) -> (target: String, frame: CGRect)? {
        #if os(macOS) && !LOOM_PORTABLE
        return (self as? LoomMacPageView)?.link(at: point)
        #else
        return linkTarget(at: point) == nil ? nil : (self as? LoomView)?.surface.text(at: point)?.link
        #endif
    }
    var pageEnvironment: LoomEnvironment? { runtime.environment }
    func publish(_ name: String, _ value: Value) { runtime.publish(name, value) }
    var userActions: UInt64 { runtime.userActions }
    var userActionUptime: Double { runtime.userActionUptime }
    var isHandlingDirectInput: Bool { runtime.isHandlingDirectInput }
    func stopSources() { runtime.stopSources() }
    func cancelScheduledActions() { runtime.cancelScheduledActions() }
    func cancelPendingAwaits() { runtime.cancelPendingAwaits() }

    func revealRow(_ key: String, within scope: String, topInset: CGFloat, direction: Int? = nil, previous: String? = nil) {
        guard let page = presentedPage,
              var reader = page.observe([.string("keyboardRow"), .string(scope), .string(key), .double(topInset), direction.map(Value.int) ?? .null, previous.map(Value.string) ?? .null]),
              let y = reader.double(), reader.isAtEnd else { return }
        scrollRows(in: scope, to: y, animated: false)
    }

    func rowLayout(in scope: String) -> LoomListLayout? {
        guard var reply = presentedPage?.observe([.string("pinRows"), .string(scope), .string("mounted")]),
              let origin = reply.double(), let count = reply.count() else { return nil }
        var offsets: [CGFloat] = [], heights: [CGFloat] = [], displayed: [Int: Value] = [:]
        for _ in 0..<count {
            guard let offset = reply.double(), let height = reply.double() else { return nil }
            offsets.append(offset)
            heights.append(height)
        }
        while !reply.isAtEnd {
            guard let index = reply.count(), index < count, let key = reply.value() else { return nil }
            displayed[index] = key
        }
        return LoomListLayout(originY: origin, rowOffsets: offsets, rowHeightList: heights, displayedKeys: displayed)
    }

    func renderedRows(presentation _: Bool = false) -> [LoomRenderedRow] { rows(nil, []) }
    func visibleRows(within scope: String? = nil) -> [LoomRenderedRow] {
        #if LOOM_PORTABLE
        let view = self as? LoomView
        let r = visibleRect, top = Double(view?.scrollerInsets.top ?? 0)
        #else
        let r = visibleRect, top = 0.0
        #endif
        return rows(scope, [.double(r.minX), .double(r.minY), .double(r.width), .double(r.height), .double(top)])
    }
    func renderedRow(at point: CGPoint, within scope: String? = nil) -> LoomRenderedRow? {
        return rows(scope, [.double(point.x), .double(point.y)]).first
    }
    private func rows(_ scope: String?, _ filter: [Value]) -> [LoomRenderedRow] {
        guard let page = presentedPage,
              var reader = page.observe([.string("renderedRows"), scope.map(Value.string) ?? .null, .null, .double(0)] + filter) else { return [] }
        var rows: [LoomRenderedRow] = []
        while !reader.isAtEnd {
            guard let node = reader.count().flatMap(Int32.init(exactly:)), let index = reader.count(), let key = reader.value(), let rect = reader.rect() else { return [] }
            rows.append(LoomRenderedRow(node: node, index: index, key: key, rect: rect))
        }
        return rows
    }
}

extension LoomPageView {
    func suppressDirectInputIfNeeded(_ event: LoomInputEvent) -> LoomRustSession? {
        let session = runtime
        guard session.trust != .app, LoomDeveloperInput.matches(event) else { return nil }
        session.beginSuppressingDirectInput()
        return session
    }
}
