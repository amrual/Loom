import LoomGeometry
import Foundation

public struct Dirty: OptionSet {
    public let rawValue: UInt8
    public init(rawValue: UInt8) { self.rawValue = rawValue }
    public static let paint = Dirty(rawValue: 1)
    public static let layout = Dirty(rawValue: 2)
    public static let children = Dirty(rawValue: 4)
    public static let created = Dirty(rawValue: 8)
    public static let inserted = Dirty(rawValue: 16)
    public static let moved = Dirty(rawValue: 128)
}

final class ScrollState {
    weak var factsPage: LoomRustSession?

    func readFacts() {
        guard let page = factsPage, let id = pageInstance else { return }
        factsPage = nil
        guard var reader = page.handle?.observe([.string("listFacts"), .int(Int(truncatingIfNeeded: id))]),
              let heights: [CGFloat] = reader.items(minimum: 8, { $0.double().map { $0 < 0 ? 0 : LoomRowGeometry.stored(CGFloat($0)) } }),
              let sections = reader.counts(), reader.isAtEnd else { return }
        if !heights.isEmpty { rowHeights = heights }
        sectionRows = sections
    }

    func adoptRows(_ count: Int, positions: inout LoomRustReader, heights: inout LoomRustReader) -> Bool {
        factsPage = nil
        rowOffsets.removeAll(keepingCapacity: true)
        rowHeights.removeAll(keepingCapacity: true)
        rowOffsets.reserveCapacity(count)
        rowHeights.reserveCapacity(count)
        for _ in 0..<count {
            guard let position = positions.double(), let height = heights.double() else { return false }
            rowOffsets.append(CGFloat(position))
            rowHeights.append(CGFloat(height))
        }
        return true
    }

    var insetTop: CGFloat = 0, insetBottom: CGFloat = 0
    var contentSize: CGSize = CGSize.zero
    var pageInstance: UInt64?
    var rowMoves: [RowMoves]?
    var pageHeader: (index: Int, dy: CGFloat)?
    weak var headerPage: LoomRustSession?
    weak var headerScroll: Element?
    var headerOffset: CGFloat = 0
    var renderedRange: Range<Int> = 0..<0
    var scrollOffset: CGPoint = CGPoint.zero
    var lazyRows: [Element?]? = nil
    var rowOffsets: [CGFloat] = []
    var rowHeights: [CGFloat] = []
    var offsetsValid: Bool = false
    var totalHeight: CGFloat = 0
    var choice: Int = 0
    var revealed: String?, revealFromX: CGFloat = .nan
    var pagerOffset: CGFloat = 0, pagerShown: Int = -1, pagerKeep: Int = -1
    var stickyNodes: [Int32] = []
    var sectionRows: [Int]? = nil
    var gridColumns = 0
    var sticksToBottom = true
    var contentLead: CGFloat = 0
    var elastic = false
}

struct UnownedElement {
    unowned let element: Element
}

public final class ElementLink {
    fileprivate var target: UnownedElement?
    var actionID: Int?

    fileprivate init(_ element: Element) {
        target = UnownedElement(element: element)
    }

    public var element: Element? { target?.element }
}

