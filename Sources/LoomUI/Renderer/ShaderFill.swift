import CLoomHost
import Foundation
import LoomCore

enum ShaderFill: String {
    case gradient, aurora, meshGradient, blob

    init?(_ shader: Value) {
        let spec = LoomShaderSpec(shader)
        guard spec.fill, spec.instances == .null else { return nil }
        self.init(rawValue: spec.name)
    }
}

extension Palette {
    func shaderColor(_ value: Value) -> SIMD4<Float> {
        let ink = ink(ColorRef(value), "clear")
        return SIMD4(Float(ink.r), Float(ink.g), Float(ink.b), Float(ink.a))
    }
}

struct ShaderArguments: Blended {
    static let unlimited = LoomShaderArguments.unlimited

    var values = [SIMD4<Float>](repeating: .zero, count: LoomShaderArguments.slotCount)

    init(_ list: [Value], _ palette: Palette, limit: Double = LoomShaderArguments.builtinLimit) {
        values = LoomShaderArguments.pack(list, limit: limit, color: palette.shaderColor)
    }

    init(_ plan: AlphaMorphologyPlan, _ ink: Ink) {
        values[0] = SIMD4(Float(plan.radius), Float(plan.blur), Float(plan.threshold?.gain ?? 1), Float(plan.threshold?.bias ?? 0))
        values[1] = SIMD4(Float(ink.r), Float(ink.g), Float(ink.b), Float(ink.a))
        values[2].x = plan.invert ? 1 : 0
    }

    func blended(_ to: Self, _ t: Double) -> Self {
        var shown = self
        shown.values = LoomShaderArguments.blend(values, to.values, Float(t))
        return shown
    }

    func ink(_ index: Int) -> Ink? {
        let v = values[index]
        return v.w > 0 ? Ink(Double(v.x), Double(v.y), Double(v.z), Double(v.w)) : nil
    }
}

private final class FillMotion {
    private struct Passes: Blended {
        let values: [LoomShaderPass]

        func blended(_ to: Self, _ t: Double) -> Self {
            Passes(values: LoomShaderPass.mix(values, to.values, Float(t)))
        }
    }

    private var link: ElementLink?
    private var turn = 0
    private var shader: String?
    private var arguments: Track<ShaderArguments>
    private var passes: Track<Passes>

    init(_ args: ShaderArguments, _ chain: [LoomShaderPass]) {
        arguments = Track(args)
        passes = Track(Passes(values: chain))
    }

    func sample(_ fill: String, _ e: Element, _ painter: Painter, tween: Bool, args: inout ShaderArguments, chain: inout [LoomShaderPass]) -> Bool {
        let follows = link === e.link && shader == fill && (turn == painter.turn || turn &+ 1 == painter.turn)
        link = e.link
        turn = painter.turn
        shader = fill
        if !follows || painter.reducesMotion {
            arguments = Track(args)
            passes = Track(Passes(values: chain))
            return false
        }
        let now = painter.animations.clock(e, at: painter.time + painter.animations.lag)
        let tail = painter.animations.trail(e, now)
        let curve = painter.animations.curves(e.style).dress
        let matches = LoomShaderPass.sameShape(passes.target.values, chain)
        args = arguments.aim(args, tween ? curve : nil, at: now, tail: tail)
        chain = passes.aim(Passes(values: chain), matches ? curve : nil, at: now, tail: tail).values
        if painter.animations.lag != 0 {
            let delayed = painter.animations.clock(e, at: painter.time)
            args = arguments.value(at: delayed)
            chain = passes.value(at: delayed).values
        }
        return (arguments.running || passes.running) && !painter.animations.stands(e)
    }
}

final class ShaderTime {
    private var last: Double?
    private var configuration = Value.null
    private var spec: LoomShaderClock?
    private var clock: LoomShaderClockState?
    private(set) var seconds = 0.0
    fileprivate var fillMotion: FillMotion?

    func motion(_ name: String, _ e: Element, _ painter: Painter, tween: Bool, scale: Double, args: inout ShaderArguments, passes: inout [LoomShaderPass]) -> Bool {
        guard tween || !passes.isEmpty else {
            fillMotion = nil
            return false
        }
        let motion = fillMotion ?? FillMotion(args, passes)
        fillMotion = motion
        let running = motion.sample(name, e, painter, tween: tween, args: &args, chain: &passes)
        passes.removeAll { !$0.isVisibleBlur(scale: Float(scale)) }
        return running
    }

    func sample(_ value: Value, running: Bool, in painter: Painter, start: Double = -.infinity, end: Double = .infinity) -> Bool {
        guard running else {
            last = nil
            return false
        }
        if configuration != value {
            configuration = value
            spec = LoomShaderClock(value)
            if spec == nil || spec?.name != clock?.name || spec?.anchor != nil { clock = nil }
        }
        guard let spec else {
            seconds += max(0, painter.time - (last ?? painter.time))
            last = painter.time
            return seconds < end
        }
        last = nil
        if let anchor = spec.anchor {
            seconds = anchor.time(at: painter.media)
            return seconds < end || anchor.hasPendingTransition(at: painter.media)
        }
        let clock = self.clock ?? LoomShaderClockState.make(spec, view: painter)
        self.clock = clock
        seconds = clock.sample(spec, at: painter.time, frame: painter.turn)
        guard spec.speed != 0 else { return false }
        if spec.speed < 0 ? seconds >= start : seconds < end { return true }
        return clock.isBoosting(at: painter.time)
    }
}

struct ShaderBlob {
    let ink: Ink
    private let shape: SIMD4<Float>
    private let stack: SIMD4<Float>

    init(_ arguments: ShaderArguments) {
        ink = arguments.ink(0) ?? Ink(1, 1, 1)
        shape = arguments.values[1]
        stack = arguments.values[2]
    }

    var layers: Int { loom_blob_layers(stack.x) }

    func outlines(in size: CGSize, _ radii: Radii = Radii(), at time: Float) -> [[CGPoint]] {
        loom_shader_argument(shape.x, shape.y, shape.z, shape.w)
        loom_shader_argument(stack.x, stack.y, stack.z, stack.w)
        var points = [Double](repeating: 0, count: 4096)
        let result = loom_blob_outline_copy(size.width, size.height, radii.tl, radii.tr, radii.br, radii.bl, time, &points, points.count)
        guard result.layers <= 4, result.vertices <= 512 else { return [] }
        return (0..<result.layers).map { layer in
            (0..<result.vertices).map { vertex in
                let start = 1024 * layer + 2 * vertex
                return CGPoint(x: points[start], y: points[start + 1])
            }
        }
    }

    func opacity(_ depth: Int, _ opacity: Double) -> Double { loom_blob_opacity(depth, stack.z, ink.a * opacity) }
}

extension Painter {
    func passes(_ value: Value) -> [LoomShaderPass] {
        guard value != .null else { return [] }
        let list = LoomShaderPass.list(value, trusted: trusted) {
            LoomShaderArguments.packScalars($0, limit: ShaderArguments.unlimited, color: palette.shaderColor)
        }
        return (list ?? []).filter { pass in
            guard let name = pass.name else { return true }
            return portableFills.shaders[name].map { $0.isEffect || $0.kind == .fill } ?? false
        }
    }
}
