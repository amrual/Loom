import CLoomHost
import Foundation
import LoomCore

extension Painter {
    func beginGlass() {
        glass.begin()
        grouped = []
        flatPanels = 0
        swells = swells.filter { $0.value.element != nil }
    }

    func glassFill(_ e: Element, _ look: GlassLook, _ c: Canvas, _ resting: Affine, _ bounds: CGRect, _ radii: Radii, _ shown: Moving?, _ ink: Ink?, gradient: Gradient?) -> (() -> Void)? {
        c.fill(bounds, radii, ink, gradient: gradient)
        return single(e, look, c, resting, bounds, corner: shown?.radii.tl) {
            guard e.style.backdrop == .null else { return surface(e.style.backdrop, c, bounds, radii) }
            c.fill(bounds, Radii(Double(bounds.height) / 2), palette.ink(.token("surface"), "surface"))
        }
    }

    func flatOutline(_ e: Element, _ c: Canvas, _ bounds: CGRect, frame: PathFrame?) {
        let backdrop = e.style.desktopBackdrop
        guard GlassPanel.covers(backdrop),
              let (vector, node, inner) = outline(e, c, bounds, frame: frame) else { return }
        let flat = GlassLook.isBaked(backdrop) && !GlassSetting.reducesTransparency ? nil : panel(backdrop)
        loom_path_begin()
        inner.trace(vector, node)
        loom_path_fill((flat?.fill ?? BakedGlass(backdrop, palette, size: bounds.size).inside).faded(c.alpha).packed, e.style.fillRule == "evenOdd")
        guard let line = flat?.line else { return }
        loom_path_begin()
        inner.trace(vector, node)
        loom_path_stroke(line.faded(c.alpha).packed, Float(0.5 * c.t.magnitude), 0, 0)
    }

    static func follows(_ t: Affine, _ factor: Double) -> Bool {
        abs(t.a - factor) < 1e-6 && abs(t.d - factor) < 1e-6 && abs(t.b) < 1e-6 && abs(t.c) < 1e-6
    }

    func glassLook(_ e: Element) -> GlassLook? {
        GlassLook.of(e, palette, keyWindow: glass.keyWindow(), pressed: swells[ObjectIdentifier(e)]?.press.pressed == true)
    }

    func pressState(_ e: Element) -> MetalGlassPress.State? {
        let id = ObjectIdentifier(e)
        guard glass.enabled, let held = swells[id], held.element === e else { return nil }
        let (state, moving) = held.state(at: GlassClock.now())
        if moving { again(Painter.glassFrame) }
        if !state.active && !held.press.pressed {
            swells[id] = nil
            return nil
        }
        return state
    }

    static let glassFrame = 1.0 / 120

    func answersWithGlass(_ e: Element) -> Bool { !reducesMotion && LoomGlassTouchPlan.target(e) != nil }

    func member(_ e: Element, _ look: GlassLook, _ base: Affine, _ bounds: CGRect, factor: Double, corner: Double?,
                inheritedPress: Affine? = nil) -> GlassMember? {
        guard Self.follows(base, factor) else { return nil }
        var look = look
        let fields = e.style.backdrop.fields
        if let corner, corner > 0, fields?["radius"] == nil, fields?["cornerRadius"] == nil { look.radius = min(corner, Double(min(bounds.width, bounds.height)) / 2) }
        let external = externalGlassPose(e, size: bounds.size)
        look.radius *= factor * (external?.magnitude ?? 1) * (inheritedPress?.magnitude ?? 1)
        let press = swells[ObjectIdentifier(e)].flatMap { _ in pressState(e) }
        var shown = external.map { $0.then(base) } ?? base
        if let inheritedPress { shown = shown.then(inheritedPress) }
        let rect = shown.bounds(bounds)
        var made = GlassMember(element: e, rect: rect, look: look, press: press)
        if external != nil || inheritedPress != nil {
            let x = (external?.a ?? 1) * (inheritedPress?.a ?? 1), y = (external?.d ?? 1) * (inheritedPress?.d ?? 1), size = (x * y).squareRoot()
            made.stretch = abs(x - y) < 1e-6 ? nil : CGSize(width: x / size, height: y / size)
            made.origin = (inheritedPress.map { base.then($0) } ?? base).bounds(bounds).origin
            made.growth = Double(min(rect.width, rect.height)) / (Double(min(bounds.width, bounds.height)) * factor)
        }
        return made
    }

    func single(_ e: Element, _ look: GlassLook, _ c: Canvas, _ resting: Affine, _ bounds: CGRect, corner: Double?, fallback: () -> Void) -> (() -> Void)? {
        guard !grouped.contains(ObjectIdentifier(e)) else { return nil }
        guard let zoom = resting.zoom, let made = member(e, look, resting.unzoomed(zoom), bounds, factor: 1, corner: corner) else {
            fallback()
            return nil
        }
        var finish: (() -> Void)?
        func paint() -> Bool {
            guard glass.glass([made], id: ObjectIdentifier(e), spacing: nil, zoom: zoom, opacity: c.alpha) else { return false }
            if look.contentLensing, e.hasChildren { finish = glass.captureContent([made], id: ObjectIdentifier(e), spacing: nil, zoom: zoom, opacity: c.alpha) }
            return true
        }
        var drawn = false
        if look.clip {
            c.clipping(bounds, Radii()) { _ in drawn = paint() }
        } else {
            drawn = paint()
        }
        if !drawn { fallback() }
        return finish
    }

    func drawsLens(_ lens: (glass: ThumbLens.Look, thumb: Double, moves: Bool), of e: Element, _ c: Canvas, at frame: CGRect) -> Bool {
        if lens.moves { again(Painter.glassFrame) }
        var c = c, frame = frame
        if e.style.flipsForRightToLeft, c.place.isMirrored {
            c.t = Affine.scale(-1, 1).then(.translation(Double(e.layerFrame.width), 0)).then(c.t)
            frame.origin.x = e.layerFrame.width - frame.maxX
        }
        guard let zoom = c.place.zoom, c.alpha > 0.999, frame.width >= 2, frame.height >= 2 else { return false }
        return glass.lens(e, rect: c.place.unzoomed(zoom).bounds(frame), zoom: zoom, progress: lens.glass.lift, dark: false)
    }
}
