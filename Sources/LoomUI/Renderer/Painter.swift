import CLoomBridge
import CLoomHost
import Foundation
import LoomCore
import LoomGeometry

struct ShownChildren: Sequence, IteratorProtocol {
    private let painter: Painter
    private let parent: Element
    private let children: [Element]
    private let isSorted: Bool
    private let chooses: Bool
    private let cutting: Bool
    private let pinned: PinnedRow?
    private let step: Int
    private var index: Int

    init(painter: Painter, parent: Element, children: [Element], isSorted: Bool, backwards: Bool, cutting: Bool) {
        self.cutting = cutting
        self.painter = painter
        self.parent = parent
        self.children = children
        self.isSorted = isSorted
        pinned = isSorted ? nil : painter.pin(around: parent)
        chooses = !isSorted && (parent.kind == .fits || parent.kind.isTransparent && parent.layoutParentKind == .fits)
        step = backwards ? -1 : 1
        index = backwards ? children.count - 1 : 0
    }

    mutating func next() -> (element: Element, look: Look)? {
        while index >= 0, index < children.count {
            let child = children[index], look = painter.look(child)
            index += step
            if isSorted || pinned?.moves(child) != true && look.isShown(cutting: cutting) && (!chooses || parent.hostsChosenAlternative(child)) { return (child, look) }
        }
        return nil
    }
}

public final class Painter {
    let type: Typesetter
    let images: Images
    let animations: Animations
    var bodies: ElementBodies?
    let cubes: Cubes
    let transitions: Transitions
    public var palette: Palette { type.palette }
    public var scale: CGFloat = 1
    var time = 0.0 {
        didSet {
            active = isActive()
            dustClock.move(to: time, runs: active)
        }
    }
    var isActive: () -> Bool = { RenderWindows.isActive }
    private var active = false
    private var dustClock = PausableTime()
    private var concealed: [Concealed] = [] { didSet { settle() } }
    var leavesOutProtected = false { didSet { settle() } }

    private struct Concealed { weak var element: Element? }

    func conceal(_ e: Element, _ hidden: Bool) {
        concealed.removeAll { $0.element == nil || $0.element === e }
        if hidden {
            concealed.append(Concealed(element: e))
            if !externalGlassPresses.isEmpty {
                externalGlassPresses = externalGlassPresses.filter { $0.value.element.map { !below(e, $0) } == true }
            }
        }
    }
    var concealedElements: [Element] { concealed.compactMap(\.element) }

    func canPressGlass(_ element: Element, in root: Element) -> Bool {
        guard !element.kind.isTransparent, element.kind != .segments, !element.frame.isEmpty else { return false }
        var current = element
        let screen = document.hasScrollPaths ? followed?.runtime.delegate as? Screen : nil
        while true {
            guard !current.style.hidden, screen?.pathOpacity(current) ?? scrollPaths?.shift(of: current, look(current).scrollPath, on: .zero)?.opacity ?? Double(current.style.opacity) > 0,
                  !concealed.contains(where: { $0.element === current }) else { return false }
            if current === root { return true }
            guard let parent = current.parent, parent.children.contains(where: { $0 === current }),
                  parent.hostsChosenAlternative(current) else { return false }
            current = parent
        }
    }

    var dustLimit: Int?
    private(set) var particleOverlays: [ObjectIdentifier: ParticleOverlay] = [:]
    var effectClocks: [ObjectIdentifier: EffectClock] = [:]
    var themePattern: (image: LoomPixelImage, picture: OwnedDerivedImage, turn: Int)?
    private(set) var screen = CGSize.zero
    private var window = CGRect.zero
    var below: CGFloat = 0
    var wallpapers: [ObjectIdentifier: WallpaperMotion] = [:]
    let portableFills: PortableFills
    public var hovered: Element?
    var flights: Flights? { didSet { settle() } }
    public var pressed: Element?
    var scrub: (element: Element, fraction: Double)?
    var mediaOffset = 0.0
    var media: Double {
        get { time + mediaOffset }
        set { mediaOffset = newValue - time }
    }
    public var presses = PressScales()
    var ripples = Ripples()
    var shakes = Shakes() { didSet { settle() } }
    var pulses = Pulses()
    let rowMoves = RowMoves()
    private weak var followed: LoomLayoutSession?
    private var exactFrames: Set<String> = []
    weak var carriedRow: Element?
    public var field: Field?
    var selection: TextSelection?
    var textDrag: TextDrag?
    var fieldDrop: (field: Field, spot: FieldSpot)?
    var selectionInk: ((Element) -> Ink?)?
    var mountEmoji: (([InlineEmoji.Item], Element, CGPoint, Ink?) -> [InlineEmoji.Picture?])?
    private var shownEmoji: InlineEmoji?
    var found: [ObjectIdentifier: [FoundMark]] = [:]
    var reorder: Reorder?
    var holdsRaised = false
    private(set) var scrollPlanes: Set<RaisedPlane> = []
    var overMedia: [ObjectIdentifier: Element] = [:]
    var raisedPlane: ((Element) -> RaisedPlane?)?
    var holdsContent = false
    var isStage = false
    var presentedElements: (() -> [Element])?
    private var presented: Set<ObjectIdentifier> = [] { didSet { settle() } }
    var asksFrame: (Double) -> Void = { RenderWindows.current.wake(after: $0) }

    final class RaisedParts { fileprivate var held: [Held] = [] }

