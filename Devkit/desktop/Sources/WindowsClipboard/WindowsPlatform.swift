#if LOOM_PLATFORM_SERVICES
import CLoomHost
import Foundation
import HostInput
#if os(Windows)
import IsolatedProcess
import WinSDK
#endif
import PlatformServices
import PlatformWindows

public final class WindowsPlatform: HostServices {
    #if os(Windows)
    package static var makeSharePreview: () -> PlatformShareSurface? = { nil }
    #endif
    public let base: PlatformServicing
    private let helpers: PlatformServicing
    private let host: WindowsHostApplication?
    public let notifications: PlatformNotifications
    public let pasteboard: PlatformPasteboard
    public let screens: PlatformScreens
    public let workspace: PlatformWorkspace
    public let filePanels: PlatformFilePanels
    public let filePreviews: PlatformFilePreviews?
    public let mediaControls: PlatformMediaControls
    public let input: PlatformInput
    public let network: PlatformNetwork
    public let power: PlatformPower
    public let memoryPressure: PlatformMemoryPressure
    public let application: PlatformApplication
    public let sounds: PlatformSounds
    public let callSound: PlatformCallSound
    public let processUsage: PlatformProcessUsage
    public let accessibility: PlatformAccessibility
    public let secrets: PlatformSecrets
    public let cursor: PlatformCursor
    public let capturePermissions: PlatformCapturePermissions
    #if os(Windows)
    public let screenSharing: PlatformScreenSharing?
    public let captureProtection: PlatformCaptureProtection
    public let sharing: PlatformSharing
    public let audio: PlatformAudio
    public let speech: PlatformSpeech
    public let codeSigning: PlatformCodeSigning
    public let passkeys: PlatformPasskeys
    private let devices: PlatformCaptureDevices
    public var captureDevices: PlatformCaptureDevices { devices }

    public func makeCameraSession(uniqueID: String) -> PlatformCameraSession? {
        PlatformCameraStream(permissions: capturePermissions) { receive in
            CameraFrames.observe(receive) { loom_camera_start($0, uniqueID, CameraFrames.frame, CameraFrames.finish) }
        }
    }

    public func makeStoryCamera() -> PlatformStoryCamera? { storyCamera() }

    public func cameraVideoRecorder(queue: DispatchQueue) -> PlatformCameraVideoRecorder? {
        PortableCameraRecorder(queue: queue, makeWriter: HostMovieWriter.init)
    }

    public var videoMessageMovies: PlatformVideoMessageMovies? { roundMessages(makeWriter: HostMovieWriter.init, join: HostMovieJoin.start) }

    #endif
    public let location: PlatformLocation
    public let userVerification: PlatformUserVerification
    public let webViews: PlatformWebViews?
    #if os(Windows)
    public var systemProxy: PlatformSystemProxy { HostProxy.system }
    public var biometricsAvailable: Bool { userVerification.biometry.isAvailable }
    #else
    public var biometricsAvailable: Bool { base.biometricsAvailable }
    #endif

    init(_ pasteboard: PlatformPasteboard, notifications: PlatformNotifications? = nil, idle: (() -> TimeInterval)? = nil, tray: (() -> PlatformStatusItem?)? = nil, appearance: HostAppearance? = nil, window: HostWindowControl? = nil,
         secrets: PlatformSecrets? = nil, webViews: PlatformWebViews? = nil, keyboard: (() -> (all: [String], selected: String?)?)? = nil, shortcuts: DesktopShortcutMonitor? = nil, accessibility: HostAccessibility? = nil,
         program: String? = nil, devices: PlatformCaptureDevices? = nil, callSound: WindowsCallSoundHost? = nil, address: @escaping () -> Data? = { nil },
         base: PlatformServicing = Platform.current, isolatedHelpers: IsolatedBackend? = nil) {
        self.base = base
        helpers = isolatedHelpers.map { Platform.headless(isolatedHelpers: $0) } ?? base
        self.secrets = secrets ?? base.secrets
        self.webViews = webViews ?? base.webViews
        self.notifications = notifications ?? base.notifications
        input = idle.map { [base] in
            HostInput(base: base.input, idle: $0, languages: keyboard ?? { nil },
                      selectionDidChange: keyboard.map { _ in HostKeyboard.selectionDidChange }, shortcuts: shortcuts)
        } ?? base.input
        let appHost = tray == nil && appearance == nil && window == nil ? nil
            : WindowsHostApplication(base: base.application, makeStatusItem: tray, appearance: appearance, control: window ?? HostWindowControl())
        host = appHost
        application = appHost.map { WindowsApplication(host: $0, displayAwake: WindowsDisplayAwake { _ in HostAwake() }) } ?? base.application
        self.accessibility = accessibility ?? base.accessibility
        self.pasteboard = pasteboard
        #if os(Windows)
        self.devices = devices ?? HostCaptureDevices()
        let shell = WindowsWorkspace(shell: HostShell(), base: HostFileThumbnails(base: base.workspace, deliver: Self.onMain), deliver: Self.onMain)
        workspace = HostWorkspace(shell, program: program)
        screens = HostDisplays.connect() ?? base.screens
        screenSharing = HostScreenShare()
        captureProtection = WindowsCaptureProtection(build: ProcessInfo.processInfo.operatingSystemVersion.patchVersion) { loom_shield_window(UInt64($0), $1) }
        filePanels = HostFileDialogs(window: { [weak appHost] in appHost?.activeWindowHandle ?? 0 }, deliver: Self.onMain)
        filePreviews = HostFilePreviews(workspace: workspace, window: { [weak appHost] in appHost?.activeWindowHandle ?? 0 })
        sharing = DesktopSharing(transport: HostShare())
        mediaControls = HostMediaControls.connect(deliver: Self.onMain) ?? base.mediaControls
        network = HostNetwork(address: address)
        power = HostPowerBus.shared
        memoryPressure = HostMemory()
        capturePermissions = WindowsCapturePermissions(host: HostCapture(), deliver: Self.onMain)
        location = HostLocation()
        processUsage = HostProcessUsage()
        let feedback = WindowsFeedback(cursorHost: HostSounds(), soundHost: HostSounds())
        sounds = feedback
        audio = base.audio is UnavailableAudio ? WindowsAudio() : base.audio
        codeSigning = WindowsCodeSigning()
        speech = HostSpeech()
        self.callSound = WindowsCallSound(host: callSound, devices: self.devices)
        userVerification = WindowsUserVerification(host: HostHello(window: { [weak appHost] in appHost?.activeWindowHandle ?? 0 }), onMain: Self.onMain)
        passkeys = WindowsPasskeys(host: HostPasskeys(window: { [weak appHost] in appHost?.activeWindowHandle ?? 0 }), onMain: Self.onMain)
        cursor = HostCursor(over: feedback)
        #else
        workspace = base.workspace
        screens = base.screens
        filePanels = base.filePanels
        filePreviews = base.filePreviews
        mediaControls = base.mediaControls
        network = base.network
        power = base.power
        memoryPressure = base.memoryPressure
        capturePermissions = base.capturePermissions
        location = base.location
        sounds = base.sounds
        self.callSound = callSound.map { WindowsCallSound(host: $0, devices: devices) } ?? base.callSound
        userVerification = base.userVerification
        processUsage = base.processUsage
        cursor = HostCursor(over: base.cursor)
        #endif
    }

