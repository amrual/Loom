#if LOOM_PORTABLE
import Foundation
import LoomApp
import LoomCore
import LoomNavigation

final class LoomPortablePageView: LoomHostView, LoomPageViewing {
    var page: Page?, session: LoomRustSession
    let text: TextSystem, state: LoomPageViewState
    var held: (work: DispatchWorkItem, point: CGPoint)?, windowPress: CGPoint?, pressesEntry = false
    var rowIcons: [String: (holder: LoomPlatformLayer, icon: LoomRevealIcon)] = [:], rowIconSerial = 0, rowsRest = 0.0
    var reveal: (flags: UInt8, id: String)?, composition: LoomApp.Value?
    var secretInputs: [String: (field: LoomSecretField, input: LoomFieldSecretInput)] = [:]
    let slots = LoomPageSlots()
    var placed: [UInt64: (stamp: LoomHostedStamp, style: Style?, frame: CGRect, clips: [ObjectIdentifier])] = [:]
    var reusableMedia: [String: [LoomNativeControl]] = [:]

    init(_ document: Document, frame: CGRect, trust: LoomTrust, context: LoomUIContext = LoomUIContext(theme: .light, localize: { $0 })) {
        text = TextSystem(theme: context.theme)
        state = LoomPageViewState(theme: context.theme, tokens: LoomDocumentTokenState(document: document, initialState: [:]))
        session = .holding(document, context, [:], text, trust)
        super.init(frame: frame)
        session.delegate = self
    }

    required init(frame: CGRect) { preconditionFailure("A page view needs a document") }

    var reducedMotion: Bool { LoomPlatformView.input.reducesMotion }
    var dragThreshold: CGFloat { LoomPressTravel.dragThreshold }
    var isRightToLeftLayout: Bool { LoomNavigationStage.rightToLeft }
    var scrollElasticity: LoomScrollElasticity { .automatic }
    var makeRevealIcon: LoomRevealIconFactory? { nil }
    var onRevealChange: ((String?) -> Void)? { nil }
    var preservesPointerFocus: ((CGPoint) -> Bool)? { nil }
    var surface: [LoomApp.Value] {
        surface(flags: 0, isRightToLeft: isRightToLeftLayout, insets: state.scrollInsets, resources: state.shaderGeneration, hostsFields: false, showsFields: false, fieldInset: 0)
    }

    override func layout() { present(appearance: false) }
    override func viewDidChangeBackingProperties() { needsLayout = true }
    func updateNow() { layoutIfNeeded() }
    func present(appearance _: Bool) {
        guard page?.closed != true, !bounds.isEmpty else { return }
        if let window { text.scale = window.backingScaleFactor }
        session.deferFlushForRust()
        _ = session.render(surface, [])
    }

    func focus(_ field: (any LoomNativeTextInput)?) -> Bool { window?.makeFirstResponder(field?.view ?? self) != false }
    func takeFocus() { _ = focus(nil) }
    func beep() { LoomModalMorph.beep() }
    func pressReachesWindow(_ cursor: CGPoint?) -> Bool { false }
    func guardTyping(focused: Bool?) {}
    func showCursor(_ name: String, at point: CGPoint) {}
    func tickReveal() {}
    func flashReveal(_ frame: CGRect) {}
    func themeChanged() {}
    func undress(_ view: LoomPlatformView) {}
    func announceFocus() {}
    func putText(_ text: String) {}
    func copySelection(_ text: String, of instance: Int, from start: Int) {}
    func substitute(after typed: String) {}
}
#endif