    fileprivate struct Held {
        typealias Clip = (canvas: Canvas, bounds: CGRect, radii: Radii)
        let element: Element
        let canvas: Canvas
        let visible: Area
        let clips: [Clip]
        let opacity: Double
        var plane = RaisedPlane.view
    }
    private var isSettled = true
    var reusesRows = true
    var reusesChildren = true
    var restsDirectly = true
    private(set) var listed = 0
    private(set) var rested = 0
    public var watch: DrawingWatch?
    var layers: [ObjectIdentifier: (element: Element?, parts: [LayerPart])] = [:]
    var dusts: [String: LayerPart] = [:]
    var artworks: [String: UInt32] = [:]
    var toggleDrag: LoomToggleDrag.Session?
    var toggleChoices: [ObjectIdentifier: LoomToggleChoice] = [:]
    let texts = FieldTexts()
    var hoveredChart: Element?
    var chartPointer = CGPoint.zero
    var art: ((String, Canvas, CGRect) -> Bool)?
    var menu: EditMenu? { didSet { if menu == nil, oldValue?.isReady == true { closingMenu = oldValue } } }
    var closingMenu: EditMenu?
    #if LOOM_PORTABLE
    var spelled: [SpelledField] = []
    #endif
    weak var leftPress: Element?
    var hoverColored: Element?
    var hoverContent: Element?
    let hoverColors: Bool
    let hasCharts: Bool
    let stateContent: Bool
    public var fades = PressFades()
    var scrolled: (element: Element, at: Double)?
    let bar = ScrollBar()
    private(set) var strips: [ElementLink] = []
    let swipes: RowSwipes
    var spaceInks: ((Element, Value, CGFloat, CGFloat) -> [Ink])?
    let rowPins: RowPins?
    let scrollPaths: ScrollPaths?
    private(set) var wake: Double?
    private(set) var moves = false, scrollPlaces = 0
    private(set) var paced: Double?
    private var stands: [String: Stand] = [:]
    var reducesMotion = false
    var isFixture = false
    var hostsContent: ((Element) -> Bool)?
    var trusted = true
    private var limits = LoomLimits.trusted
    var replicaLimit = LoomReplicas.limit(.app)
    var silhouetteLimit: CGFloat = 64
    var wall: () -> Double = { Shot.wall }
    let mediaPlayers = MediaPlayers()

    var followsPointer = false
    var changingNodes: [Bool] = []
    var swappingNodes: [Bool] = []
    var nativeControls: Set<NodeKind> = []
    private(set) var turn = 0
    private(set) var contentSteps = 0
    let glass = GlassRenderer()
    var swells: [ObjectIdentifier: PressGlass] = [:] { didSet { settle() } }
    var externalGlassPresses: [ObjectIdentifier: ExternalGlassPress] = [:] { didSet { settle() } }
    var externalGlassPressTime = 0.0
    var grouped: Set<ObjectIdentifier> = []
    var flatPanels = 0
    private(set) var showsGuarded = false
    private var isGuarded = false
    let clock: Clock
    let document: Document
    private let raisers: [Bool]
    private let loweredPaths: [Bool]

    init(type: Typesetter, images: Images, clock: Clock = Clock(), document: Document) {
        self.document = document
        self.clock = clock
        hoverColors = document.uses(.hoverColor)
        hasCharts = document.nodes.contains { $0.kind == .chart || $0.kind == .pieChart }
        stateContent = document.uses(.hoverImage, .pressImage, .hoverTint, .pressTint)
        swipes = RowSwipes(type: type, images: images, clock: clock)
        self.type = type
        self.images = images
        animations = Animations(document)
        cubes = Cubes(document)
        rowPins = document.uses(.rowPin) ? RowPins() : nil
        scrollPaths = document.uses(.scrollPath) ? ScrollPaths() : nil
        loweredPaths = document.uses(.belowNatives) ? document.memoized("loweredPaths") { document.paths(to: document.nodes.map { $0.prop(.belowNatives) != nil }) } : []
        raisers = document.uses(.zIndex) ? document.memoized("raisers") { document.holders(of: document.nodes.map { $0.prop(.zIndex) != nil }) } : []
        transitions = Transitions(document, scrollPaths)
        portableFills = PortableFills(document)
    }

    func resetWake() { (wake, paced) = (nil, nil) }

    func again(_ seconds: Double) {
        watch?.ask(in: seconds)
        wake = min(wake ?? seconds, seconds)
    }

    func play(_ draw: @escaping (Double) -> Double?) {
        loom_part_begin()
        let wait = draw(0), part = loom_part_end(wait ?? -1) { RenderWindows.parts[RenderWindows.current.id]?[$0]?($1) ?? -1 }
        guard let wait else { return }
        if part == 0 { wait > 0 ? pace(wait) : again(1.0 / 60) }
        else { RenderWindows.parts[RenderWindows.current.id, default: [:]][part] = draw }
    }

    private func blink(_ first: Range<Double>, _ draw: @escaping () -> Void) {
        play { [time] elapsed in
            let length = first.upperBound - first.lowerBound, (turns, phase) = modf(max(0, time + elapsed - first.lowerBound) / length)
            if turns.truncatingRemainder(dividingBy: 2) == 0 { draw() }
            return (1 - phase) * length + 0.01
        }
    }

    private func scatter(_ draw: @escaping (Double) -> Void) {
        play { [weak self, time] elapsed in
            guard let self else { return nil }
            dustClock.move(to: time + elapsed, runs: active)
            draw(dustClock.now)
            return active ? Dust.frame : nil
        }
    }

    func pace(_ seconds: Double) {
        watch?.ask(in: seconds)
        if seconds > 0.05 { wake = min(wake ?? seconds, seconds) } else { paced = min(paced ?? seconds, seconds) }
    }

    func isPresented(_ e: Element) -> Bool { presented.contains(ObjectIdentifier(e)) }

    func holdRaised(_ holds: Bool, over scrolls: Set<RaisedPlane> = []) {
        (holdsRaised, scrollPlanes) = (holds, scrolls)
    }

    func plane(of e: Element) -> RaisedPlane? {
        guard e.style.aboveNatives || overMedia[ObjectIdentifier(e)] != nil else { return nil }
        guard let raisedPlane else { return .view }
        return raisedPlane(e).flatMap { $0 == .view || scrollPlanes.contains($0) ? $0 : nil }
    }

