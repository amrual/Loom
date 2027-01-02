import CLoomHost
import Foundation
import HostInput
@_exported import enum HostInput.HostDesktopEntries
import PlatformLinux
import PlatformServices
import PlatformWindows

public final class LinuxPlatform: HostServices {
    public static var filmEncoders: PlatformMovieEncoders?
    public let base: PlatformServicing
    private let fprintVerification: FprintUserVerification?
    private let host: HostApplication
    private let linux: LinuxApplication
    public let filePanels: PlatformFilePanels
    public let notifications: PlatformNotifications
    public let workspace: PlatformWorkspace
    public let screens: PlatformScreens
    public let filePreviews: PlatformFilePreviews?
    public let input: PlatformInput
    public let mediaControls: PlatformMediaControls
    public let screenSharing: PlatformScreenSharing?
    private let fallbackSearchIndex: PlatformSearchIndex
    private let searchLock = NSLock()
    private var search: HostSearchBus?
    public var searchIndex: PlatformSearchIndex { searchLock.withLock { search ?? fallbackSearchIndex } }
    public let location: PlatformLocation
    public let network: PlatformNetwork
    public let systemProxy: PlatformSystemProxy = HostProxy.system
    public var application: PlatformApplication { linux }
    public let capturePermissions: PlatformCapturePermissions
    private let devices: PlatformCaptureDevices
    private let camera: (String, @escaping (PlatformCameraEvent) -> Void) -> PlatformObservation?
    public var captureDevices: PlatformCaptureDevices { devices }
    public let accessibility: PlatformAccessibility
    public let sounds: PlatformSounds
    public let secrets: PlatformSecrets
    public let processUsage: PlatformProcessUsage = HostProcessUsage()
    public let memoryPressure: PlatformMemoryPressure = HostMemoryPressure()
    public let power: PlatformPower = HostPowerBus.shared
    public let pasteboard: PlatformPasteboard
    public let cursor: PlatformCursor
    private let web: HostWebViews?
    public var webViews: PlatformWebViews? { web.flatMap { $0.isAvailable ? $0 : nil } ?? base.webViews }
    public var userVerification: PlatformUserVerification { fprintVerification ?? base.userVerification }
    public let fonts: PlatformFonts = LinuxFonts()
    public var biometricsAvailable: Bool { fprintVerification?.biometry.isAvailable ?? base.biometricsAvailable }

    init(portal: HostPortalBus?, notifications: PlatformNotifications?, monitors: PlatformScreens?, idle: @escaping () -> TimeInterval, media: PlatformMediaControls? = nil, statusItem: (() -> PlatformStatusItem)? = nil, sounds: HostSounds? = nil, secrets: SecretServiceBus? = nil, keyboard: (() -> (all: [String], selected: String?)?)? = nil, previewer: LinuxPreviewerBus? = nil, pasteboard: PlatformPasteboard? = nil, workspaceHost: PlatformWorkspace? = nil, control: HostWindowControl = HostWindowControl(), fprint: FprintBus? = nil, session: HostSession? = nil, web: HostWebViews? = nil, shortcuts: DesktopShortcutMonitor? = nil, accessibility: HostAccessibility? = nil, screenCast: PortalScreenCastBus? = nil, appearance: HostAppearance? = nil, environment: [String: String] = ProcessInfo.processInfo.environment, devices: PlatformCaptureDevices = HostCaptureDevices(), camera: ((String, @escaping (PlatformCameraEvent) -> Void) -> PlatformObservation?)? = nil, permissions: PlatformCapturePermissions? = nil, address: @escaping () -> Data? = HostAddress.current, awake: PortalInhibitBus = HostDisplayAwake()) {
        base = Platform.current
        self.web = web
        fprintVerification = fprint.map { FprintUserVerification(bus: $0, deliver: HostMainQueue.async) }
        cursor = HostCursor(over: base.cursor)
        self.pasteboard = pasteboard ?? base.pasteboard
        workspace = workspaceHost
            ?? portal.map { [base] _ in
                HostWorkspace(
                    base: PortalWorkspace(bus: HostFileBus.shared, base: base.workspace, deliver: HostMainQueue.async),
                    sessionEvents: session,
                    deliver: HostMainQueue.async
                )
            }
            ?? base.workspace
        filePreviews = previewer.map { [workspace] in LinuxFilePreviews(bus: $0, workspace: workspace, deliver: HostMainQueue.async) } ?? base.filePreviews
        filePanels = portal.map { HostFilePanels.make(bus: $0) } ?? base.filePanels
        location = portal.map { HostLocation(bus: $0) } ?? base.location
        network = portal.map { HostNetwork(bus: $0, address: address) } ?? base.network
        capturePermissions = permissions
            ?? portal.map { HostCapturePermissions(bus: $0) }
            ?? base.capturePermissions
        self.devices = devices
        self.camera = camera ?? { device, receive in CameraFrames.observe(receive) { loom_camera_start($0, device, CameraFrames.frame, CameraFrames.finish) } }
        self.notifications = notifications ?? base.notifications
        screens = monitors ?? base.screens
        input = HostInput(base: base.input, idle: idle, languages: keyboard ?? { nil }, shortcuts: shortcuts)
        mediaControls = media ?? base.mediaControls
        screenSharing = base.screenSharing ?? HostScreenShare(environment: environment, portal: screenCast, makeSurface: { LinuxPlatform.makeSharePreview() })
        fallbackSearchIndex = (base as? LinuxPlatform)?.fallbackSearchIndex ?? base.searchIndex
        self.accessibility = accessibility ?? base.accessibility
        self.sounds = sounds.map { LinuxFeedback(cursorHost: $0, soundHost: $0) } ?? base.sounds
        self.secrets = secrets.map { SecretServiceSecrets(bus: $0) } ?? base.secrets
        host = HostApplication(base: base.application, status: statusItem, appearance: appearance, control: control)
        linux = LinuxApplication(host: host, displayAwake: portal.map { _ in PortalDisplayAwake(bus: awake) })
    }

