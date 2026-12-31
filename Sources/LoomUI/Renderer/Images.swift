import CLoomHost
import Foundation
@_spi(LoomDesktop) import LoomCompiler
import LoomCore
@_spi(LoomDesktop) import LoomUI

public struct HostPicture {
    let id: UInt32
    var next: Double?
    var scale = 1.0
    var isLent = false
    var leaving: (id: UInt32, scale: Double, arrival: Double, rate: Double)?

    public init(id: UInt32, next: Double? = nil, scale: Double = 1.0) {
        (self.id, self.next, self.scale) = (id, next, scale)
    }
}

public final class Images {
    public enum Art {
        case vector(LoomVector, Icon)
        case bitmap(UInt32, scale: Double)
    }

    private final class Note {
        fileprivate var isAwaited = false
        fileprivate var art: Art?
        fileprivate var frame: Int
        fileprivate var isShown: Bool { if case let .bitmap(id, _)? = art { loom_host_page_shows_picture(id) } else { false } }

        fileprivate init(_ art: Art? = nil, frame: Int) { (self.art, self.frame) = (art, frame) }
    }

    struct Plate {
        let shape: String
        let color: ColorRef
        let inset: Double
        let side: Double

        init?(_ text: String) {
            let parts = text.split(separator: ":").map(String.init)
            guard parts.count == 4, let color = ColorRef(string: parts[1]), let inset = Double(parts[2]), let side = Double(parts[3]), side > 0 else { return nil }
            (shape, self.color, self.inset, self.side) = (parts[0], color, inset, side)
        }
    }

    public struct Icon: Decodable {
        private enum Keys: CodingKey { case file, tint, plate, flip, mirror, zoom }

        let file: String
        let tint: ColorRef?
        let base: Plate?
        let flip: Bool?
        let mirror: Bool?
        let zoom: Double?

        func parts(_ size: CGSize, in picture: CGRect) -> (plate: (CGRect, Radii, ColorRef)?, picture: CGRect, turn: Affine?) {
            var picture = picture, plate: (CGRect, Radii, ColorRef)?
            if let base {
                let k = picture.width / CGFloat(base.side), rect = picture.insetBy(dx: k * CGFloat(base.inset), dy: k * CGFloat(base.inset))
                plate = (rect, Radii(base.shape == "circle" ? Double(rect.width) / 2 : base.shape == "round" ? Double(k) * 5 : 0), base.color)
                picture = CGRect(x: picture.midX - size.width * k / 2, y: picture.midY - size.height * k / 2, width: size.width * k, height: size.height * k)
            }
            guard flip == true || mirror == true else { return (plate, picture, nil) }
            let x = Double(picture.midX), y = Double(picture.midY)
            return (plate, picture, Affine.translation(-x, -y).then(.scale(mirror == true ? -1 : 1, flip == true ? -1 : 1)).then(.translation(x, y)))
        }

        init(file: String, tint: String? = nil) {
            (self.file, self.tint) = (file, tint.flatMap { ColorRef(string: $0) })
            (base, flip, mirror, zoom) = (nil, nil, nil, nil)
        }

        public init(from decoder: Decoder) throws {
            let fields = try decoder.container(keyedBy: Keys.self)
            file = try fields.decode(String.self, forKey: .file)
            tint = try fields.decodeIfPresent(String.self, forKey: .tint).flatMap { ColorRef(string: $0) }
            base = try fields.decodeIfPresent(String.self, forKey: .plate).flatMap(Plate.init)
            flip = try fields.decodeIfPresent(Bool.self, forKey: .flip)
            mirror = try fields.decodeIfPresent(Bool.self, forKey: .mirror)
            zoom = try fields.decodeIfPresent(Double.self, forKey: .zoom)
        }
    }