    public func look(_ e: Element) -> Look {
        let kept = e.renderObject, blurLimit = Double(limits.blur)
        if let known = (kept as? Look), known.stamp == e.styleStamp, known.palette == type.looks, known.blurLimit == blurLimit {
            known.follow(session: type.surface)
            return known
        }
        let made = Look(e, palette, type.looks, blurLimit: blurLimit)
        made.follow(session: type.surface)
        if kept == nil || kept is Look { e.renderObject = made }
        made.slide = (kept as? Look)?.slide
        if e.kind == .codeField { made.fieldContent = (kept as? Look)?.digits ?? CodeDigits(e) }
        if e.kind == .tokenField { made.fieldContent = (kept as? Look)?.fieldContent }
        if changingNodes.indices.contains(Int(e.node)), changingNodes[Int(e.node)] { made.changes = (kept as? Look)?.changes ?? ShownContent(e) }
        made.roll = (kept as? Look)?.roll
        made.tiles = (kept as? Look)?.tiles
        made.pause = (kept as? Look)?.pause ?? made.pause
        made.asked = (kept as? Look)?.asked
        if swappingNodes.indices.contains(Int(e.node)), swappingNodes[Int(e.node)] { made.children = (kept as? Look)?.children ?? SwappedChildren(e) }
        return made
    }

    func showsPlainly(_ e: Element) -> Bool { showsAll(e) && !raises(e) }

    private func leadsBelow(_ e: Element) -> Bool { !loweredPaths.isEmpty && loweredPaths[Int(e.node)] && !e.kind.isScroll && !e.isLazy }

    private func raises(_ e: Element) -> Bool { !raisers.isEmpty && raisers[Int(e.node)] && e.raisesChildren }

    func showsAll(_ e: Element) -> Bool {
        switch e.kind {
        case .fits, .hscroll: return false
        case .forEach, .conditional, .group, .bind: return e.layoutParentKind != .fits && pin(around: e) == nil
        default: return !e.hasPinnedHeaders
        }
    }

    func shownChildren(_ e: Element, backwards: Bool = false, cutting: Bool = false) -> ShownChildren {
        let isSorted = e.isPager || raises(e) || rowMoves.hasLifts
        return ShownChildren(painter: self, parent: e, children: isSorted ? ordered(e, cutting: cutting) : e.children, isSorted: isSorted, backwards: backwards, cutting: cutting)
    }

    static func pose(_ e: Element, _ bodies: ElementBodies?) -> Affine {
        let turned = e.clickTurnFrame, own = pose(e, in: turned, bodies)
        return turned.origin == e.frame.origin ? own : Affine.translation(Double(e.frame.minX - turned.minX), Double(e.frame.minY - turned.minY)).then(own)
    }

    private static func pose(_ e: Element, in rect: CGRect, _ bodies: ElementBodies?) -> Affine {
        if let placed = bodies?.placement(of: e) { return placed.pose(Turn(e), rect) }
        return Cubes.Face(e)?.pose(rect) ?? Turn(e).pose(rect)
    }

    func pose(_ e: Element, _ turn: Turn?, _ frame: CGRect) -> Affine {
        guard let turn else { return Self.pose(e, in: frame, bodies) }
        return bodies?.placement(of: e)?.pose(turn, frame) ?? turn.pose(frame)
    }

    static func pose(_ e: Element, _ bodies: ElementBodies?, _ paths: ScrollPaths?) -> Affine {
        paths?.placed(e, pose(e, bodies), by: LoomScrollPath(e), in: e.frame) ?? pose(e, bodies)
    }

    static func window(_ e: Element, _ bodies: ElementBodies? = nil, _ paths: ScrollPaths? = nil) -> Affine {
        var pose = pose(e, bodies, paths), child = e
        while let x = child.parent {
            pose = pose.pinned(child, in: x).inside(x, bodies)
            if !x.kind.isTransparent { pose = pose.then(self.pose(x, bodies, paths)) }
            child = x
        }
        return pose
    }

    static func content(_ e: Element, _ bodies: ElementBodies?, _ paths: ScrollPaths?) -> Affine {
        Affine().inside(e, bodies).then(window(e, bodies, paths))
    }

    func pose(_ e: Element) -> Affine { shifted(e, Self.pose(e, bodies), in: e.frame) }

    func layer(_ e: Element) -> Affine {
        let frame = e.layerFrame
        return shifted(e, Self.pose(e, in: frame, bodies), in: frame)
    }

    static func tilt(_ e: Element, _ look: Look, _ bodies: ElementBodies?) -> Homography? {
        let face = Cubes.Face(e)
        guard face != nil || look.hasMatrix || e.style.rotation3D != .null, bodies?.placement(of: e) == nil else { return nil }
        let rect = e.clickTurnFrame
        guard let whole = face.map({ $0.whole(rect) }) ?? Turn(e).whole(rect) else { return nil }
        return Homography(.translation(Double(e.frame.minX - rect.minX), Double(e.frame.minY - rect.minY))).then(whole)
    }

    func inside(_ e: Element, _ look: Look, _ p: CGPoint) -> CGPoint? {
        guard let tilt = Self.tilt(e, look, bodies) else { return pose(e).inverse?.apply(p) }
        let path = scrollPaths?.shift(of: e, look.scrollPath, on: e.layerFrame.offsetBy(dx: -e.frame.minX, dy: -e.frame.minY))
        let shift = swipes.offset(e), drop = rowPins?.shift(of: e) ?? 0, from = path?.move.inverse?.apply(p) ?? p
        guard let flat = tilt.back(Double(from.x), Double(from.y) - Double(drop)), let own = (path?.scaled ?? Affine()).inverse?.apply(flat.x, flat.y) else { return nil }
        return CGPoint(x: own.x - Double(shift), y: own.y)
    }

    func isTilted(_ e: Element) -> Bool {
        sequence(first: e, next: \.parent).contains { !$0.kind.isTransparent && Self.tilt($0, look($0), bodies) != nil }
    }