public final class Element {
    private var scroll: ScrollState?
    public var fitsChoice: Int { get { scroll?.choice ?? 0 } set { if newValue != 0 || scroll != nil { scrollState.choice = newValue } } }
    public var contentInsetTop: CGFloat {
        get {
            if case let .record(r) = storedStyle.contentInsets, let top = r["top"].flatMap(Style.finite) { return top }
            return scroll?.insetTop ?? 0
        }
        set { scrollState.insetTop = newValue }
    }
    public var contentInsetBottom: CGFloat {
        get {
            if case let .record(r) = storedStyle.contentInsets, let bottom = r["bottom"].flatMap(Style.finite) { return bottom }
            return scroll?.insetBottom ?? 0
        }
        set { scrollState.insetBottom = newValue }
    }
    public var hasStyleContentInsets: Bool {
        if case .record = storedStyle.contentInsets { return true }
        return false
    }
    public var styleScrollerInsets: (top: CGFloat, bottom: CGFloat)? {
        guard case let .record(r) = storedStyle.scrollerInsets else { return nil }
        return (r["top"].flatMap(Style.finite) ?? 0, r["bottom"].flatMap(Style.finite) ?? 0)
    }
    public var anchorsBottom: Bool { kind == .scroll && style.anchor.asString == "bottom" }
    public var sticksToBottom: Bool { get { anchorsBottom && (scroll?.sticksToBottom ?? true) } set { if anchorsBottom { scrollState.sticksToBottom = newValue } } }
    public var maxScrollOffset: CGFloat { max(0, contentSize.height - frame.height) }
    public var scrollsContent: Bool { kind == .scroll ? contentSize.height > frame.height : kind == .hscroll && !(style.pager && style.disabled) && contentSize.width > frame.width }
    public var elasticOffsets: Bool { get { scroll?.elastic ?? false } set { if newValue || scroll != nil { scrollState.elastic = newValue } } }
    public var contentLead: CGFloat { get { scroll?.contentLead ?? 0 } set { if newValue != 0 || scroll != nil { scrollState.contentLead = newValue } } }

    private var scrollState: ScrollState {
        if let s = scroll { return s }
        let s = ScrollState()
        scroll = s
        return s
    }
    public var contentSize: CGSize { get { scroll?.contentSize ?? CGSize.zero } set { scrollState.contentSize = newValue } }
    package internal(set) var scrollInstance: UInt64? { get { scroll?.pageInstance } set { scrollState.pageInstance = newValue } }
    package var headerPin: (index: Int, dy: CGFloat)? {
        get {
            if let state = scroll, let page = state.headerPage, let id = state.pageInstance,
               let offset = state.headerScroll?.scrollOffset.y, state.headerOffset != offset,
               var reply = page.handle?.observe([.string("headerAt"), .int(Int(truncatingIfNeeded: id)), .double(offset)]),
               let index = reply.count(), let dy = reply.double(), reply.isAtEnd {
                state.headerOffset = offset
                state.pageHeader = index < rowCount ? (index, CGFloat(dy)) : nil
            }
            return scroll?.pageHeader
        }
        set { scrollState.pageHeader = newValue }
    }
    public var renderedRange: Range<Int> { get { scroll?.renderedRange ?? 0..<0 } set { scrollState.renderedRange = newValue } }
    public var scrollOffset: CGPoint { get { scroll?.scrollOffset ?? CGPoint.zero } set { scrollState.scrollOffset = newValue } }

    public var lazyRows: [Element?]? {
        get { scroll?.lazyRows }
        _modify { yield &scrollState.lazyRows }
        set { scrollState.lazyRows = newValue }
    }

    package func isLazyRowRealized(_ index: Int) -> Bool { scroll?.lazyRows?[index] != nil }

