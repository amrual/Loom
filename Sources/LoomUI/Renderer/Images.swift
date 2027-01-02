import CLoomHost
import Foundation
@_spi(LoomDesktop) import LoomCompiler
import LoomCore
@_spi(LoomDesktop) import LoomUI

public typealias HostPicture = LoomPageImage

extension LoomPageImage {
    public init(id: UInt32, scale: Double = 1.0, hosted: Bool = true, template: Bool = false) {
        self.init()
        borrowed = true
        self.id = id
        self.scale = scale
        is_hosted = hosted
        is_template = template
    }
}

public final class Images {
    public enum Art {
        case vector(LoomVector, Icon)
        case bitmap(UInt32, scale: Double)
    }

    private final class Note {
        fileprivate var isAwaited = false
        fileprivate var asked = false
        fileprivate var takesInk = false
        fileprivate var art: Art?
        fileprivate var picture: OwnedDerivedImage?
        fileprivate var frame: Int?
        fileprivate var isShown: Bool { if case let .bitmap(id, _)? = art { loom_host_page_shows_picture(id) } else { false } }

        fileprivate func install(_ source: ThemePicture) {
            picture = OwnedDerivedImage(source.pixels, width: UInt32(source.width))
            art = picture.map { .bitmap($0.id, scale: source.scale) }
        }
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
    private var notes: [String: Note] = [:], leaving: Set<String> = []
    private var frame = 0, isPainting = false
    private(set) var handles: [String: UInt32] = [:]
    var symbols: [SystemSymbol.Look: CGSize?] = [:]
    private var registryObserver: NSObjectProtocol?
    private var owner: UInt64 { UInt64(UInt(bitPattern: ObjectIdentifier(self))) }
    typealias ThemePicture = (pixels: [UInt8], width: Int, scale: Double)

    enum NamedPicture { case vector(LoomVector), bitmap(ThemePicture) }

    private var iconSet: LoomIconCatalog?
    var inkPalette: Palette?
    private var themed: ((String) -> ThemePicture?)?
    private var named: ((String) -> NamedPicture?)?
    public var probe: (UInt32) -> (state: UInt32, size: CGSize) = { (loom_image_state($0), CGSize(width: Double(loom_image_width($0)), height: Double(loom_image_height($0)))) }
    var close: (UInt32) -> Void = loom_image_close
    private var session = loom_image_session()

    static let inkKey = "LoomRenderer.inkResources"
    private static var inkResources: Images? { Thread.current.threadDictionary[inkKey] as? Images }
    private static var pageOwner: Screen? { inkResources == nil ? Screen.rustResourceOwner : nil }
    static var request: UInt64 = 0
    static func requestImage(_ name: String, _ mode: String, _ width: Double, _ height: Double, _ scale: Double, _ current: UInt32, _ number: UInt64, media: Bool) -> LoomPageImage {
        if name.isEmpty {
            DesktopStage.release(number)
            return LoomPageImage()
        }
        request = number
        defer { request = 0 }
        let ink = inkResources
        let screen = ink == nil ? Screen.rustResourceOwner : nil
        guard let images = ink ?? screen?.images else { return LoomPageImage() }
        var image = images.pageImage(name, mode: mode, size: CGSize(width: width, height: height), scale: scale,
                                     current: Ink(rgba: current), painter: screen?.painter, flights: screen?.top.flights, media: media)
        if image.id == 0 { DesktopStage.sign(&image, as: number) }
        return image
    }

