import Foundation
import LoomCore
import LoomCoreAnimationCA

extension LoomView {
    public var focusesKeyField: Bool { focusedKeyField != nil }

    var focusedKeyField: LoomKeyFieldLayer? {
        guard let field = (window?.firstResponder as? LoomKeyFieldResponder)?.field, field.view === self else { return nil }
        return field
    }

    func timePicker(at p: CGPoint) -> TimePickerLayer? {
        guard renderer.timePickersCount > 0, let e = uncoveredControl(.timePicker, at: p) else { return nil }
        return e.renderObject as? TimePickerLayer
    }

    func keyFieldResponder(_ e: Element) -> LoomKeyFieldResponder? {
        guard e.kind == .timePicker || e.kind == .codeField || e.kind == .keyEntry, let layer = (rustPage?.hostedInput(for: e) ?? e).renderObject as? LoomKeyFieldLayer else { return nil }
        layer.view = self
        return (layer as? TimePickerLayer)?.responder ?? (layer as? CodeFieldLayer)?.responder ?? (layer as? KeyEntryLayer)?.responder
    }

    func keyEntryCursorName(at p: CGPoint) -> String? {
        keyEntry(at: p) != nil ? "iBeam" : nil
    }

    func resignKeyFieldFocus() {
        guard focusesKeyField else { return }
        performHandling { _ = window?.makeFirstResponder(nil) }
    }

    func timePickerMouseDown(_ p: CGPoint) -> Bool {
        guard let layer = timePicker(at: p) else { return false }
        layer.view = self
        if layer.isEnabled, let index = layer.field(at: layer.convert(p, from: content)) { layer.focus(index) }
        return true
    }

    func resyncEditedKeyFields() {
        let edited = editedKeyFields
        editedKeyFields.removeAll()
        for field in edited {
            if let e = field.owner { field.configure(e, theme: renderer.theme) }
        }
    }

    func screenRect(_ rect: CGRect, in layer: CALayer) -> CGRect {
        guard let window else { return .zero }
        return window.convertToScreen(convert(content.convert(rect, from: layer), to: nil))
    }
}

protocol LoomKeyFieldLayer: LoomLayer, LoomKeyFieldTarget {
    var view: LoomView? { get set }
}

protocol LoomInkedField: LoomLayer {
    var inkPlace: CALayer? { get set }
    var inkLayers: [CALayer] { get }
}

extension LoomInkedField {
    var ink: CALayer { inkPlace ?? self }

    func gatherInk() {
        guard let last = inkLayers.last, ink.sublayers?.last !== last else { return }
        for layer in inkLayers { ink.addSublayer(layer) }
    }
}

extension LoomKeyFieldResponder {
    var field: LoomKeyFieldLayer? {
        get { target as? LoomKeyFieldLayer }
        set { target = newValue }
    }
}

extension LoomKeyFieldLayer {
    var fieldHost: LoomHost? { view }
    var isPassivePreview: Bool { view?.isPassivePreview == true }
    var screenFrame: CGRect { view?.screenRect(bounds, in: self) ?? .zero }

    var isBusy: Bool {
        guard let view, let owner else { return false }
        return view.isBusy(owner)
    }
}

extension KeyEntryLayer: LoomKeyFieldLayer, LoomKeyEntryTarget {
    var selectedText: String { shown.selected }
    var selectedRange: NSRange { shown.utf16Range(shown.selection) }
    var fullRange: NSRange { NSRange(location: 0, length: text.utf16.count) }
    var spokenLabel: String? { label.isEmpty ? nil : label }
    var spokenValue: String? { spoken.isEmpty ? nil : spoken }
    var isUnlocked: Bool { !locked }

    func string(in range: NSRange) -> String { (text as NSString).substring(with: NSIntersectionRange(range, fullRange)) }
    func replaceText(with text: String) { if takesEdits { send(LoomKeyEntry.text("set", text)) } }
    func select(_ range: NSRange) { if takesEdits { send(LoomKeyEntry.select(shown.characterRange(range))) } }

    func takeFocus() {
        guard !isFocused, responder.acceptsFirstResponder else { return }
        view?.window?.makeFirstResponder(responder)
    }