    public var rowOffsets: [CGFloat] {
        get { scroll?.rowOffsets ?? [] }
        _modify { yield &scrollState.rowOffsets }
        set { scrollState.rowOffsets = newValue }
    }
    public var rowHeightList: [CGFloat] { rowHeights }
    var rowHeights: [CGFloat] {
        get { scroll?.readFacts(); return scroll?.rowHeights ?? [] }
        _modify { yield &scrollState.rowHeights }
        set { scrollState.rowHeights = newValue }
    }
    var lazyState: ScrollState { scrollState }
    public internal(set) var offsetsValid: Bool {
        get { scroll?.offsetsValid ?? false }
        set { scrollState.offsetsValid = newValue }
    }
    var stickyNodes: [Int32] { get { scroll?.stickyNodes ?? [] } set { scrollState.stickyNodes = newValue } }
    public internal(set) var sectionRows: [Int]? { get { scroll?.readFacts(); return scroll?.sectionRows } set { if newValue != nil || scroll != nil { scrollState.sectionRows = newValue } } }
    var gridColumns: Int {
        get { scroll?.gridColumns ?? 0 }
        set { if newValue != 0 || scroll != nil { scrollState.gridColumns = newValue } }
    }
    package var totalHeight: CGFloat { get { scroll?.totalHeight ?? 0 } set { scrollState.totalHeight = newValue } }
    var revealed: String? { get { scroll?.revealed } set { scrollState.revealed = newValue } }
    public func takeRevealAnimation() -> CGFloat? {
        guard let s = scroll, !s.revealFromX.isNaN else { return nil }
        let from = s.revealFromX
        s.revealFromX = .nan
        return from
    }
    public var revealAnimationFrom: CGFloat { get { scroll?.revealFromX ?? .nan } set { scrollState.revealFromX = newValue } }
    public var isPager: Bool { kind == .hscroll && style.pager }
    public var pageCount: Int { layoutChildren.count }
    public var selectedPage: Int {
        let value = storedStyle.value, last = value > 0 ? pageCount - 1 : 0
        return last > 0 ? (value >= Double(last) ? last : Int(value)) : 0
    }
    public var pagerOffset: CGFloat { get { scroll?.pagerOffset ?? 0 } set { scrollState.pagerOffset = newValue } }
    public var pagerKeep: Int { get { scroll?.pagerKeep ?? -1 } set { scrollState.pagerKeep = newValue } }
    var pagerShown: Int { get { scroll?.pagerShown ?? -1 } set { scrollState.pagerShown = newValue } }
    package func adoptPager(selected: Int, keeping: Int) {
        (storedStyle.value, pagerShown, pagerKeep) = (Double(selected), selected, keeping)
    }
    public func pageAttached(_ page: Element) -> Bool {
        let pages = layoutChildren
        let keep = pagerKeep
        return !pages.isEmpty && (pages[selectedPage] === page || pages.indices.contains(keep) && pages[keep] === page)
    }

    public let node: Int32
    private var storage: LoomMediaSlot
    public var slot: LoomMediaSlot {
        _read {
            if kind == .media, parent != nil { _ = link }
            yield storage
        }
    }
    public var kind: NodeKind { storage.kind }
    public var hitFlags: UInt8 = 0
    private var cachedLayoutParentKind: NodeKind??
    var storedStyle: Style {
        _read { yield storage.properties }
        _modify { yield &storage.properties }
    }
    @inlinable public var style: ElementStyle { ElementStyle(self) }
    @inline(__always) package func withStyle<R>(_ body: (borrowing Style) -> R) -> R { body(storedStyle) }

    @inline(__always)
    func updateStyle(_ body: (inout Style) -> Void) {
        var s = Style()
        swap(&s, &storedStyle)
        body(&s)
        swap(&s, &storedStyle)
    }

    package func attach(to parent: Element) { self.parent = parent; parent.childStorage.append(self) }
    private var childStorage: [Element] = []
    var storedChildren: [Element] {
        _read { yield childStorage }
        _modify {
            defer { if isLazy { orderRealizedRows() } }
            yield &childStorage
        }
    }

    func orderRealizedRows() {
        guard childStorage.count > 1 else { return }
        let keys = childStorage.map { $0.locals.last?.asInt ?? 0 }
        guard zip(keys, keys.dropFirst()).contains(where: >) else { return }
        children = keys.indices.sorted { (keys[$0], $0) < (keys[$1], $1) }.map { childStorage[$0] }
        forgetLayoutChildren()
    }

    private var storedParent: UnownedElement?
    public package(set) var children: [Element] {
        get { childStorage }
        _modify {
            dropLayoutChildren()
            yield &childStorage
        }
    }
    public internal(set) var parent: Element? { get { storedParent?.element } set { storedParent = newValue.map(UnownedElement.init); cachedLayoutParentKind = nil } }
    var storedKey: Value = .null
    public var dirty: Dirty = [.created]
    private var storedBits = Element.layoutBit | Element.subtreeBit
    public internal(set) var key: Value {
        get { storedKey }
        set {
            var value = newValue
            swap(&value, &storedKey)
        }
    }
    public internal(set) var locals: [Value]
    static let renderedBit: UInt8 = 0x02
    private static let layoutBit: UInt8 = 0x04
    private static let subtreeBit: UInt8 = 0x08
    static let measuredBit: UInt8 = 0x20