    public init(icons: URL?, media: URL?) throws {
        _ = Environment.answersClusters
        loom_host_page_media_source({ host, generation, request in
            guard let text = Images.pageOwner?.rustHostText(String(cString: host)), text.generation == generation else { return }
            let items = text.emoji.filter { !$0.id.isEmpty && !$0.id.contains("\n") }
            let visible = CGRect(x: request.x, y: request.y, width: request.width, height: request.height)
            let tiles = text.tiles?(visible, request.scale, Ink(request.r, request.g, request.b, request.a)) ?? []
            var places = tiles.map { LoomPageTextImage(x: $0.frame.minX, y: $0.frame.minY, width: $0.frame.width, height: $0.frame.height, handle: $0.picture.id, in_line: false, covered: false) }
            places += items.map { LoomPageTextImage(x: $0.rect.minX, y: $0.rect.minY, width: $0.rect.width, height: $0.rect.height, handle: 0, in_line: true, covered: $0.spoiler) }
            withExtendedLifetime(tiles) {
                loom_host_page_text_images_set(text.size.width, text.size.height, text.emojiInk?.packed ?? 0,
                                               items.map(\.id).joined(separator: "\n"), places, places.count)
            }
        }, { name in
            let name = String(cString: name)
            guard let screen = Images.pageOwner, screen.images.host == nil || screen.images.hostUsesDeclaredNames else { return LoomRegisteredAsset() }
            guard let source = screen.painter.mediaPlayers.source(name), let id = source.dataID, !screen.images.hostHandles(name) else { return LoomRegisteredAsset(version: .max, handle: 0) }
            var request = LoomLottieRequest(owner: screen.images.owner, revision: UInt64(source.payload?.revision ?? 0), length: 0, action: UInt32(LoomLottieFind), upload: false, removed: false)
            let image = loom_image_load_lottie(&request, id, id.utf8.count, nil, 0)
            return LoomRegisteredAsset(version: request.revision + 1, handle: image.id)
        }, { old, new in
            Images.pageOwner?.images.sameContent(String(cString: old), String(cString: new)).map { $0 ? 2 : 1 } ?? 0
        }, { owner, tint, index, count, name, x, y, width, height, hidden in
            guard let screen = Images.pageOwner, screen.hostedPage != nil, screen.hostingView?.images != nil, screen.document.uses(.spans),
                  let element = screen.runtime.projectedElement(instance: owner), element.kind == .text, !element.style.spans.isNull else { return }
            if index == 0 { screen.emojiItems.removeAll(keepingCapacity: true) }
            screen.emojiItems.append((CGRect(x: x, y: y, width: width, height: height), String(cString: name), hidden))
            guard index + 1 == count, let pictures = screen.painter.mountEmoji?(screen.emojiItems, element, .zero, Ink(rgba: tint)) else { return }
            for (i, picture) in pictures.enumerated() {
                if let p = picture { loom_host_page_inline_reply(UInt32(i), p.id, p.frame.minX, p.frame.minY, p.frame.width, p.frame.height) }
            }
        }, {
            Images.requestImage(String(cString: $0), String(cString: $1), $2, $3, $4, $5, $6, media: true)
        }, { Images.pageOwner?.requestModel(String(cString: $0), $1) })
        loom_host_page_image_source { Images.requestImage(String(cString: $0), String(cString: $1), $2, $3, $4, $5, $6, media: false) }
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
        if registryObserver != nil {
            var request = LoomLottieRequest(owner: owner, revision: 0, length: 0, action: UInt32(LoomLottieClear), upload: false, removed: false)
            _ = loom_image_load_lottie(&request, "", 0, nil, 0)
        }
        for (name, note) in notes where note.asked { asking(name, false) }
        if session == loom_image_session() {
            handles.values.forEach(close)
        }
    }

    func registeredPicture(_ source: LoomMediaSource) -> (image: LoomLottieImage, revision: Int)? {
        guard source.kind == "lottie", let id = source.dataID else { return nil }
        if registryObserver == nil {
            registryObserver = NotificationCenter.default.addObserver(forName: LoomMediaData.didChange, object: nil, queue: nil) { [weak self] notification in
                guard let self, let key = notification.userInfo?[LoomMediaData.changedIDKey] as? String else { return }
                var request = LoomLottieRequest(owner: self.owner, revision: 0, length: 0, action: UInt32(LoomLottieForget), upload: false, removed: false)
                _ = loom_image_load_lottie(&request, key, key.utf8.count, nil, 0)
                guard request.removed else { return }
                loom_host_page_registered_image_changed()
                RenderWindows.current.redraw(64)
            }
        }
        let payload = source.payload
        var request = LoomLottieRequest(owner: owner, revision: UInt64(payload?.revision ?? 0), length: payload?.data.count ?? 0, action: UInt32(LoomLottieUse), upload: false, removed: false)
        var image = loom_image_load_lottie(&request, id, id.utf8.count, nil, 0)
        if request.upload, let payload { image = loom_image_load_lottie(&request, id, id.utf8.count, Array(payload.data), payload.data.count) }
        return image.id == 0 ? nil : (image, Int(request.revision))
    }

    private func open(_ url: URL) -> UInt32 {
        if let known = handles[url.path] { return known }
        let id = loom_image_open(url.path)
        handles[url.path] = id
        return id
    }

    public func art(_ name: String) -> Art? { hostHandles(name) ? nil : themeArt(name) }

