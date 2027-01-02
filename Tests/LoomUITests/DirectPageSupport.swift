import AppKit
import LoomApp
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomDesktop) @_spi(LoomTools) @testable import LoomUI

private final class OpenedPage {
    var page: Page
    let events: PageEvents

    init(_ page: Page, _ events: PageEvents) { (self.page, self.events) = (page, events) }
}

private final class SilentEvents: PageEvents {
    func ready(_ page: Page) {}
    func action(_ page: Page, name: String, arguments: [Value]) {}
    func needRows(_ page: Page, list: String, after: RowID?, limit: Int) {}
    func call(_ page: Page, request: Request, library: String, function: String, arguments: [Value]) {}
    func cancel(_ page: Page, request: Request) {}
    func mediaNeeded(_ page: Page, ticket: Ticket, source: String, request: MediaRequest) {}
    func mediaReleased(_ page: Page, ticket: Ticket) {}
    func failed(_ page: Page, failure: PageFailure) {}
}

func openPage(document: Document, context: LoomUIContext, initialState: [String: Value] = [:], frame: CGRect = .zero, images: LoomImageSource? = nil,
              media: LoomNativeControlFactory? = nil, layers: LoomHostedLayerFactory? = nil, trust: LoomTrust = .untrusted, startsSources: Bool = true, rendersInitially: Bool = true,
              hostTextRegistry: LoomHostText? = nil, usesContextInk: Bool = false) -> LoomMacPageView {
    let events = SilentEvents()
    var made: LoomMacPageView?
    let destination = Destination { page, _, values, _ in
        let view = LoomMacPageView(page: page, document: document, context: context, values: values, frame: frame, images: nil, media: media, layers: layers, source: images, trust: trust, texts: hostTextRegistry, usesContextInk: usesContextInk)
        try page.attach(view.session) { [weak view] in view?.apply($0, context: context) }
        made = view
    }
    let direction: LoomApp.Environment.Direction = LoomPlatformView.interfaceRightToLeft ? .rightToLeft : .leftToRight
    guard let page = try? Page("test", destination, initialState, .init(direction: direction, reducedMotion: LoomAccessibilityDisplay.reduceMotion()), events), let made else {
        preconditionFailure("the document of the test does not open")
    }
    made.companions[ObjectIdentifier(OpenedPage.self)] = OpenedPage(page, events)
    if startsSources { made.session.activateSources() }
    if rendersInitially { made.updateNow() }
    return made
}

func openPage(document: Document, theme: LoomTheme = .light, initialState: [String: Value] = [:], frame: CGRect = .zero, images: LoomImageSource? = nil,
              media: LoomNativeControlFactory? = nil, layers: LoomHostedLayerFactory? = nil, trust: LoomTrust = .untrusted, startsSources: Bool = true, rendersInitially: Bool = true,
              hostTextRegistry: LoomHostText? = nil, usesContextInk: Bool = false) -> LoomMacPageView {
    openPage(document: document, context: LoomUIContext(theme: theme, localize: { $0 }), initialState: initialState, frame: frame, images: images, media: media, layers: layers, trust: trust,
             startsSources: startsSources, rendersInitially: rendersInitially, hostTextRegistry: hostTextRegistry, usesContextInk: usesContextInk)
}

func openPage(_ source: String, width: CGFloat = 400, height: CGFloat = 600, theme: LoomTheme = .light, state: [String: Value] = [:], images: LoomImageSource? = nil, trust: LoomTrust = .untrusted, encoded: Bool = false) throws -> LoomMacPageView {
    let document = try LoomCompiler.compile(source)
    return openPage(document: encoded ? try Document(data: document.encoded()) : document, theme: theme, initialState: state, frame: CGRect(x: 0, y: 0, width: width, height: height), images: images, trust: trust)
}

extension LoomUITestCase {
    @nonobjc func hostedPage(_ source: String) throws -> LoomMacPageView {
        let view = openPage(document: try Document(data: LoomCompiler.compile(source).encoded()), frame: CGRect(x: 0, y: 0, width: 400, height: 300))
        keepWindow(view)
        view.updateNow()
        return view
    }

