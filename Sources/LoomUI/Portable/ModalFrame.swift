import Foundation
import LoomApp; import LoomCore
import LoomNavigation

final class ModalFrame {
    let page: any LoomPageView
    let box = LoomPresentationHost(frame: .zero)
    var isMorphing = false
    var onUpdate: (() -> Void)?
    private var lastSize = CGSize.zero

    init(_ page: any LoomPageView) {
        self.page = page
        page.autoresizingMask = [.width, .height]
        if let view = page as? LoomView {
            view.nativesFollowPaintOrder = true
            view.usesWindowPointerForPressTarget = { $0.kind == .button }
        }
        page.backgroundToken = "clear"
        page.acceptsFocus = false
        (box.followsElementFrame, box.blocksMisses) = (true, true)
    }

    private var hasPresentedBox: Bool {
        #if os(macOS) && !LOOM_PORTABLE
        if let direct = page as? LoomMacPageView { return direct.hasPresentedHost }
        #endif
        return (page as? LoomView)?.presentationRoutes.isEmpty == false
    }

    func open() {
        page.onUpdate = { [weak self, next = page.onUpdate] metrics in
            next?(metrics)
            self?.syncBox()
            self?.onUpdate?()
        }
        Self.joinRunLoopCommit()
        syncBox()
        if !hasPresentedBox || page.hasPendingUpdate { page.updateNow() }
        box.frame = boxFrame
    }

    func hides(_ area: CGRect) -> Bool {
        guard !page.isHidden, page.frame.contains(area) else { return false }
        let alpha = { (color: ColorRef) in self.page.theme.color(color, default: "clear").alpha }
        if let view = page as? LoomView { return LoomWindowCover.hides(page.bounds, by: view.runtime.root, frame: { view.rect(of: $0) }, alpha: alpha) }
        #if os(macOS) && !LOOM_PORTABLE
        return page.automationElements.map { root in withExtendedLifetime(root) { LoomWindowCover.hides(page.bounds, by: root, frame: \.frame, alpha: alpha) } } ?? false
        #else
        return false
        #endif
    }

    @discardableResult
    func resize(to size: CGSize) -> Bool {
        guard size != lastSize else { return false }
        lastSize = size
        page.runtime.set("bw", .double(Double(size.width)))
        page.runtime.set("bh", .double(Double(size.height)))
        return true
    }

    func reattach(_ view: LoomHost) {
        guard view === box else { return }
        attachBox()
        box.frame = boxFrame
    }

    func set(_ values: [String: Value], animation: (duration: Double, curve: LoomCurve?)? = nil) {
        var changed = false
        for (key, value) in values where self.value(key) != value {
            page.runtime.set(key, value)
            changed = true
        }
        guard changed else { return }
        Self.joinRunLoopCommit()
        if let animation { page.runtime.animateNextFlush(animation.duration, curve: animation.curve) }
        page.updateNow()
    }

    func value(_ key: String) -> Value? { page.runtime.value(of: key) }

    func field(_ key: String, _ name: String) -> Value? { value(key).flatMap { LoomSurfaceValues.field($0, name) } }

    var windowMotion: [(carrier: String, target: LoomKeyframeTarget)] { [("chrome", page), ("box", box)] }

    func play(_ event: String, _ arguments: [Value], onto elements: [String: [String]] = [:],
              moving targets: [(carrier: String, target: LoomKeyframeTarget)] = [], holdsLastFrame: Bool = false, completion: (() -> Void)? = nil) {
        Self.joinRunLoopCommit()
        _ = page.runtime.handle(event, arguments)
        page.updateNow()
        var pending = completion
        let last = completion == nil ? nil : field("moves", "done")?.asString
        for (carrier, target) in targets {
            let ends = carrier == last
            if page.playKeyframes(of: "modal.motion.\(carrier)", onto: target, holdsLastFrame: holdsLastFrame, completesWhenCut: true, completion: ends ? pending : nil) {
                if ends { pending = nil }
            } else { target.removeKeyframes() }
        }
        for (carrier, ids) in elements {
            for layer in ids.flatMap({ id in (page as? LoomView)?.element(id: id)?.appKitLayer.map { [$0] } ?? page.attachmentLayers(id: id) }) {
                if !page.playKeyframes(of: "modal.motion.\(carrier)", onto: layer) { layer.removeKeyframes() }
            }
        }
        pending?()
    }

    private func layout(_ id: String) -> CGRect? { page.pageRect(id, skipHidden: false, layoutOnly: true) }

    private func layoutInBox(_ id: String) -> CGRect? {
        guard let frame = layout(id) else { return nil }
        let origin = boxFrame.origin
        return frame.offsetBy(dx: -origin.x, dy: -origin.y)
    }

    var boxFrame: CGRect { layout("modal.container") ?? .zero }
    var pageFrame: CGRect { layoutInBox("modal.page") ?? clipFrame }
    var clipFrame: CGRect { layoutInBox("modal.content") ?? box.bounds }

    private func syncBox() {
        guard !isMorphing else { return }
        #if os(macOS) && !LOOM_PORTABLE
        if let direct = page as? LoomMacPageView {
            if direct.renderPasses == 0 || layout("modal.container") != nil {
                if box.superview == nil { page.addSubview(box) }
                direct.present("modal.container", in: box)
            } else if direct.hasPresentedHost {
                direct.present("modal.container", in: nil); box.removeFromSuperview()
            }
            return
        }
        #endif
        guard let view = page as? LoomView else { return }
        if let container = view.element(id: "modal.container") {
            guard box.element !== container || view.presentationRoutes.isEmpty else { return }
            if box.superview == nil { view.addSubview(box) }
            view.setPresentationHosts([(container, box)])
        } else if !view.presentationRoutes.isEmpty {
            view.setPresentationHosts([])
            box.removeFromSuperview()
        }
    }
}