    func inside(_ p: CGPoint, of e: Element) -> CGPoint? {
        var own = p
        if let parent = e.parent {
            guard let around = inside(p, of: parent), let back = Affine().pinned(e, in: parent).inside(parent, bodies).inverse else { return nil }
            own = back.apply(around)
        }
        return e.kind.isTransparent ? own : inside(e, look(e), own)
    }

    func shifted(_ e: Element, _ pose: Affine, in frame: CGRect) -> Affine {
        let offset = swipes.offset(e), placed = scrollPaths?.placed(e, pose, by: look(e).scrollPath, in: frame) ?? pose
        let own = offset == 0 ? placed : Affine.translation(Double(offset), 0).then(placed)
        return rowPins?.shift(of: e).map { own.then(.translation(0, Double($0))) } ?? own
    }

    private func gather(_ e: Element, into siblings: inout [Element], cutting: Bool) {
        let lifted = reorder.flatMap { $0.drag.isActive ? $0.loop : nil }, pinned = pin(around: e)
        for c in e.children where pinned?.moves(c) != true && look(c).isShown(cutting: cutting) && e.hostsChosenAlternative(c) {
            if !c.kind.isTransparent || c.style.zIndex != 0 || c === lifted || e === lifted { siblings.append(c) } else { gather(c, into: &siblings, cutting: cutting) }
        }
    }

    func arrive(_ e: Element, in place: @autoclosure () -> Affine) {
        guard animations.matchesViews, !isFixture, !reducesMotion else { return }
        if animations.arrive(e, in: place(), model(e)) { transitions.drop(e) }
    }

    func cross(_ move: LoomSwapMove, _ progress: Double, by size: CGSize, on canvas: Canvas, from old: (Canvas) -> Void, to new: (Canvas) -> Void) {
        guard progress > 0 else { return old(canvas) }
        let poses = move.poses(at: progress, across: size), start = stage
        func paint(_ picture: (Canvas) -> Void, _ pose: LoomSwapMove.Pose) {
            let canvas = canvas.moved(pose.x, pose.y, opacity: pose.opacity), start = stage
            if pose.opacity < 1, canvas.faded({ canvas in glass.capture { picture(canvas) } }) { return }
            rewind(to: start)
            picture(canvas)
        }
        switch move {
        case .fade:
            if canvas.crossed(progress, from: { canvas in glass.capture { old(canvas) } }, to: { canvas in glass.capture { new(canvas) } }) { return }
            rewind(to: start)
            paint(old, poses.old)
            paint(new, poses.new)
        case .push:
            paint(new, poses.new)
            paint(old, poses.old)
        case .moveIn:
            paint(old, poses.old)
            paint(new, poses.new)
        }
    }

    private struct Stage {
        let showsGuarded: Bool
        let strips: Int
    }

    private var stage: Stage { Stage(showsGuarded: showsGuarded, strips: strips.count) }

    private func rewind(to start: Stage) {
        showsGuarded = start.showsGuarded
        if strips.count > start.strips { strips.removeLast(strips.count - start.strips) }
    }

    func ordered(_ e: Element, cutting: Bool = false) -> [Element] {
        var children: [Element] = []
        if e.isPager { children = e.layoutChildren.filter { e.pageAttached($0) && !look($0).skipped } } else { gather(e, into: &children, cutting: cutting) }
        let stacked = Element.stackedByDepth(children)
        guard rowMoves.hasLifts else { return stacked }
        return stacked.filter { !rowMoves.isLifted($0) } + stacked.filter(rowMoves.isLifted)
    }

    private func foreground(_ e: Element) -> ColorRef? { e.effectiveForeground }

    func below(_ target: Element?, _ e: Element) -> Bool {
        target.map { e === $0 || e.isDescendant(of: $0) } ?? false
    }


    var needsWindow = false
    private(set) var blurDepth = 0
    private func settle() {
        isSettled = concealed.isEmpty && !leavesOutProtected && presented.isEmpty && flights == nil && shakes.isEmpty && swells.isEmpty && externalGlassPresses.isEmpty
    }

    private func rest(of e: Element) -> Animations.Rest {
        Animations.Rest(frame: e.layerFrame, stamp: e.styleStamp, palette: type.generation, pressed: pressLook === e, hovered: hoverColored === e, rightToLeft: e.rightToLeft, mirrored: e.mirroredInParent)
    }

    func animated(_ e: Element) -> Moving? { animated(e, deferringWake: false).look }

    private func animated(_ e: Element, deferringWake: Bool) -> (look: Moving?, wakeUnlessCulled: Double?) {
        animations.follow(e)
        guard animations.covers(e), !isFixture || e.style.scrub != nil else { return (nil, nil) }
        let rest = rest(of: e), known = animations.known(e)
        if animations.rests(known, rest) { return (nil, nil) }
        let shown = animations.shown(e, known, rest, palette: palette, reduced: reducesMotion) { model(e) }
        guard shown.running || e.style.scrub != nil || shown.look.revealMask != nil || shown.look.rectMask != nil || shown.look.reveal != nil else {
            animations.settle(e, rest)
            return (nil, nil)
        }
        animations.play(e, opacity: shown.look.opacity)
        if shown.running, animations.moves(e) { moves = true }
        if shown.running, !animations.stands(e), !animations.isPaused(e) {
            let wake = max(1.0 / 60, animations.pause(of: e) ?? 0)
            if deferringWake, animations.canSleepWhenCulled(e) || animations.turnsInPlace(e) { return (shown.look, wake) }
            again(wake)
        }
        return (shown.look, nil)
    }

    func shown(_ e: Element) -> (look: Shown, running: Bool) {
        let shown = animations.shown(e, animations.known(e), rest(of: e), palette: palette, reduced: reducesMotion) { model(e) }
        return (shown.look.shown, shown.running)
    }

    private func model(_ e: Element) -> Shown {
        let s = e.style
        return Shown(frame: e.layerFrame, opacity: Look.opacity(e), turn: Turn(e), radii: Radii(s, e.layerFrame.size), fill: fill(e), border: Double(s.borderWidth),
                     edge: Tone(color: s.borderColor, ink: s.borderWidth > 0 ? palette.ink(s.borderColor, "separator") : nil), shadow: LoomShadowPlan(s))
    }