    @nonobjc func hostedPage(_ source: String, configure: (LoomMacPageView) -> Void = { _ in }, media: @escaping LoomNativeControlFactory) throws -> LoomMacPageView {
        let view = openPage(document: try Document(data: LoomCompiler.compile(source).encoded()), frame: CGRect(x: 0, y: 0, width: 300, height: 300), media: media, trust: .app, rendersInitially: false)
        configure(view)
        keepWindow(view, deferred: true)
        view.updateNow()
        return view
    }

    @discardableResult
    @nonobjc func shown(_ view: LoomMacPageView) -> LoomMacPageView {
        keepWindow(view)
        view.updateNow()
        return view
    }
}

final class ReadPage {
    var elements: [UInt64: Element] = [:], root: Element?

    func read(_ view: LoomMacPageView) {
        var branch: [Element] = [], next: [UInt64: Element] = [:]
        view.session.document.inspect(true, { view.session.handle?.observe($0) }, keeping: { elements[$0] }) { identity, element, depth, _ in
            view.readScroll(of: element, identity)
            branch.removeLast(max(0, branch.count - depth))
            element.children = []
            element.adoptSlot(element.frame, under: branch.last)
            branch.last?.children.append(element)
            branch.append(element)
            next[identity] = element
            return true
        }
        withExtendedLifetime(elements) { (elements, root) = (next, branch.first) }
    }
}

extension LoomMacPageView {
    var read: ReadPage {
        if let kept = companions[ObjectIdentifier(ReadPage.self)] as? ReadPage { return kept }
        let made = ReadPage()
        companions[ObjectIdentifier(ReadPage.self)] = made
        return made
    }

    func readElements() -> Element? {
        if hasPendingUpdate { updateNow() }
        let read = read
        if traceFrame == nil { traceFrame = { [weak read] in read?.read($0) } }
        read.read(self)
        return read.root
    }

    var tree: Element! { readElements() }

    private func instance(_ element: Element) -> Value? { read.elements.first { $0.value === element }.map { .int(Int(truncatingIfNeeded: $0.key)) } }

    func element(id: String) -> Element? { readElements().flatMap { automationElement(id, in: $0) } }
    func elements(where matches: (Element) -> Bool, limit: Int = .max) -> [Element] { readElements().map { RenderedInspection.elements(in: $0, limit: limit, where: matches) } ?? [] }
    func rect(of element: Element) -> CGRect { element.frame }
    func absoluteFrame(_ element: Element) -> CGRect { element.frame }
    func findTappable(_ query: String) -> Element? { readElements().flatMap { AutomationInspectionPolicy.findTappable(in: $0, query: query) { $0.isInteractive(nativeKinds: []) } } }
    func tap(_ element: Element, at local: CGPoint? = nil) { _ = automationTap(element, at: local) }
    func firstScroll() -> Element? { elements(where: { $0.kind == .scroll }, limit: 1).first }
    func scrollElement(id: String) -> Element? { element(id: id) }
    func scrollPosition() -> LoomScrollPosition? { rowPosition() }
    func scrollPosition(id: String) -> LoomScrollPosition? { rowPosition(in: id) }

    func scroll(_ element: Element, by distance: CGFloat, animated: Bool = false) {
        guard let owner = instance(element) else { return }
        _ = session.request([.string("scrollFlight"), owner, .double(distance), .bool(animated)], observing: true)
        session.dirty = true
        needsLayout = true
        updateNow()
    }

    func setScrollPosition(_ position: LoomScrollPosition?, updateImmediately: Bool = true) { holdRows(in: firstScroll()?.style.id ?? "", at: position, updatesNow: updateImmediately) }
    func setScrollPosition(_ position: LoomScrollPosition?, inScrollWithID id: String, updateImmediately: Bool = true) { holdRows(in: id, at: position, updatesNow: updateImmediately) }
    func snapshot(id: String) -> LoomPixelImage? { snapshot(id: id, scale: nil) }
    func focus(_ element: Element) { _ = focusField(id: element.style.id) }
    func reveal(id: String) -> Bool { reveal(id: id, animated: false, flash: false) }
    func startSources() { session.activateSources() }