    private let folder, mediaFolder: URL?
    private let icons: [String: Icon], media: [String: String]
    private var arts: [String: Art?] = [:]
    private var notes: [String: Note] = [:], leaving: Set<String> = []
    private var frame = 0, isPainting = false
    private(set) var handles: [String: UInt32] = [:]
    var symbols: [SystemSymbol.Look: SystemSymbol?] = [:]
    private var registeredImages: [String: (revision: Int, image: LoomLottieImage, session: UInt64)] = [:]
    private var registryObserver: NSObjectProtocol?, awaitingData: Set<String> = []
    typealias ThemePicture = (pixels: [UInt8], width: Int, scale: Double)

    enum NamedPicture { case vector(LoomVector), bitmap(ThemePicture) }

    private(set) var generation = 0
    private var iconSet: LoomIconCatalog?
    var inkPalette: Palette?
    private var themed: ((String) -> ThemePicture?)?
    private var themePictures: [String: (picture: OwnedDerivedImage, scale: Double)?] = [:]
    private var named: ((String) -> NamedPicture?)?
    private var namedArts: [String: (art: Art, picture: OwnedDerivedImage?)?] = [:]
    let bitmapScale = 2.0
    public var probe: (UInt32) -> (state: UInt32, size: CGSize) = { (loom_image_state($0), CGSize(width: Double(loom_image_width($0)), height: Double(loom_image_height($0)))) }
    var close: (UInt32) -> Void = loom_image_close
    private var session = loom_image_session()

    static let inkKey = "LoomRenderer.inkResources"
    private static var inkResources: Images? { Thread.current.threadDictionary[inkKey] as? Images }
    private static var pageOwner: Screen? { inkResources == nil ? Screen.rustResourceOwner : nil }
    static func requestImage(_ name: String, _ mode: String, _ width: Double, _ height: Double, _ scale: Double, _ current: UInt32, media: Bool) -> LoomPageImage {
        if let images = inkResources {
            return images.pageImage(name, mode: mode, size: CGSize(width: width, height: height), scale: scale, current: Ink(rgba: current), media: media)
        }
        guard let screen = Screen.rustResourceOwner else { return LoomPageImage() }
        return screen.images.pageImage(name, mode: mode, size: CGSize(width: width, height: height), scale: scale,
                                       current: Ink(rgba: current), painter: screen.painter, flights: screen.top.flights, media: media)
    }