    func follow(_ session: LoomLayoutSession) {
        followed = session
        animations.holdsStill = { [weak session] in session?.holdsRowContent($0) == true || session?.holdsRowMotion($0) == true }
        session.runtime.willChange = { [weak self] in self?.record($0) }
        session.onCarriedRows = { [transitions] in transitions.carry($0, by: $1) }
        session.onAnimatedUpdate = { [weak self] update in
            guard let self else { return }
            var parent: Element?, isParentShown = true
            for place in update.places where isOwnShown(place.element) {
                let above = place.element.parent
                if above !== parent { (parent, isParentShown) = (above, areShown(from: above)) }
                if isParentShown { animations.leave(place.element, place.element.layerFrame(in: place.frame)) }
            }
            for scroll in update.scrolls { animations.shift(scroll.element, carried: scroll.carried, slid: scroll.slid) }
            animations.lend(update.curve, onlyMoves: update.onlyMoves)
            moveRows(update)
        }
    }

    private func moveRows(_ update: LoomAnimatedUpdate) {
        let duration = update.curve.delay + update.curve.duration
        if !update.lifted.isEmpty, moveBackdrop != nil { rowMoves.lift(update.lifted, duration: duration) }
        guard !update.fades.isEmpty, reorder == nil else { return }
        for part in update.fades.flatMap({ $0.leaving.map(\.element) + $0.coming }) { animations.forget(part) }
        rowMoves.fade(update.fades, along: update.curve)
    }

    private func wasShown(_ e: Element) -> Bool {
        isOwnShown(e) && areShown(from: e.parent)
    }

    private func isOwnShown(_ e: Element) -> Bool { e.renderObject.map { ($0 as? Look)?.hidden != true } ?? false }

    private func areShown(from e: Element?) -> Bool {
        var node = e
        while let above = node {
            if (above.renderObject as? Look)?.hidden == true { return false }
            node = above.parent
        }
        return true
    }

    private func record(_ e: Element) {
        if !e.kind.isTransparent, wasShown(e) { animations.record(e, model(e)) }
    }

    static func inner(_ bounds: CGRect, _ padding: Insets) -> CGRect {
        CGRect(x: bounds.minX + padding.leading, y: bounds.minY + padding.top, width: max(0, bounds.width - padding.horizontal), height: max(0, bounds.height - padding.top - padding.bottom))
    }

    func contentBounds(_ e: Element, _ bounds: CGRect) -> CGRect {
        switch e.kind {
        case .image, .svg, .media, .divider, .progress: return bounds
        case .text:
            let x = e.style.textAlign == .center ? (bounds.width - e.frame.width) / 2 : e.style.textAlign == .end ? bounds.width - e.frame.width : 0
            return CGRect(x: x, y: (bounds.height - e.frame.height) / 2, width: e.frame.width, height: e.frame.height)
        default: return CGRect(origin: .zero, size: e.layerFrame.size)
        }
    }

    func ink(_ e: Element) -> Ink? { fill(e).ink }

    private func fill(_ e: Element) -> Tone {
        let s = e.style
        if s.pathData.isEmpty, pressLook === e, let press = s.pressColor { return Tone(color: press, ink: palette.ink(press, "highlight"), state: true) }
        if s.pathData.isEmpty, hoverColored === e, !s.disabled, let hover = s.hoverColor, let ink = palette.ink(hover) { return Tone(color: hover, ink: ink, state: true) }
        switch e.kind {
        case .circle, .rect: return Tone(color: s.background ?? s.foreground, ink: palette.ink(s.background ?? s.foreground))
        case .textField: return nativeControls.contains(.textField) ? Tone() : Tone(color: s.background, ink: palette.ink(s.background, "surface"))
        case .searchField: return Tone(color: s.background, ink: palette.ink(s.background, "searchField"))
        case .divider, .slider, .progress, .toggle, .segments, .stepSlider, .radialProgress: return Tone()
        default: return Tone(color: s.background, ink: palette.ink(s.background))
        }
    }

    var moveBackdrop: Ink? { palette.ink(followed?.hostRules.moveBackdrop.map(ColorRef.token)) }

    static func gradient(_ value: Value, _ bounds: CGRect, _ palette: Palette, shown: Moving? = nil) -> Gradient? {
        guard case let .record(g) = value, case let .list(items)? = g["colors"], !items.isEmpty else { return nil }
        let plan = LoomGradientPlan(g, colorCount: items.count)
        let rawInks = shown?.gradientColors ?? items.map { palette.ink(ColorRef($0), "clear") }
        let ordered = LoomGradientPlan.orderedStops(stops: shown?.gradientStops ?? plan.locations, colors: rawInks)
        let places = ordered.stops
        let inks = ordered.colors
        if plan.kind == .conic {
            let angle = shown?.gradientAngle.map(LoomGradientPlan.normalizedConicAngle) ?? plan.conicAngle
            return Gradient(stops: zip(places, inks).map { ($0, $1) }, angle: angle, conic: plan.startPoint)
        }
        let w = Double(bounds.width), h = Double(bounds.height)
        let from = CGPoint(x: Double(plan.startPoint.x) * w, y: Double(plan.startPoint.y) * h)
        let to = CGPoint(x: Double(plan.endPoint.x) * w, y: Double(plan.endPoint.y) * h)
        if plan.kind == .radial {
            return Gradient(stops: zip(places, inks).map { ($0, $1) }, angle: 0, radial: (from, CGSize(width: abs(to.x - from.x), height: abs(to.y - from.y))))
        }
        return linear(from, stretched(from, to, bounds.size), zip(places, inks).map { ($0, $1) }, bounds.size)
    }