    func scroll(_ element: Element, toOffset offset: CGFloat, animated: Bool = false) { scroll(element, by: offset - element.scrollPosition) }

    func scrollWheel(with event: NSEvent, at point: CGPoint) {
        guard let wheel = event.cgEvent?.copy() else { return }
        let place = convert(point, to: nil)
        wheel.location = CGPoint(x: place.x, y: CGDisplayBounds(CGMainDisplayID()).height - place.y)
        NSEvent(cgEvent: wheel).map { scrollWheel(with: $0) }
        updateNow()
    }

    @discardableResult func handle(_ name: String, _ arguments: [Value] = []) -> Bool {
        defer { updateNow() }
        return session.handle(name, arguments)
    }

    @discardableResult func focusField(id: String) -> Bool { focusField(id: id, selectAll: false) }

    @discardableResult func automationKey(_ name: String) -> Bool {
        guard let chord = LoomKeyChord(name),
              let event = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: NSEvent.ModifierFlags(rawValue: chord.modifiers.rawValue), timestamp: 0, windowNumber: window?.windowNumber ?? 0,
                                           context: nil, characters: chord.characters, charactersIgnoringModifiers: chord.characters, isARepeat: false, keyCode: chord.keyCode) else { return false }
        keyDown(with: event)
        return true
    }

    func update(context: LoomUIContext, document: Document? = nil) {
        let settings = LoomApp.Environment(direction: LoomPlatformView.interfaceRightToLeft ? .rightToLeft : .leftToRight, reducedMotion: LoomAccessibilityDisplay.reduceMotion())
        guard let document, document != session.document, let opened = companions[ObjectIdentifier(OpenedPage.self)] as? OpenedPage else {
            apply(settings, context: context)
            return updateNow()
        }
        let interrupted = landing?.reply
        let destination = Destination { [unowned self] page, _, values, _ in
            try replace(document, on: page, context: context, values: values, images: nil)
            try page.attach(session) { [weak self] in self?.apply($0, context: context) }
        }
        guard let next = try? Page("test", destination, LoomReloadState.slots(of: session), settings, opened.events) else { return }
        opened.page = next
        session.activateSources()
        updateNow()
        interrupted?(false)
    }

    func mountedLayer(_ id: String) -> LoomLayer? { attachmentLayers(id: id).lazy.compactMap(loomLayer).first }
}

func layer(_ view: LoomMacPageView, _ id: String) throws -> LoomLayer { try XCTUnwrap(view.mountedLayer(id)) }

func pixels(_ view: LoomMacPageView) throws -> Data { try picture(of: XCTUnwrap(view.layer), view.bounds) }

func natives(_ view: LoomMacPageView) -> [NSView] {
    view.slots.elements.compactMap { ($0.renderObject as? LoomNativeControl)?.view }.sorted { ($0.frame.minY, $0.frame.minX) < ($1.frame.minY, $1.frame.minX) }
}

func element(_ view: LoomMacPageView, id: String) -> Element { view.element(id: id)! }

func layer(_ view: LoomMacPageView, id: String) throws -> LoomLayer { try layer(view, id) }

func texts(_ view: LoomMacPageView) -> [String] { view.elements(where: { $0.kind == .text }).map(\.style.text) }

func text(_ view: LoomMacPageView) -> Element? { view.elements(where: { $0.kind == .text }, limit: 1).first }

func fill(_ view: LoomMacPageView, _ id: String) throws -> CGColor? { try XCTUnwrap(view.attachmentLayer(id: id)).backgroundColor }

final class TestPlayer: LoomHostedLayer {
    let layer = CALayer()
    let key: String
    let playbackVisibleAncestorID: String?
    var playable: [Bool] = []
    static var live = 0

    init(key: String, playbackVisibleAncestorID: String? = nil) {
        self.key = key
        self.playbackVisibleAncestorID = playbackVisibleAncestorID
        TestPlayer.live += 1
    }

    deinit { TestPlayer.live -= 1 }

    func update(_ element: Element, size: CGSize, scale: CGFloat, space: CGColorSpace, theme: LoomTheme) {}
    var playsMedia: Bool { true }
    func setPlayable(_ playable: Bool) { self.playable.append(playable) }
}