    public init(icons: URL?, media: URL?) throws {
        _ = Environment.answersClusters
        loom_host_page_text_images_source { host, generation, request in
            guard let text = Images.pageOwner?.rustHostText(String(cString: host)), text.generation == generation else { return }
            let items = text.emoji.filter { !$0.id.isEmpty && !$0.id.contains("\n") }
            let visible = CGRect(x: request.x, y: request.y, width: request.width, height: request.height)
            let draw = Images.pageOwner?.hostedPage == nil ? text.pictureTiles : text.tiles
            let tiles = draw?(visible, request.scale, Ink(request.r, request.g, request.b, request.a)) ?? []
            var places = tiles.map { LoomPageTextImage(x: $0.frame.minX, y: $0.frame.minY, width: $0.frame.width, height: $0.frame.height, handle: $0.picture.id, in_line: false, covered: false) }
            places += items.map { LoomPageTextImage(x: $0.rect.minX, y: $0.rect.minY, width: $0.rect.width, height: $0.rect.height, handle: 0, in_line: true, covered: $0.spoiler) }
            withExtendedLifetime(tiles) {
                loom_host_page_text_images_set(text.size.width, text.size.height, text.emojiInk?.packed ?? 0,
                                               items.map(\.id).joined(separator: "\n"), places, places.count)
            }
        }
        registrationsChanged = loom_host_page_registered_image_changed
        loom_host_page_image_versions { name in
            let name = String(cString: name)
            guard let screen = Images.pageOwner, screen.images.host == nil || screen.images.hostUsesDeclaredNames else { return LoomRegisteredAsset() }
            guard let source = screen.painter.mediaPlayers.source(name), let id = source.dataID, !screen.images.hostHandles(name) else { return LoomRegisteredAsset(version: .max, handle: 0) }
            let image = screen.images.registeredImages[id]
            return LoomRegisteredAsset(version: UInt64(source.payload?.revision ?? 0) + 1, handle: image.flatMap { $0.session == loom_image_session() ? $0.image.id : nil } ?? 0)
        }
        loom_host_page_image_relation { old, new in
            Images.pageOwner?.images.sameContent(String(cString: old), String(cString: new)).map { $0 ? 2 : 1 } ?? 0
        }
        loom_host_page_inline_media { owner, tint, index, count, name, x, y, width, height, hidden in
            guard let screen = Images.pageOwner, screen.hostedPage != nil, screen.hostingView?.images != nil, screen.document.uses(.spans),
                  let element = screen.runtime.projectedElement(instance: owner), element.kind == .text, !element.style.spans.isNull else { return }
            if index == 0 { screen.emojiItems.removeAll(keepingCapacity: true) }
            screen.emojiItems.append((CGRect(x: x, y: y, width: width, height: height), String(cString: name), hidden))
            guard index + 1 == count, let pictures = screen.painter.mountEmoji?(screen.emojiItems, element, .zero, Ink(rgba: tint)) else { return }
            for (i, picture) in pictures.enumerated() {
                if let p = picture { loom_host_page_inline_reply(UInt32(i), p.id, p.frame.minX, p.frame.minY, p.frame.width, p.frame.height) }
            }
        }
        loom_host_page_media_source { Images.requestImage(String(cString: $0), String(cString: $1), $2, $3, $4, $5, media: true) }
        loom_host_page_image_source { Images.requestImage(String(cString: $0), String(cString: $1), $2, $3, $4, $5, media: false) }
        loom_host_page_model_source { Images.pageOwner?.requestModel(String(cString: $0), $1) }
        let isSet = icons?.pathExtension.lowercased() == "lvt"
        iconSet = isSet ? try icons.map(LoomIconCatalog.init(file:)) : nil
        folder = isSet ? nil : icons
        let index = folder?.appendingPathComponent("icons.json")
        self.icons = try index.flatMap { FileManager.default.fileExists(atPath: $0.path) ? $0 : nil }
            .map { try JSONDecoder().decode([String: Icon].self, from: Data(contentsOf: $0)) } ?? [:]
        mediaFolder = media?.deletingLastPathComponent()
        self.media = try media.map { try JSONDecoder().decode([String: String].self, from: Data(contentsOf: $0)) } ?? [:]
    }

    deinit {
        if let registryObserver { NotificationCenter.default.removeObserver(registryObserver) }
        for item in registeredImages.values { loom_image_close_lottie(item.image) }
        Set(themePictures.keys).union(namedArts.keys).forEach { asking($0, false) }
        if session == loom_image_session() {
            handles.values.forEach(close)
            for case let symbol? in symbols.values { loom_image_symbol_close(symbol.id) }
        }
    }

    private func closeRegisteredImage(_ id: String) {
        guard let item = registeredImages.removeValue(forKey: id) else { return }
        loom_image_close_lottie(item.image)
    }

    func registeredPicture(_ source: LoomMediaSource) -> (image: LoomLottieImage, revision: Int)? {
        guard source.kind == "lottie", let id = source.dataID else { return nil }
        if registryObserver == nil {
            registryObserver = NotificationCenter.default.addObserver(forName: LoomMediaData.didChange, object: nil, queue: nil) { [weak self] notification in
                guard let self, let key = notification.userInfo?[LoomMediaData.changedIDKey] as? String,
                      self.awaitingData.remove(key) != nil || self.registeredImages[key] != nil else { return }
                self.closeRegisteredImage(key)
                self.registrationsChanged()
                RenderWindows.current.redraw(64)
            }
        }
        guard let payload = source.payload, !payload.data.isEmpty, payload.data.count <= loom_image_lottie_limit() else { awaitingData.insert(id); return nil }
        if let known = registeredImages[id], known.revision == payload.revision, known.image.id == 0 || known.session == loom_image_session() {
            return known.image.id == 0 ? nil : (known.image, known.revision)
        }
        closeRegisteredImage(id)
        let image = loom_image_load_lottie(Array(payload.data), payload.data.count)
        registeredImages[id] = (payload.revision, image, loom_image_session())
        return image.id == 0 ? nil : (image, payload.revision)
    }