    @inline(__always)
    func bit(_ mask: UInt8) -> Bool { storedBits & mask != 0 }

    @inline(__always)
    func setBit(_ mask: UInt8, _ on: Bool) { if on { storedBits |= mask } else { storedBits &= ~mask } }

    static let directionRTL: UInt8 = 0x10
    static let directionMirrored: UInt8 = 0x20
    static let directionMask: UInt8 = 0x30
    var storedDirection: UInt8 { get { hitFlags & Element.directionMask } set { hitFlags = (hitFlags & ~Element.directionMask) | newValue } }
    public var rightToLeft: Bool { storedDirection & Element.directionRTL != 0 }
    public var mirroredInParent: Bool { storedDirection & Element.directionMirrored != 0 }
    public internal(set) var styleStamp: UInt32 = 0

    public internal(set) var frame: CGRect {
        get { storage.frame }
        set { storage.frame = newValue }
    }
    public internal(set) var awaitsMeasure: Bool { get { !bit(Element.measuredBit) } set { setBit(Element.measuredBit, !newValue) } }
    public var awaitsLayout: Bool { awaitsMeasure || needsLayout || subtreeNeedsLayout }
    public var renderObject: AnyObject?
    public var textLayout: AnyObject?
    var subtreeInvalidated = false
    public var rendered: Bool { get { bit(Element.renderedBit) } set { setBit(Element.renderedBit, newValue) } }

    init(node: Int32, kind: NodeKind, locals: [Value] = []) {
        self.node = node
        self.storage = LoomMediaSlot(kind: kind)
        self.traits = kind.traits
        self.locals = locals
    }

    var canReleaseStorage: Bool {
        renderObject == nil && childStorage.allSatisfy(\.canReleaseStorage)
    }

    func releaseStorage(into spare: inout [Int32: [Element]]) {
        dropLayoutChildren()
        storage.storedLink?.target = nil
        storage.storedLink = nil
        scroll = nil
        cachedLayoutParentKind = nil
        storedParent = nil
        while var child = childStorage.popLast() {
            child.parent = nil
            if isKnownUniquelyReferenced(&child) { child.releaseStorage(into: &spare) }
        }
        textLayout = nil
        textStamp = .max
        frame = .zero
        storedBits = Element.layoutBit | Element.subtreeBit
        hitFlags = 0
        subtreeInvalidated = false
        dirty = [.created]
        storedKey = .null
        locals.removeAll()
        storedStyle = Style()
        spare[node, default: []].append(self)
    }

    deinit {
        storage.storedLink?.target = nil
        var i = 0
        while i < children.count {
            children[i].parent = nil
            i += 1
        }
    }

    public var link: ElementLink {
        if let link = storage.storedLink { return link }
        let link = ElementLink(self)
        storage.storedLink = link
        return link
    }

    fileprivate(set) var cachedLayoutChildren: [Element]?
    func dropLayoutChildren() {
        cachedLayoutChildren = nil
    }

    func forgetLayoutChildren() {
        dropLayoutChildren()
        var next = parent
        while let e = next {
            e.dropLayoutChildren()
            if !e.isTransparent { break }
            next = e.parent
        }
    }
    public var isLazy: Bool { lazyRows != nil }
    package var hasExtendedStyle: Bool { storedStyle.rare != nil }
    public var rowCount: Int { lazyRows?.count ?? 0 }

    public func invalidateSubtreeLayout() {
        if storedParent == nil { subtreeInvalidated = true }
        invalidateBranch()
    }

    public func invalidateLayout() {
        storedBits |= Element.layoutBit
        clearMeasurement()
        var next = parent
        while let e = next { e.clearMeasurement(); next = e.parent }
    }

    private func clearMeasurement() {
        awaitsMeasure = true
        storedBits |= Element.subtreeBit
    }

    private func invalidateBranch() {
        storedBits |= Element.layoutBit
        clearMeasurement()
        for c in childStorage { c.invalidateBranch() }
    }