    static func stretched(_ from: CGPoint, _ to: CGPoint, _ size: CGSize) -> CGPoint {
        let point = loom_gradient_stretch(from.x, from.y, to.x, to.y, size.width, size.height)
        return CGPoint(x: point.x, y: point.y)
    }

    static func linear(_ from: CGPoint, _ to: CGPoint, _ stops: [(at: Double, ink: Ink)], _ size: CGSize) -> Gradient? {
        guard let last = stops.last?.ink else { return nil }
        let w = Double(size.width), h = Double(size.height)
        let dx = Double(to.x - from.x), dy = Double(to.y - from.y), length = hypot(dx, dy)
        guard length > 0 else { return Gradient(stops: [(0, last), (1, last)], angle: 180) }
        let ux = dx / length, uy = dy / length, span = max(0.001, abs(ux) * w + abs(uy) * h)
        let offset = Double(from.x) * ux + Double(from.y) * uy - (w / 2 * ux + h / 2 * uy - span / 2)
        return Gradient(stops: stops.map { ((offset + $0.at * length) / span, $0.ink) }, angle: atan2(dy, dx) * 180 / .pi + 90)
    }

    func outline(_ e: Element, _ c: Canvas, _ bounds: CGRect, frame: PathFrame? = nil) -> (VectorContent, VectorNode, Canvas)? {
        let s = e.style, look = self.look(e)
        if look.outline == nil { look.outline = images.path(s.pathData) }
        guard let shape = look.outline else { return nil }
        var inner = c
        if s.contentMode != "original" { inner.t = PathFrame.fit(shape.box, in: bounds.size).then(c.t) }
        return (frame?.content ?? shape.content, frame?.node ?? shape.node, inner)
    }

    func isHosted(_ e: Element) -> Bool {
        (nativeControls.contains(e.kind) || e.kind == .searchField || e.kind == .tokenField) && e.kind != .media && hostsContent?(e) == true
    }


    func selectionInk(of e: Element) -> Ink {
        glass.keyWindow() ? selectionInk?(e) ?? palette.colors["selection"] ?? palette.ink(.token("accent"), "accent").faded(0.3) : Ink(rgb: 0xaaaaaa)
    }

    func drawText(_ block: TextBlock, _ c: Canvas, x: Double, y: Double, width: Double, align: Align, tint: Ink?, lines: Range<Int>? = nil) {
        c.struckText(block, x: x, y: y, width: width, align: align, tint: tint, lines: lines)
    }

    private static let capHeight = 0.7

    public func draw(_ placed: Typesetter.Placed, _ e: Element, _ c: Canvas, lines: Range<Int>? = nil, roll: (digits: TextRoll, progress: Double)? = nil) {
        let cut = roll == nil ? placed.cut : nil
        c.cut(to: cut) { paint(placed, e, $0, lines: lines, roll: roll) }
        guard mountEmoji != nil else { return }
        let pictures = shownEmoji?.block === placed.block ? shownEmoji?.pictures : nil
        c.cut(to: LoomTextOutset.emojiCut(cut, of: e)) { c in
            drawAttachments(placed, on: c) { name, mark, c, rect in
                if mark.isEmoji { draw(pictures?[mark.start], named: name, of: e, c, rect) }
            }
        }
    }

    private func paint(_ placed: Typesetter.Placed, _ e: Element, _ c: Canvas, lines: Range<Int>?, roll: (digits: TextRoll, progress: Double)?) {
        let block = placed.block, x = placed.origin.x, y = placed.origin.y
        quotes(placed, c)
        c.backgrounds(of: placed)
        if let roll {
            draw(roll.digits, at: roll.progress, of: placed, c)
        } else if !e.style.glyphRange.isNull, let piece = type.piece(e.style.glyphRange, of: placed) {
            c.textPiece(piece, of: placed)
        } else {
            drawText(block, c, x: Double(x), y: Double(y), width: placed.width, align: placed.align, tint: placed.content.tint, lines: lines)
        }
        dust(e, c, placed)
        drawAttachments(placed, on: c) { name, mark, c, rect in
            if mark.isEmoji, mountEmoji != nil { return }
            let face = face(e, name)
            if isFixture, art == nil, images.art(face.name) == nil { return }
            image(e, face, c, rect, Radii())
        }
    }

    public func draw(_ placed: Typesetter.Placed, at origin: CGPoint, current: Ink, on c: Canvas) {
        let placed = Typesetter.Placed(content: placed.content, block: placed.block, align: placed.align, width: placed.width, origin: origin)
        c.backgrounds(of: placed)
        drawText(placed.block, c, x: Double(origin.x), y: Double(origin.y), width: placed.width, align: placed.align, tint: placed.content.tint)
        drawAttachments(placed, on: c) { name, _, c, rect in
            guard !name.isEmpty, rect.width > 0, rect.height > 0 else { return }
            draw(name, c, rect, Radii(), mode: "fit", current: current, tint: images.takesInk(name) ? current : nil)
        }
    }

    private func drawAttachments(_ placed: Typesetter.Placed, on c: Canvas, picture: (String, Mark, Canvas, CGRect) -> Void) {
        let x = placed.origin.x, y = placed.origin.y
        placed.forEachImage(placed.content.marks) { name, rect, mark in
            let place = mark.isEmoji ? rect : LoomInlineMediaFrame.onPixels(rect, scale: max(1, c.scale))
            picture(name, mark, c.forInlineImage(mark), place.offsetBy(dx: x, dy: y))
        }
    }

    private func dust(_ e: Element, _ c: Canvas, _ placed: Typesetter.Placed) {
        let hidden = placed.content.marks.filter { $0.spoiler && $0.shown < 1 }
        guard let shown = hidden.first?.shown else { return }
        cover(hidden.flatMap { placed.rects($0.start..<$0.end, for: .spoiler) }, c, palette.ink(foreground(e), "text").faded(1 - shown))
        if shown > 0 { again(1.0 / 60) }
    }