    private func open(_ url: URL) -> UInt32 {
        if let known = handles[url.path] { return known }
        let id = loom_image_open(url.path)
        handles[url.path] = id
        return id
    }

    public func art(_ name: String) -> Art? { hostHandles(name) ? nil : themeArt(name) }

    func themeArt(_ name: String) -> Art? {
        if let known = arts[name] { return known }
        if leaving.contains(name), isWatched(name) { drop(name) }
        if let note = notes[name] { note.frame = frame; return note.art }
        if name.hasPrefix(LoomFlightRecord.ghostPrefix) { return nil }
        let note = Note(frame: frame)
        notes[name] = note
        note.art = themePicture(name)
        let isWatched = isWatched(name)
        note.isAwaited = isWatched && note.art == nil
        if note.art == nil, !isWatched {
            note.art = packed(name).map { .vector($0, Icon(file: name)) } ?? load(name) ?? namedArt(name)
            if note.art == nil { Log.missing("image", name) }
        }
        if isWatched || leaving.contains(name) || notes[name] !== note { note.frame = frame }
        else { (notes[name], arts[name]) = (nil, .some(note.art)) }
        return note.art
    }

    public func holds(_ name: String) -> Bool {
        if hostHandles(name) { return true }
        if let known = arts[name] { return known != nil }
        if notes[name] != nil || isWatched(name) { return art(name) != nil }
        return lookup(name) != nil || themePicture(name) != nil || packed(name) != nil || icon(name) != nil || namedArt(name) != nil
    }

    public func awaits(_ name: String) -> Bool { notes[name]?.isAwaited == true }

    func beginFrame() {
        let current = loom_image_session()
        if session != current {
            session = current
            (handles, symbols, registeredImages, awaitingData) = ([:], [:], [:], [])
            wear(icons: iconSet, pictures: themed, named: named)
        }
        for name in leaving where !mayShow(name) || isWatched(name) { drop(name) }
        frame &+= 1
        isPainting = true
    }

    func endFrame() { isPainting = false }

    func invalidate(_ names: Set<String>) -> Bool {
        let isShown = names.contains { mayShow($0) && isWatched($0) }
        forget(names)
        return isShown
    }

    func forget(_ names: Set<String>) {
        if !names.isEmpty { registrationsChanged() }
        for name in names {
            guard mayShow(name) else { drop(name); continue }
            leaving.insert(name)
            guard let art = arts.removeValue(forKey: name) else { continue }
            notes[name] = Note(art, frame: frame)
            generation += 1
        }
        letGoUnlessDrawn()
    }

    func letGoUnlessDrawn() {
        guard !isDrawn() else { return }
        leaving.forEach(drop)
    }

    private func mayShow(_ name: String) -> Bool { notes[name].map { isPainting || $0.frame == frame || $0.isShown } ?? (arts[name] != nil) }

    private func drop(_ name: String) {
        leaving.remove(name)
        notes.removeValue(forKey: name)
        let theme = themePictures.removeValue(forKey: name), art = namedArts.removeValue(forKey: name)
        if theme != nil || art != nil { asking(name, false) }
    }

    private func packed(_ name: String) -> LoomVector? { lookup(name) == nil ? iconSet?.vector(named: name) : nil }

    func takesInk(_ name: String) -> Bool {
        guard !hostHandles(name) else { return false }
        if iconSet != nil, themePicture(name) == nil, packed(name) != nil { return true }
        guard named != nil, !isWatched(name) else { return false }
        if let known = namedArts[name] { return known != nil && themePicture(name) == nil }
        return icon(name) == nil && themePicture(name) == nil && namedArt(name) != nil
    }