    public var layoutChildren: [Element] {
        if let c = cachedLayoutChildren { return c.isEmpty ? [] : c }
        if !childStorage.contains(where: { $0.isTransparent || $0.storedStyle.hidden }) {
            cachedLayoutChildren = childStorage
            return childStorage
        }
        var r: [Element] = []
        r.reserveCapacity(children.count)
        appendLayoutChildren(into: &r)
        cachedLayoutChildren = r
        return r
    }

    private func appendLayoutChildren(into r: inout [Element]) {
        for c in childStorage where !c.storedStyle.hidden {
            if c.isTransparent { c.appendLayoutChildren(into: &r) }
            else { r.append(c) }
        }
    }

    public var chosenAlternative: Element? {
        guard selectsChild else { return nil }
        let c = layoutChildren
        return fitsChoice < c.count ? c[fitsChoice] : nil
    }

    @inlinable public func hostsChosenAlternative(_ child: Element) -> Bool {
        if selectsChild { return hostsFitsChoice(child) }
        if isTransparent, layoutParentKind == .fits, let owner = layoutParent {
            return owner.hostsFitsChoice(child)
        }
        return true
    }

    @usableFromInline func hostsFitsChoice(_ child: Element) -> Bool {
        guard let chosen = chosenAlternative else { return false }
        if child === chosen { return true }
        return child.isTransparent && child.layoutChildren.contains { $0 === chosen }
    }

    public func isShown(in root: Element) -> Bool { visible(in: root) }
    public var isInactiveAlternative: Bool { !visible(in: nil) }

    @inline(__always) private func visible(in root: Element?) -> Bool {
        var child = self
        while root == nil || !child.storedStyle.hidden {
            guard let next = child.parent else { return root == nil || child === root }
            guard next.hostsChosenAlternative(child) else { break }
            child = next
        }
        return false
    }

    public var effectiveFont: FontSpec {
        var f = style.font
        var p = parent
        while let x = p {
            if x.storedStyle.fontSet { f = f.merged(with: x.storedStyle.font) }
            p = x.parent
        }
        return f
    }

    public var effectiveForeground: ColorRef? {
        var p: Element? = self
        while let x = p {
            if let c = x.storedStyle.foreground { return c }
            p = x.parent
        }
        return nil
    }

    public var textStamp: UInt32 = .max
    @usableFromInline let traits: UInt16
    var needsLayout: Bool { get { bit(Element.layoutBit) } set { setBit(Element.layoutBit, newValue) } }
    var subtreeNeedsLayout: Bool { get { bit(Element.subtreeBit) } set { setBit(Element.subtreeBit, newValue) } }

    public var layoutParentKind: NodeKind? {
        if let k = cachedLayoutParentKind { return k }
        guard let direct = parent?.kind else { return nil }
        if direct.isTransparent { return layoutParent?.kind }
        cachedLayoutParentKind = .some(direct)
        return direct
    }

    @usableFromInline var isTransparent: Bool { traits & 1 != 0 }
    @usableFromInline var selectsChild: Bool { traits & 1024 != 0 }

    public var insetsLayer: Bool {
        traits & 32 != 0 || traits & 2048 != 0 && !storedStyle.vertical && (storedStyle.lineWidth == nil || storedStyle.linear.isNull)
    }


    public var layoutParent: Element? {
        var p = parent
        while let e = p, e.isTransparent { p = e.parent }
        return p
    }

    public var needsLayer: Bool {
        traits & 8 != 0 || traits & 16 != 0 && storedStyle.needsLayer
    }

    public var isInBusySubtree: Bool {
        var p: Element? = self
        while let e = p {
            if e.storedStyle.busy { return true }
            p = e.parent
        }
        return false
    }

    public func forEachDescendant(_ body: (Element) -> Void) {
        for c in children {
            body(c)
            c.forEachDescendant(body)
        }
    }

    package func forEachInSubtree(_ body: (Element) -> Void) {
        body(self)
        forEachDescendant(body)
    }

    package func descendant(id: String) -> Element? {
        for child in children {
            if child.style.id == id { return child }
            if let found = child.descendant(id: id) { return found }
        }
        return nil
    }