    func cover(_ rects: [CGRect], _ c: Canvas, _ ink: Ink) {
        guard !rects.isEmpty else { return }
        let dust = Dust(rects, on: c, in: window)
        scatter { dust.paint(c, ink, time: $0) }
    }

    func face(_ e: Element, _ name: String) -> ShownContent.Face {
        let s = e.style
        let state = state(of: e)
        var name = name, tint = state?.tint ?? palette.ink(s.tint)
        if let image = state?.image, !image.isEmpty { name = image }
        if case let .record(symbol) = s.symbol, Images.isSymbol(name), !images.drawsSymbol(name) {
            name = symbol["fallback"]?.asString ?? ""
            tint = tint ?? palette.ink(foreground(e), "accent")
        }
        return ShownContent.Face(name: name, tint: tint)
    }
    func image(_ e: Element, _ face: ShownContent.Face, _ c: Canvas, _ rect: CGRect, _ radii: Radii, blur: Double? = nil) {
        let s = e.style, name = face.name
        if !s.checkmark.isEmpty, !images.takesInk(name), images.symbolSize(name, e) == nil, let size = images.size(name), size.width > 0, size.height > 0, size != rect.size {
            let place = LoomImagePlacement.center.rect(of: size, in: rect)
            if s.clip { return c.clipping(rect, radii) { image(e, face, $0, place, Radii(), blur: blur) } }
            return image(e, face, c, place, radii, blur: blur)
        }
        let tint = face.tint ?? (images.takesInk(name) && !s.originalColors ? palette.ink(foreground(e), "accent") : nil)
        guard !name.isEmpty, rect.width > 0, rect.height > 0 else { return }
        let blur = blur ?? look(e).blur
        func symbol() -> Bool { drawsSystemSymbol(e, name, c, rect, radii, tint ?? palette.ink(foreground(e), "accent"), blur: blur) }
        if isFixture, art == nil, images.art(name) == nil, !images.awaits(name) {
            if symbol() { return }
            if case .record = s.symbol { return }
            return standIn(c, rect, tint ?? palette.ink(foreground(e), "accent"))
        }
        draw(name, c, rect, radii, mode: s.contentMode, current: palette.ink(foreground(e), "text"), tint: tint, blur: blur, gray: s.linearGray && tint == nil, sampling: LoomImageSampling(s.sampling), symbol: symbol)
    }

    public func draw(_ name: String, _ c: Canvas, _ rect: CGRect, _ radii: Radii, mode: String, current: Ink, tint: Ink?, blur: Double = 0, gray: Bool = false, sampling: LoomImageSampling = .linear, symbol: () -> Bool = { false }) {
        if art?(name, c, rect) == true || hosted(name, c, rect, radii, mode: mode, tint: tint) { return }
        let placement = LoomImagePlacement(mode) ?? .fit
        switch gray ? images.gray(name) : images.art(name) {
        case let .vector(vector, icon)?:
            func ink(_ ink: Ink) -> Ink { gray ? Ink(rgba: LoomLinearGray.rgba(ink.packed)) : ink }
            let size = images.size(name) ?? vector.size
            func body(_ c: Canvas, _ picture: CGRect) {
                var c = c, placed = picture
                let x = picture.width / size.width, y = picture.height / size.height
                if size.width > 0, size.height > 0, abs(x - y) > 1e-9 {
                    c.t = Affine.scale(Double(x), Double(y)).then(.translation(Double(picture.minX), Double(picture.minY))).then(c.t)
                    placed = CGRect(origin: .zero, size: size)
                }
                let parts = icon.parts(vector.size, in: placed)
                if let (plate, radii, color) = parts.plate { c.fill(plate, radii, palette.ink(color).map(ink)) }
                if let turn = parts.turn { c.t = turn.then(c.t) }
                c.vector(vector, parts.picture, current: ink(current), tint: tint ?? icon.tint.map { ink(palette.ink($0, "text")) })
            }
            let parts = parts(placement, of: size, in: rect, on: c)
            switch placement {
            case .fit, .stretch: parts.forEach { body(c, $0.picture) }
            default: c.clipping(rect, radii) { c in parts.forEach { part in c.clipping(part.target, Radii()) { body($0, part.picture) } } }
            }
        case let .bitmap(id, scale)?:
            let size = CGSize(width: Double(loom_image_width(id)) / scale, height: Double(loom_image_height(id)) / scale)
            let parts = parts(placement, of: size, in: rect, on: c), sliced = placement.insets != nil
            let soft: Bool
            if blur > 0 && !sliced {
                if !radii.isZero && placement.clips {
                    var drew = false
                    c.clipping(rect, radii) { drew = $0.blurred(id, rect, picture: parts[0].picture, radius: blur, time: time, tint: tint) }
                    soft = drew
                } else {
                    soft = c.blurred(id, rect, picture: parts[0].picture, radius: blur, time: time, tint: tint)
                }
            } else {
                soft = false
            }
            let shown = sliced || soft ? id : sampled(id, sampling, c, parts[0].picture)
            if sliced, size.width > 0 {
                c.clipping(rect, radii) { c in parts.forEach { _ = c.image(id, $0.target, picture: $0.picture, Radii(), time: time, tint: tint) } }
            } else if !soft, !c.image(shown, parts[0].target, picture: parts[0].picture, radii, time: time, tint: tint) {
                placeholder(name, c, rect, radii)
            }
            if loom_image_duration(id) > 0, loom_image_frame_count(id) > 1 { pace(1.0 / 60) }
        case nil: if !images.awaits(name), !symbol() { placeholder(name, c, rect, radii) }
        }
    }

    func state(of e: Element) -> (image: String, tint: Ink?)? {
        let s = e.style
        guard s.hasStateContent, let target = Self.stateTarget(e), !target.style.disabled else { return nil }
        if pressLook === target { return (s.pressImage, s.pressImage.isEmpty ? palette.ink(s.pressTint) : nil) }
        guard hoverContent === target else { return nil }
        return (s.hoverImage, s.hoverImage.isEmpty ? palette.ink(s.hoverTint) : nil)
    }