    public static func run(_ loop: @escaping () -> Bool) -> Bool {
        guard let platform = Platform.current as? WindowsPlatform, let application = platform.application as? WindowsApplication else { return loop() }
        return platform.host?.run(application, loop) ?? loop()
    }

    #if os(Windows)
    public static func drain() { loom_host_run_main_queue() }

    static func onMain(_ work: @escaping () -> Void) {
        DispatchQueue.main.async(execute: work)
        loom_host_signal()
    }

    static func repeating(every seconds: TimeInterval, _ read: @escaping () -> Void) -> PlatformObservation {
        PlatformBlockObservation.repeating(every: seconds) {
            read()
            loom_host_signal()
        }
    }
    #endif

    public func isolatedService(_ helper: IsolatedHelper) -> IsolatedService { helpers.isolatedService(helper) }

    #if os(Windows)
    static func place(_ name: String, of app: String) -> URL? {
        FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first?.appendingPathComponent(app).appendingPathComponent(name)
    }

    static func secrets(app: String, earlier: String? = nil) -> PlatformSecrets? {
        func secrets(_ app: String) -> PlatformSecrets? { place("Secrets", of: app).map { WindowsSecrets(folder: $0, protection: HostDataProtection()) } }
        guard let own = secrets(app) else { return nil }
        guard let earlier, earlier != app, let old = secrets(earlier), let taken = place("secrets-from-" + earlier, of: app) else { return own }
        return InheritedSecrets(own: own, earlier: old, taken: taken)
    }

    static func webViews(app: String) -> PlatformWebViews? {
        guard HostWebViews.isAvailable else { return nil }
        return place("Web", of: app).map { HostWebViews(folder: $0) }
    }

    public static var describeUnread: (Int32) -> String = { "\($0) unread" }

    public static func copy(_ text: String) -> Bool { !text.utf8.contains(0) && HostPasteboard.connect()?.copy(text) == true }

    public static func install(app: String = "org.telegram.loom.desktop", name: String = "LoomDesktop", program: String? = nil, earlier: String? = nil, icon: String? = nil,
                               devices: PlatformCaptureDevices? = nil, address: @escaping () -> Data? = HostAddress.current) {
        if let shaders = place("Shaders", of: app) { loom_host_keep_shaders(shaders.path) }
        let notifications = HostNotifications.connect(app: app, name: name, icon: icon)
        let platform = WindowsPlatform(HostPasteboard.connect() ?? Platform.current.pasteboard, notifications: notifications, idle: { loom_idle_time() }, tray: { HostStatusItem.connect(deliver: onMain)?() },
                                       appearance: .shared, window: HostWindowControl(), secrets: secrets(app: app, earlier: earlier), webViews: webViews(app: app),
                                       keyboard: HostKeyboard.connect(), shortcuts: HostShortcuts(), accessibility: .shared,
                                       program: program, devices: devices, address: address,
                                       base: (Platform.current as? WindowsPlatform)?.base ?? Platform.current, isolatedHelpers: ProcessIsolatedBackend(directory: IsolatedHelper.programs))
        Platform.install(platform)
    }
    #endif
}
#endif