    func confirm() -> Bool {
        guard takesEdits else { return false }
        if let view, let e = owner { view.keyFieldSubmitted(e, text) }
        return true
    }
}

extension LoomKeyEntryAccessibility {
    var entry: KeyEntryLayer? { target as? KeyEntryLayer }
}

final class TimePickerLayer: LoomPageKeyField, LoomKeyFieldLayer, LoomFieldGroupTarget, LoomFieldPartTarget {
    private var input: LoomKeyFieldResponder?
    var responder: LoomKeyFieldResponder {
        if let input { return input }
        let responder = LoomKeyFieldResponder()
        responder.field = self
        input = responder
        return responder
    }
    var speech: LoomTimePickerSpeech {
        LoomTimePickerSpeech(time, label: label) { [environment = view?.runtime.environment] in environment?.localized($0) }
    }
    private(set) var label = ""
    private var available = true
    var isEnabled: Bool { available && !isPassivePreview }
    private(set) var time = LoomTimeValue(hours: 0, minutes: 0)
    private(set) var focusedField: Int?
    private var requestedField: Int?
    private var holdsFocus = false
    private(set) var fieldFrames: [CGRect] = []
    private var fieldElements: [LoomTimeFieldElement] = []
    private var group: LoomTimePickerAccessibility?
    var accessibilityGroup: LoomTimePickerAccessibility {
        if let group { return group }
        let group = LoomTimePickerAccessibility(self)
        self.group = group
        return group
    }

    override var keyResponder: LoomKeyFieldResponder { responder }

    override func reset() {
        super.reset()
        (focusedField, requestedField, holdsFocus) = (nil, nil, false)
        input?.field = nil
        input = nil
        group?.target = nil
        group = nil
        for field in fieldElements { field.target = nil }
        fieldElements.removeAll()
    }

    override func configure(_ e: Element, theme: LoomTheme) {
        label = e.style.accessibilityLabel
        available = !e.style.disabled && !e.style.hidden
        if isFocused, !isEnabled { view?.window?.makeFirstResponder(nil) }
        read()
    }

    private var identity: Value? { owner.flatMap { view?.rustPage?.identity(of: $0) } }

    private func ask(_ point: [Value] = []) -> LoomRustReader? {
        identity.flatMap { view?.rustPage?.observe([.string("timePicker"), $0] + point) }
    }

    private func read() {
        guard var reply = ask(), let count = reply.count(), (2...3).contains(count) else { return }
        var values: [Int] = [], fields: [CGRect] = []
        for _ in 0..<count {
            guard let value = reply.integer(8), let frame = reply.rect() else { return }
            values.append(Int(Int64(bitPattern: value)))
            fields.append(frame)
        }
        guard let focused = reply.byte() else { return }
        time = LoomTimeValue(hours: values[0], minutes: values[1], seconds: count > 2 ? values[2] : nil)
        fieldFrames = fields
        focusedField = holdsFocus && focused != .max ? Int(focused) : nil
        while fieldElements.count > fields.count { fieldElements.removeLast().target = nil }
    }

    var fieldAccessibilityElements: [LoomTimeFieldElement] {
        while fieldElements.count < fieldFrames.count {
            fieldElements.append(LoomTimeFieldElement(self, index: fieldElements.count))
        }
        return fieldElements
    }

    func field(at point: CGPoint) -> Int? {
        guard var reply = ask([.double(point.x), .double(point.y)]), let index = reply.byte(), index != .max else { return nil }
        return Int(index)
    }

    func focus(_ index: Int) {
        guard responder.acceptsFirstResponder, fieldFrames.indices.contains(index) else { return }
        if !isFocused {
            requestedField = index
            if view?.window?.makeFirstResponder(responder) != true { requestedField = nil }
        } else if focusedField != index {
            select(index)
        }
    }

    private func select(_ index: Int) { type([.int(18), .int(index), .int(index + 1)]) }

    override func becameFocused() -> Bool {
        guard isEnabled else { return false }
        holdsFocus = true
        return super.becameFocused()
    }

    override func tookFocus() {
        guard let index = requestedField else {
            read()
            view?.rustPage?.drawAgain()
            return
        }
        requestedField = nil
        select(index)
    }