    private func namedArt(_ name: String) -> Art? {
        guard let named, lookup(name) == nil, !name.utf8.contains(UInt8(ascii: ":")), LoomRuntimeLimits.isPlainImageName(name) else { return nil }
        if let known = namedArts[name] { return known?.art }
        namedArts[name] = .some(nil)
        asking(name, true)
        guard !hasSystemSymbol(name), let source = named(name), namedArts[name] != nil else { return nil }
        switch source {
        case let .vector(vector): namedArts[name] = (.vector(vector, Icon(file: name)), nil)
        case let .bitmap(source):
            guard let picture = OwnedDerivedImage(source.pixels, width: UInt32(source.width)) else { return nil }
            namedArts[name] = (.bitmap(picture.id, scale: source.scale), picture)
        }
        return namedArts[name]??.art
    }

    func wear(icons: LoomIconCatalog?, pictures: ((String) -> ThemePicture?)?, named: ((String) -> NamedPicture?)? = nil) {
        Set(themePictures.keys).union(namedArts.keys).forEach(drop)
        registrationsChanged()
        (iconSet, themed, self.named, arts, notes, leaving) = (icons, pictures, named, [:], [:], [])
        generation += 1
    }

    private func themePicture(_ name: String) -> Art? {
        guard !name.isEmpty, lookup(name) == nil, themed != nil else { return nil }
        if let made = themePictures[name] { return made.map { .bitmap($0.picture.id, scale: $0.scale) } }
        themePictures[name] = .some(nil)
        asking(name, true)
        let result = themed?(name).flatMap { source in OwnedDerivedImage(source.pixels, width: UInt32(source.width)).map { ($0, source.scale) } }
        guard themePictures[name] != nil else { return nil }
        themePictures[name] = .some(result)
        return result.map { .bitmap($0.0.id, scale: $0.1) }
    }

    static func isSymbol(_ name: String) -> Bool { !name.isEmpty && name.utf8.allSatisfy { 97...122 ~= $0 || 48...57 ~= $0 || $0 == 46 } }

    private func icon(_ name: String) -> (file: URL, entry: Icon)? {
        guard let folder else { return nil }
        let entry = icons[name] ?? Self.named(name)
        let root = LoomScreenBuild.sourceFile(folder, followingLinks: false), file = LoomScreenBuild.sourceFile(folder.appendingPathComponent(entry.file), followingLinks: false)
        guard file.path.hasPrefix(root.path + "/"), FileManager.default.fileExists(atPath: file.path) else { return nil }
        return (file, entry)
    }

    private func load(_ name: String) -> Art? {
        if let file = lookup(name) { return .bitmap(open(file), scale: 1) }
        guard let (file, entry) = icon(name) else { return nil }
        guard file.pathExtension.lowercased() == "svg" else { return .bitmap(open(file), scale: bitmapScale) }
        do {
            return .vector(try LoomSVG.compile(String(contentsOf: file, encoding: .utf8)).vector, entry)
        } catch {
            Log.warn("\(file.lastPathComponent): \(error)")
            return nil
        }
    }

    private static func named(_ name: String) -> Icon {
        let parts = name.split(separator: ":").map(String.init)
        if parts.count > 1, parts[0] == "theme" {
            return Icon(file: parts[1] + ".svg", tint: parts.count > 2 ? parts[2] + (parts.count > 3 ? "@" + parts[3] : "") : nil)
        }
        if parts.count > 3, parts[0] == "symbol" { return Icon(file: "symbol." + parts[1] + ".svg", tint: parts[3] == "gray" ? "secondary" : parts[3]) }
        return Icon(file: (name.hasPrefix("icon.") ? String(name.dropFirst(5)) : name) + ".svg")
    }

    private func lookup(_ name: String) -> URL? {
        guard let mediaFolder, !name.isEmpty else { return nil }
        let file = media[name] ?? media.filter { $0.key.hasSuffix("*") && name.hasPrefix($0.key.dropLast()) }.max { $0.key.count < $1.key.count }?.value
        return file.map { mediaFolder.appendingPathComponent($0) }
    }