    func themeArt(_ name: String) -> Art? {
        if let note = notes[name] {
            if note.frame == nil { return note.art }
            if leaving.contains(name), isWatched(name) { drop(name) }
            else {
                note.frame = frame
                return note.art
            }
        }
        if name.hasPrefix(LoomFlights.ghostPrefix) { return nil }
        let note = Note()
        note.frame = frame
        notes[name] = note
        let file = lookup(name)
        if file == nil, !name.isEmpty, let themed {
            note.asked = true
            asking(name, true)
            let picture = themed(name)
            guard notes[name] === note else { return nil }
            if let picture { note.install(picture) }
        }
        let isWatched = isWatched(name)
        note.isAwaited = isWatched && note.art == nil
        if note.art == nil, !isWatched {
            if let file {
                note.art = .bitmap(open(file), scale: 1)
            } else if let vector = iconSet?.vector(named: name) {
                note.art = .vector(vector, Icon(file: name))
                note.takesInk = true
            } else if let icon = load(name) {
                note.art = icon
            } else if let named, !name.utf8.contains(UInt8(ascii: ":")), LoomRuntimeLimits.isPlainImageName(name) {
                if !note.asked { asking(name, true) }
                note.asked = true
                if !hasSystemSymbol(name), let source = named(name) {
                    guard notes[name] === note else { return nil }
                    switch source {
                    case let .vector(vector): note.art = .vector(vector, Icon(file: name))
                    case let .bitmap(picture): note.install(picture)
                    }
                    note.takesInk = note.art != nil
                }
            }
            if note.art == nil { Log.missing("image", name) }
        }
        if !isWatched, !leaving.contains(name) { note.frame = nil }
        return note.art
    }

    public func holds(_ name: String) -> Bool {
        if hostHandles(name) { return true }
        if notes[name] == nil, !isWatched(name), lookup(name) != nil || icon(name) != nil { return true }
        return themeArt(name) != nil
    }

    public func awaits(_ name: String) -> Bool { notes[name]?.isAwaited == true }