    override func resignedFocus() {
        (holdsFocus, requestedField) = (false, nil)
        super.resignedFocus()
        focusedField = nil
        view?.rustPage?.drawAgain()
    }

    var acceptsFocus: Bool { available }

    func keyDown(_ event: LoomInputEvent) -> Bool {
        if isFocused, isEnabled {
            type([.int(11), .int(Int(event.keyCode)), .null, .int(event.eventModifiers.contains(.shift) ? 1 << 17 : 0)])
        }
        return true
    }

    override func answered(_ reply: LoomRustReader) {
        var reply = reply
        guard let flags = reply.byte() else { return }
        if flags & 8 != 0 {
            view?.focus(nil)
            view?.window?.makeFirstResponder(view?.acceptsFocus == true ? view : nil)
            return
        }
        let last = focusedField
        read()
        view?.rustPage?.drawAgain()
        if let last, let index = focusedField, index != last { fieldAccessibilityElements[index].announceFocus() }
        guard flags & 32 != 0, let reports = reply.count() else { return }
        for _ in 0..<reports {
            guard reply.count() != nil, reply.byte() != nil, let value = reply.value() else { return }
            show(typed: LoomTimeValue(value))
        }
    }

    private func show(typed: LoomTimeValue) {
        time = typed
        if let view, !view.editedKeyFields.contains(where: { $0 === self }) { view.editedKeyFields.append(self) }
    }

    func adjust(_ index: Int, up: Bool) -> Bool {
        guard isEnabled, let view, let identity else { return false }
        var stepped = false
        view.flushingNativeChange {
            _ = view.runtime.pageSession?.accept([.string("stepTime"), identity, .int(index), .bool(up)], reply: { stepped = $0.byte() == 1 })
        }
        if stepped {
            read()
            view.rustPage?.drawAgain()
        }
        return stepped
    }

    var spokenLabel: String? { speech.label }
    var spokenValue: String { speech.value }
    var spokenFields: [AnyObject] { fieldAccessibilityElements }
    var spokenGroup: AnyObject { accessibilityGroup }

    func spokenLabel(at index: Int) -> String? { speech.field(index)?.label }
    func spokenValue(at index: Int) -> String? { speech.field(index)?.value }
    func isFocused(at index: Int) -> Bool { isFocused && focusedField == index }

    func screenFrame(at index: Int) -> CGRect {
        guard fieldFrames.indices.contains(index), let view else { return .zero }
        return view.screenRect(fieldFrames[index], in: self)
    }
}

extension CodeFieldLayer: LoomKeyFieldLayer, LoomPastingFieldTarget, LoomFieldGroupTarget, LoomFieldPartTarget {
    func keyDown(_ event: LoomInputEvent) -> Bool {
        let key = LoomCodeFieldKey(event, locked: locked, busy: isBusy)
        switch key {
        case let .leave(forward): view?.moveFocus(from: self, forward: forward)
        case .ignore: break
        case .pass: return false
        default: press(key, code: event.keyCode, shift: event.eventModifiers.contains(.shift))
        }
        return true
    }

    func paste() {
        guard !locked, !isBusy, let digits = LoomHostPasteboard.texts.flatMap(LoomCodeEntry.pasted) else { return }
        insert(digits)
    }

    var isEnabled: Bool { !locked }
    var spokenLabel: String? { owner.flatMap { $0.style.accessibilityLabel.isEmpty ? nil : $0.style.accessibilityLabel } }
    var spokenValue: String { code }
    var spokenFields: [AnyObject] { accessibilityCells }
    var spokenGroup: AnyObject { accessibilityGroup }

    func spokenLabel(at index: Int) -> String? { LoomCodeFieldNames { view?.runtime.environment?.localized($0) }.cell(index, of: places.count) }
    func spokenValue(at index: Int) -> String? { digits.indices.contains(index) ? digits[index].map(String.init) ?? "" : "" }
    func screenFrame(at index: Int) -> CGRect { index < places.count ? view?.screenRect(cellFrame(index), in: self) ?? .zero : .zero }
    func isFocused(at index: Int) -> Bool { isFocused && focusedCell == index }
    func adjust(_ index: Int, up: Bool) -> Bool { false }
}