    private var registrationsChanged: () -> Void = {}
    var hostUsesDeclaredNames = false
    public var host: ((String, CGSize) -> HostPicture?)? { didSet { hostUsesDeclaredNames = false; registrationsChanged() } }
    private(set) var hostMode = "fill"
    var asksHost: (String) -> Bool = { _ in false }
    private var asked: (name: String, handles: Bool, frame: Int)?
    var sameContent: (_ one: String, _ other: String) -> Bool? = { _, _ in nil }
    var hostLoads: (_ name: String, _ size: CGSize, _ mode: String) -> UInt32? = { _, _, _ in nil }
    var isWatched: (String) -> Bool = { _ in false }
    var isDrawn: () -> Bool = { true }
    var asking: (_ name: String, _ isAsking: Bool) -> Void = { _, _ in }
    var hostSize: ((String) -> CGSize?)?

    func hostHandles(_ name: String) -> Bool {
        if !isPainting || asked?.frame != frame || asked?.name != name { asked = (name, asksHost(name), frame) }
        return asked?.handles == true
    }

    static func hostMode(_ mode: String) -> String { mode.isEmpty ? "fill" : mode }

    func hosted(_ name: String, _ size: CGSize, mode: String) -> HostPicture? {
        hostMode = Images.hostMode(mode)
        defer { hostMode = "fill" }
        return host?(name, size)
    }