    private static func takesState(_ e: Element) -> Bool { e.kind == .button || e.style.onTap != nil }

    private static func stateTarget(_ e: Element) -> Element? { sequence(first: e, next: \.parent).first(where: takesState) }

    func changesContent(_ e: Element) -> Bool {
        func holds(_ e: Element) -> Bool {
            e.style.hasStateContent || shownChildren(e).contains { !Self.takesState($0.element) && holds($0.element) }
        }
        return Self.takesState(e) && holds(e)
    }
    private static let pairs: [(UInt32, UInt32)] = [(0xff885e, 0xff516a), (0xffcd6a, 0xffa85c), (0x82b1ff, 0x665fff), (0xa0de7e, 0x54cb68), (0x53edd6, 0x28c9b7), (0x72d5fd, 0x2a9ef1), (0xe0a2f3, 0xd669ed)]

    enum Stand {
        case empty, track, person(Gradient, initials: String)

        init(_ name: String) {
            guard name.contains("avatar") || name.contains("photo") || name.contains("peer") else {
                self = name.hasPrefix("icon.") ? .empty : .track
                return
            }
            let hash = name.unicodeScalars.reduce(UInt32(7)) { ($0 &* 31) &+ $1.value }
            let pair = Painter.pairs[Int(hash % UInt32(Painter.pairs.count))]
            let gradient = Gradient(stops: [(0, Ink(rgb: pair.0)), (1, Ink(rgb: pair.1))], angle: 180)
            let label = name.hasPrefix("avatar") ? name.split(separator: ":", maxSplits: 1).dropFirst().first : nil
            self = .person(gradient, initials: (label ?? "").split(separator: " ").prefix(2).compactMap(\.first).map(String.init).joined().uppercased())
        }
    }

    private func parts(_ placement: LoomImagePlacement, of size: CGSize, in rect: CGRect, on c: Canvas) -> [(target: CGRect, picture: CGRect)] {
        guard case let .viewport(attached) = placement else { return placement.parts(of: size, in: rect, snapped: { c.snapped($0) }) }
        guard let scroll = c.viewport?.inverse else { return [(rect, rect)] }
        let box = c.place.then(scroll).bounds(rect), x = rect.width / box.width, y = rect.height / box.height
        guard box.width > 0, box.height > 0 else { return [(rect, rect)] }
        return [(rect, CGRect(x: rect.minX - (box.minX - attached.minX) * x, y: rect.minY - (box.minY - attached.minY) * y, width: attached.width * x, height: attached.height * y))]
    }

    private func standIn(_ c: Canvas, _ rect: CGRect, _ ink: Ink) {
        let turn = 2 * Double.pi / 180, reach = 0.3
        c.fill((0..<180).map { step in
            CGPoint(x: Double(rect.midX) + cos(Double(step) * turn) * Double(rect.width) * reach, y: Double(rect.midY) + sin(Double(step) * turn) * Double(rect.height) * reach)
        }, ink)
    }

    private var restingSize: CGSize?

    var placeholderTrack: Ink { palette.ink(.token("track"), "track").faded(0.6) }

    func stand(_ name: String) -> Stand {
        guard !isFixture, images.host == nil, !name.hasPrefix(LoomFlightRecord.ghostPrefix) else { return .empty }
        if let known = stands[name] { return known }
        if stands.count >= 1024 { stands.removeAll() }
        let made = Stand(name)
        stands[name] = made
        return made
    }
    private func placeholder(_ name: String, _ c: Canvas, _ rect: CGRect, _ radii: Radii) {
        switch stand(name) {
        case .empty: break
        case .track: c.fill(rect, radii, placeholderTrack)
        case let .person(gradient, initials):
            let round = abs(rect.width - rect.height) < 1 && radii.isZero ? Radii(Double(rect.width) / 2) : radii
            c.fill(rect, round, nil, gradient: gradient)
            guard !initials.isEmpty else { return }
            let face = Face(family: Palette.rounded, size: (Double(rect.height) * 0.42).rounded(), weight: 600)
            let block = type.line(initials, face, Ink(1, 1, 1))
            let top = Double(rect.midY) + face.size * Self.capHeight / 2 - (block.baselines.first ?? 0)
            c.text(block, x: Double(rect.minX), y: top, width: Double(rect.width), align: .center)
        }
    }

    static func source(_ e: Element) -> String { e.style.image.isEmpty ? e.style.text : e.style.image }

    func hosted(_ name: String, _ c: Canvas, _ rect: CGRect, _ radii: Radii, mode: String, tint: Ink?) -> Bool {
        let asked = restingSize ?? rect.size, flying = flights?.picture(named: name) ?? swipes.picture(named: name).map { HostPicture(id: $0) }
        guard let shown = flying ?? images.hosted(name, asked, mode: mode) else { return images.hostHandles(name) }
        func paint(_ picture: HostPicture, on c: Canvas) {
            let size = picture.size
            if size.width > 0 { _ = c.image(picture.id, rect, picture: (LoomImagePlacement(mode) ?? .fit).rect(of: size, in: rect), radii, time: time, tint: tint) }
        }
        if let leaving = shown.leaving {
            cross(.fade, leaving.arrival, by: rect.size, on: c, from: { paint(HostPicture(id: leaving.id, scale: leaving.scale), on: $0) }, to: { paint(shown, on: $0) })
            again(1.0 / 60)
        } else {
            paint(shown, on: c)
        }
        if let next = shown.next { pace(next) }
        return true
    }

    func toggleChoice(_ e: Element) -> Bool? {
        guard let choice = toggleChoices[ObjectIdentifier(e)], choice.toggle === e else { return nil }
        return choice.side
    }


    func indicator(_ e: Element) -> Double {
        if bar.shown === e { return 1 }
        guard let scrolled, scrolled.element === e else { return 0 }
        return LoomScrollIndicator.strength(age: time - scrolled.at, style: ScrollBar.style(for: e))
    }
}