    func beginFrame() {
        let current = loom_image_session()
        if session != current {
            session = current
            (handles, symbols) = ([:], [:])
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
        if !names.isEmpty { loom_host_page_registered_image_changed() }
        for name in names {
            guard mayShow(name) else { drop(name); continue }
            leaving.insert(name)
            if let note = notes[name], note.frame == nil { note.frame = frame }
        }
        letGoUnlessDrawn()
    }

    func letGoUnlessDrawn() {
        guard !isDrawn() else { return }
        leaving.forEach(drop)
    }

    private func mayShow(_ name: String) -> Bool {
        guard let note = notes[name] else { return false }
        if case .bitmap? = note.art, isLed() { return note.frame == nil || isPainting || Images.request != 0 || note.isShown }
        return note.frame == nil || isPainting || note.frame == frame || note.isShown
    }

    private func drop(_ name: String) {
        leaving.remove(name)
        if notes.removeValue(forKey: name)?.asked == true { asking(name, false) }
    }

    func takesInk(_ name: String) -> Bool {
        !hostHandles(name) && notes[name]?.takesInk == true
    }

    func wear(icons: LoomIconCatalog?, pictures: ((String) -> ThemePicture?)?, named: ((String) -> NamedPicture?)? = nil) {
        for (name, note) in notes where note.asked { asking(name, false) }
        loom_host_page_registered_image_changed()
        (iconSet, themed, self.named, notes, leaving) = (icons, pictures, named, [:], [])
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
        guard let (file, entry) = icon(name) else { return nil }
        guard file.pathExtension.lowercased() == "svg" else { return .bitmap(open(file), scale: 2) }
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

    var hostUsesDeclaredNames = false
    public var host: ((String, CGSize) -> HostPicture?)? { didSet { hostUsesDeclaredNames = false; loom_host_page_registered_image_changed() } }
    private(set) var hostMode = "fill"
    var asksHost: (String) -> Bool = { _ in false }
    private var asked: (name: String, handles: Bool, frame: Int)?
    var sameContent: (_ one: String, _ other: String) -> Bool? = { _, _ in nil }
    var hostLoads: (_ name: String, _ size: CGSize, _ mode: String) -> HostPicture? = { _, _, _ in nil }
    var isWatched: (String) -> Bool = { _ in false }
    var isDrawn: () -> Bool = { true }
    var isLed: () -> Bool = { false }
    var asking: (_ name: String, _ isAsking: Bool) -> Void = { _, _ in }
    var hostSize: ((String) -> CGSize?)?

    func hostHandles(_ name: String) -> Bool {
        if !isPainting || asked?.frame != frame || asked?.name != name { asked = (name, asksHost(name), frame) }
        return asked?.handles == true
    }

    func hosted(_ name: String, _ size: CGSize, mode: String) -> HostPicture? {
        hostMode = mode.isEmpty ? "fill" : mode
        defer { hostMode = "fill" }
        return host?(name, size)
    }

    func pageImage(_ name: String, mode: String, size: CGSize, scale: Double, current: Ink, painter: Painter? = nil, flights: Flights? = nil, media: Bool = false) -> LoomPageImage {
        if name == "\u{1f}wallpaper" {
            if let painter { return painter.themeWallpaperPicture().map { HostPicture(id: $0, hosted: false) } ?? LoomPageImage() }
            if let note = notes[name] { return note.picture.map { HostPicture(id: $0.id, hosted: false) } ?? LoomPageImage() }
            guard case let .pattern(image, _, _, _, _)? = inkPalette?.wallpaper().mode else { return LoomPageImage() }
            let note = Note()
            note.picture = OwnedDerivedImage(image.packedPixels, width: UInt32(image.width))
            notes[name] = note
            return note.picture.map { HostPicture(id: $0.id, hosted: false) } ?? LoomPageImage()
        }
        let mask = mode == "\u{1f}mask"
        if !mask, let picture = painter?.swipes.picture(named: name).map({ HostPicture(id: $0) }) ?? flights?.picture(named: name) { return picture }
        if !mask, let image = hosted(name, size, mode: mode) {
            return hostUsesDeclaredNames && image.id != 0 ? loom_page_registered(image) : image
        }
        if !mask, let source = painter.map({ $0.mediaPlayers.source(name) }) ?? LoomMediaSource(name) {
            if source.isData, source.kind == "lottie" {
                return loom_page_registered(registeredPicture(source).map { HostPicture(id: $0.image.id) } ?? loom_page_image_miss(source.payload == nil ? LoomPicturePending : LoomPictureFailed))
            }
            if let id = picture(name) ?? picture(source.identity) { return HostPicture(id: id, hosted: false) }
        }
        if media, let id = picture(name) { return HostPicture(id: id, hosted: false) }
        switch media ? nil : (mask ? maskArt(name) : art(name)) {
        case let .bitmap(id, scale)?:
            guard probe(id).state != 0 else { return loom_page_image_miss(LoomPicturePending) }
            let image = HostPicture(id: id, scale: scale, hosted: false, template: takesInk(name))
            return isWatched(name) ? image : loom_page_registered(image)
        case let .vector(vector, icon)?:
            guard let palette = painter?.palette ?? inkPalette else { return loom_page_image_miss(LoomPictureFailed) }
            let bytes = vector.encoded(), plate = icon.base
            let request = LoomVectorRequest(width: size.width, height: size.height, scale: scale, zoom: icon.zoom ?? 1,
                                            side: plate?.side ?? 0, inset: plate?.inset ?? 0,
                                            tint: icon.tint.map { UInt64(palette.ink($0, "text").packed) } ?? .max,
                                            current: current.packed, color: plate.flatMap { palette.ink($0.color)?.packed } ?? 0,
                                            corner: plate?.shape == "circle" ? 2 : plate?.shape == "round" ? 1 : 0,
                                            flip: icon.flip == true, mirror: icon.mirror == true)
            return loom_page_vector(bytes, bytes.count, request, takesInk(name))
        case nil:
            var image = LoomPageImage()
            if mask || (!media && awaits(name)) {
                return loom_page_image_miss(awaits(name) && mode != "\u{1f}effect" ? LoomPicturePending : LoomPictureAbsent)
            }
            switch painter?.stand(name) ?? .empty {
            case .empty:
                guard !media, hostHandles(name) else { return loom_page_image_miss(LoomPictureAbsent) }
                guard var waiting = hostLoads(name, size, mode) else { return loom_page_registered(loom_page_image_miss(LoomPictureFailed)) }
                if waiting.id != 0 { waiting.miss = UInt8(LoomPictureReserved.rawValue) }
                return loom_page_registered(waiting)
            case .track: image.fallback_tint = painter?.placeholderTrack.packed ?? 0
            case let .person(start, end): (image.fallback_tint, image.fallback_end) = (start.packed, end.packed)
            }
            (image.width, image.height, image.has_tint) = (size.width, size.height, true)
            return !media && hostUsesDeclaredNames && hostHandles(name) ? loom_page_registered(image) : image
        }
    }

    func picture(_ name: String) -> UInt32? { lookup(name).map(open) }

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