    public var subtreeCount: Int {
        var n = 1
        for c in children { n += c.subtreeCount }
        return n
    }
}

public extension LoomRuntimeDelegate {
    var loomCallOrigin: AnyObject { self }
}

public protocol LoomRuntimeDelegate: AnyObject {
    var loomCallOrigin: AnyObject { get }
    func loomRuntime(_ runtime: LoomRustSession, emitted name: String, args: [Value])
    func loomRuntimeNeedsFlush(_ runtime: LoomRustSession)
    func loomRuntimeWillScheduleActions(_ runtime: LoomRustSession)
}

package struct LoomLazyRowMove {
    package let list: Element
    package let key: Value
    let oldIndex: Int
}

public struct UpdateResult {
    public var changed: [Element] = []
    public var removed: [Element] = []
    public var needsLayout = false
    public var animation: Double = 0
    public var animationCurve: LoomCurve?
    package var lazyRowMoves: [LoomLazyRowMove] = []
    package var changesChildren = false
}

public struct LoomMediaSlot {
    public let kind: NodeKind
    public internal(set) var frame: CGRect
    var properties: Style
    fileprivate var storedLink: ElementLink?

    package init(kind: NodeKind, frame: CGRect = .zero, properties: Style = Style()) {
        self.kind = kind
        self.frame = frame
        self.properties = properties
    }

    public var image: String { properties.image }
    public var id: String { properties.id }
    public var value: Double { properties.value }
    public var tint: ColorRef? { properties.tint }
    public var foreground: ColorRef? { properties.foreground }
    public var opacity: CGFloat { properties.opacity }
    public var corners: Value { properties.corners }
    public var cornerRadius: CGFloat { properties.cornerRadius }
    public var accessibilityLabel: String { properties.accessibilityLabel }
    public var embedState: Value { properties.embedState }
    public var playback: Value { properties.playback }
    public var background: ColorRef? { properties.background }
    public var isSelectable: Bool { properties.selectable }
    public var animatesOpacity: Bool { (properties.keyframes?.values["opacity"]?.count ?? 0) > 1 }
    public var text: String { secretField.isEmpty ? properties.text : "" }
    public var prefix: String { properties.prefix }
    public var suffix: String { properties.suffix }
    public var placeholder: String { properties.placeholder }
    public var placeholderLines: Int { properties.placeholderLines }
    public var lineLimit: Int { properties.lineLimit }
    public var limit: Int { properties.limit }
    public var allow: String { properties.allow }
    public var secure: Bool { properties.secure }
    public var secretField: String { properties.secretField }
    public var disabled: Bool { properties.disabled }
    public var hidden: Bool { properties.hidden }
    public var rich: Value { properties.rich }
    public var font: FontSpec { properties.font }
    public var fontSet: Bool { properties.fontSet }
    public var textAlign: Align { properties.textAlign }
    public var caretColor: ColorRef? { properties.caretColor }
    public var minHeight: CGFloat? { properties.minHeight }
    public var maxHeight: CGFloat? { properties.maxHeight }
    package var surface: LoomSlotSurfacePlan { LoomSlotSurfacePlan(corners: corners, cornerRadius: cornerRadius, mask: properties.mask) }
    package var scaleX: CGFloat { properties.scaleX }
    package var scaleY: CGFloat { properties.scaleY }
    package var animation: Double { properties.animation }
    package var animationCurve: LoomCurve? { properties.animationCurve }
    public var scrollViewport: (y: CGFloat, height: CGFloat)? {
        var y = frame.minY, node = storedLink?.element?.layoutParent
        while let current = node {
            if current.kind.isScroll { return (y - current.scrollOffset.y, current.frame.height) }
            y += current.frame.minY
            node = current.layoutParent
        }
        return nil
    }
    public func ancestorValue<Result>(_ resolve: (String) -> Result?) -> Result? {
        var next = storedLink?.element?.parent
        while let current = next {
            if let result = resolve(current.style.id) { return result }
            next = current.parent
        }
        return nil
    }
}