    public static var makeSharePreview: () -> PlatformShareSurface? = { nil }

    public static func run(_ loop: @escaping () -> Bool) -> Bool {
        guard let platform = Platform.current as? LinuxPlatform else { return loop() }
        defer {
            if platform.mediaControls is HostMediaControls { HostMediaControls.shutdown() }
            if let notifications = platform.notifications as? HostNotifications { notifications.shutdown() }
        }
        return platform.host.run(platform.linux, loop)
    }

    public func makeCameraSession(uniqueID: String) -> PlatformCameraSession? {
        PlatformCameraStream(permissions: capturePermissions) { [camera] in camera(uniqueID, $0) }
    }

    private var openFilm: PlatformMovieOpener? {
        Self.filmEncoders.map { encoders in { PortableMovieWriter($0, $1, encoders) } }
    }

    public func makeStoryCamera() -> PlatformStoryCamera? { storyCamera() }

    public func cameraVideoRecorder(queue: DispatchQueue) -> PlatformCameraVideoRecorder? {
        openFilm.map { PortableCameraRecorder(queue: queue, makeWriter: $0) } ?? base.cameraVideoRecorder(queue: queue)
    }

    public var videoMessageMovies: PlatformVideoMessageMovies? {
        guard let editing = base.mediaEditing, let openFilm else { return base.videoMessageMovies }
        return roundMessages(makeWriter: openFilm) { HostFilmJoin.start(editing, $0, range: $1, to: $2, completion: $3) }
    }

    public static func copyThroughPasteboard() -> ((String) -> Bool)? {
        let board = Platform.current.pasteboard
        guard board is HostPasteboard else { return nil }
        return { board.copy($0) }
    }

    static func isWaylandSession(_ environment: [String: String]) -> Bool {
        environment["XDG_SESSION_TYPE"] == "wayland" || environment["WAYLAND_DISPLAY"]?.isEmpty == false
    }

    static func systemIdleTime(environment: [String: String] = ProcessInfo.processInfo.environment) -> () -> TimeInterval {
        let wayland = isWaylandSession(environment)
        return { loom_idle_time(wayland) }
    }

    static func globalShortcuts(environment: [String: String] = ProcessInfo.processInfo.environment) -> DesktopShortcutMonitor? {
        guard !isWaylandSession(environment), environment["DISPLAY"]?.isEmpty == false else { return nil }
        return HostShortcuts()
    }

    private func reconfigureSearch(_ endpoint: (busName: String, objectPath: String)?) -> Bool {
        var previous: HostSearchBus?
        let changed = searchLock.withLock {
            guard endpoint != nil || search != nil else { return false }
            previous = search
            search = HostSearchBus.install(endpoint)
            return true
        }
        withExtendedLifetime(previous) {}
        return changed
    }

    static func capturePermissions(portal: HostPortalBus?, base: PlatformCapturePermissions) -> PlatformCapturePermissions {
        HostCapturePermissions(bus: portal, base: base)
    }

    @discardableResult public static func install(app: String? = nil, icon: String? = nil, searchProvider: (busName: String, objectPath: String)? = nil) -> Bool {
        if let picture = icon.flatMap({ HostFiles.picture(at: $0, pixels: 256) }) {
            HostWindowIcon.fallback = HostProgramIcon(picture.image)
            HostWindowIcon.show(nil)
        }
        if let platform = Platform.current as? LinuxPlatform, platform.reconfigureSearch(searchProvider) { return true }
        let portal = HostPortalBus.connect()
        let notifications = HostNotifications.connect()
        let monitors = HostDisplays.connect()
        let media = HostMediaControls.connect(deliver: HostMainQueue.async)
        let status = HostStatusItem.connect(deliver: HostMainQueue.async)
        let secrets = HostSecretBus.connect()
        let keyboard = HostKeyboard.connect()
        let previewer = HostPreviewer.connect()
        let pasteboard = HostPasteboard.connect(schedule: HostMainQueue.async)
        let fprint = HostFprintBus.connect()
        let id = HostFiles.text(loom_host_identify())
        let platform = LinuxPlatform(portal: portal, notifications: notifications, monitors: monitors, idle: systemIdleTime(), media: media, statusItem: status, sounds: HostSounds(), secrets: secrets, keyboard: keyboard, previewer: previewer, pasteboard: pasteboard, fprint: fprint, session: .shared, web: HostWebViews.installed(app: app, before: id), shortcuts: globalShortcuts(),
                                     accessibility: .shared, screenCast: portal, appearance: .shared,
                                     permissions: capturePermissions(portal: portal, base: Platform.current.capturePermissions))
        platform.search = HostSearchBus.install(searchProvider)
        Platform.install(platform)
        return portal != nil || notifications != nil || monitors != nil || media != nil || status != nil || secrets != nil || keyboard != nil || previewer != nil || pasteboard != nil || fprint != nil
    }
}

private final class HostProgramIcon: PlatformApplicationIcon {
    private let image: PlatformImage
    var size: CGSize { CGSize(width: image.width, height: image.height) }

    init(_ image: PlatformImage) { self.image = image }

    func bitmap(pixelSize: CGSize) -> PlatformImage? {
        pixelSize == size ? image : image.resized(width: Int(pixelSize.width), height: Int(pixelSize.height))
    }
}