    func pageImage(_ name: String, mode: String, size: CGSize, scale: Double, current: Ink, painter: Painter? = nil, flights: Flights? = nil, media: Bool = false) -> LoomPageImage {
        func borrowed(_ picture: HostPicture, template: Bool = false, isHosted: Bool = false) -> LoomPageImage {
            let leaving = picture.leaving
            return loom_host_page_borrowed_picture(picture.id, picture.scale, template, isHosted, picture.isLent,
                                                   leaving?.id ?? 0, leaving?.scale ?? 1, leaving?.arrival ?? 0, leaving?.rate ?? 0)
        }
        if name == "\u{1f}wallpaper" {
            if let painter { return painter.themeWallpaperPicture().map { borrowed(HostPicture(id: $0)) } ?? LoomPageImage() }
            if let known = themePictures[name] { return known.map { borrowed(HostPicture(id: $0.picture.id)) } ?? LoomPageImage() }
            guard case let .pattern(image, _, _, _, _)? = inkPalette?.wallpaper().mode else { return LoomPageImage() }
            let picture = OwnedDerivedImage(image.packedPixels, width: UInt32(image.width))
            themePictures[name] = .some(picture.map { ($0, 1) })
            return picture.map { borrowed(HostPicture(id: $0.id)) } ?? LoomPageImage()
        }
        let mask = mode == "\u{1f}mask"
        if !mask, let picture = painter?.swipes.picture(named: name).map({ HostPicture(id: $0) }) ?? flights?.picture(named: name) { return borrowed(picture, isHosted: true) }
        if !mask, let picture = hosted(name, size, mode: mode) {
            let image = borrowed(picture, isHosted: true)
            return hostUsesDeclaredNames && picture.leaving == nil && image.id != 0 ? loom_page_registered(image) : image
        }
        if !mask, let source = painter.map({ $0.mediaPlayers.source(name) }) ?? LoomMediaSource(name) {
            if source.isData, source.kind == "lottie" {
                return loom_page_registered(registeredPicture(source).map { borrowed(HostPicture(id: $0.image.id), isHosted: true) } ?? loom_page_image_miss(source.payload == nil ? LoomPicturePending : LoomPictureFailed))
            }
            if let id = picture(name) ?? picture(source.identity) { return borrowed(HostPicture(id: id)) }
        }
        if media, let id = picture(name) { return borrowed(HostPicture(id: id)) }
        switch media ? nil : (mask ? maskArt(name) : art(name)) {
        case let .bitmap(id, scale)?:
            guard probe(id).state != 0 else { return loom_page_image_miss(LoomPicturePending) }
            let image = borrowed(HostPicture(id: id, scale: scale), template: takesInk(name))
            return isWatched(name) ? image : loom_page_registered(image)
        case let .vector(vector, icon)?:
            guard let natural = self.size(name, mask: mask), natural.width > 0, natural.height > 0,
                  let palette = painter?.palette ?? inkPalette else { return loom_page_image_miss(LoomPictureFailed) }
            let factor = min((size == .zero ? 1 : max(size.width / natural.width, size.height / natural.height)) * scale,
                             PictureFrame.side / max(natural.width, natural.height),
                             sqrt(PictureFrame.pixels / (natural.width * natural.height)))
            guard factor.isFinite, factor > 0 else { return loom_page_image_miss(LoomPictureFailed) }
            let width = max(1, Int((natural.width * factor).rounded())), height = max(1, Int((natural.height * factor).rounded()))
            let tint = icon.tint.map { palette.ink($0, "text").packed }, hasPlate = icon.base != nil
            guard let pixels = vector.pixels(width: width, height: height, current: current, icon: icon, plate: icon.base.flatMap { palette.ink($0.color) }, tint: tint) else { return loom_page_image_miss(LoomPictureFailed) }
            let made = loom_image_derived_made(pixels, pixels.count, UInt32(width))
            return loom_page_vector(made, natural.width, natural.height, takesInk(name), tint != nil || hasPlate, hasPlate ? 0 : tint ?? 0)
        case nil:
            var image = LoomPageImage()
            if mask || (!media && awaits(name)) {
                return loom_page_image_miss(awaits(name) && mode != "\u{1f}effect" ? LoomPicturePending : LoomPictureAbsent)
            }
            switch painter?.stand(name) ?? .empty {
            case .empty:
                guard !media, hostHandles(name) else { return loom_page_image_miss(LoomPictureAbsent) }
                guard let slot = hostLoads(name, size, mode) else { return loom_page_registered(loom_page_image_miss(LoomPictureFailed)) }
                if loom_image_width(slot) == 0 { _ = loom_image_show(slot, 1, 1, [0, 0, 0, 0], 4) }
                var waiting = borrowed(HostPicture(id: slot), isHosted: true)
                (waiting.width, waiting.height, waiting.miss) = (size.width, size.height, UInt8(LoomPictureReserved.rawValue))
                return loom_page_registered(waiting)
            case .track: image.fallback_tint = painter?.placeholderTrack.packed ?? 0
            case let .person(start, end): (image.fallback_tint, image.fallback_end) = (start.packed, end.packed)
            }
            (image.width, image.height, image.has_tint) = (size.width, size.height, true)
            return !media && hostUsesDeclaredNames && hostHandles(name) ? loom_page_registered(image) : image
        }
    }

    func picture(_ name: String) -> UInt32? { lookup(name).map(open) }

    func kind(_ name: String) -> LoomContentTransition.Picture { name.isEmpty ? .none : lookup(name) != nil || art(name) == nil ? .hosted : .plain }

    func maskArt(_ name: String) -> Art? { picture(name).map { .bitmap($0, scale: 1) } ?? themeArt(name) }

    func size(_ name: String) -> CGSize? { size(name, mask: false) }
    private func size(_ name: String, mask: Bool) -> CGSize? {
        if !mask, hostHandles(name) { return hostSize?(name) }
        switch mask ? maskArt(name) : art(name) {
        case let .vector(vector, icon)?:
            if let base = icon.base { return CGSize(width: base.side, height: base.side) }
            let zoom = CGFloat(icon.zoom ?? 1)
            return CGSize(width: vector.size.width * zoom, height: vector.size.height * zoom)
        case let .bitmap(id, scale)?:
            let bitmap = probe(id)
            guard bitmap.state == 1 else { return nil }
            return CGSize(width: bitmap.size.width / scale, height: bitmap.size.height / scale)
        case nil: return nil
        }
    }

    func loading(_ name: String) -> Bool {
        guard case let .bitmap(id, _)? = art(name) else { return false }
        return probe(id).state == 0
    }
}
