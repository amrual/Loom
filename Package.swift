// swift-tools-version:5.9
import PackageDescription
import Foundation

let benchSettings: [SwiftSetting] = ProcessInfo.processInfo.environment["LOOM_BENCH"] == "1" ? [.define("LOOM_BENCH"), .define("LOOM_TEST_CLOCK")] : []
let rendererSettings: [SwiftSetting] = ProcessInfo.processInfo.environment["LOOM_HOST_CAPTURE"] == "0" ? [] : [.define("LOOM_CAPTURE")]
let onAndroid = ProcessInfo.processInfo.environment["LOOM_ANDROID_HOST"] != nil
let hosts: TargetDependencyCondition? = .when(platforms: [.macOS, .linux, .windows, .android])
#if os(macOS)
let portableOnly = ProcessInfo.processInfo.environment["LOOM_PORTABLE"] == "1"
#else
let portableOnly = true
#endif
let programRust = Context.packageDirectory + "/../../rust/app"
let rustLibrary = Context.environment["LOOM_RUST_LIBRARY"] ?? (FileManager.default.fileExists(atPath: programRust + "/Cargo.toml") ? programRust + "/build" : Context.packageDirectory + "/rust/target/release")
let rustLink: [LinkerSetting] = [.unsafeFlags(["-L", rustLibrary]), .linkedLibrary("loom_bridge")] + ["ntdll", "userenv", "ws2_32", "dbghelp"].map { .linkedLibrary($0, .when(platforms: [.windows])) } + ["CoreFoundation", "CoreText"].map { .linkedFramework($0, .when(platforms: [.macOS])) }
let programLink: [LinkerSetting] = portableOnly ? [] : rustLink + [.unsafeFlags(["-Xlinker", "-rpath", "-Xlinker", rustLibrary], .when(configuration: .debug))]
let rendererDependencies: [Target.Dependency] = ["LoomApp", "CLoomBridge", "LoomBridge", "CLoomHost", "LoomCore", "LoomCompiler", "LoomGeometry", .target(name: "LoomCoreAnimation", condition: hosts), .target(name: "LoomNavigation", condition: hosts), .target(name: "LoomUI", condition: hosts), .target(name: "Loom3D", condition: hosts)]
let macDisplaySettings: [CSetting] = [.define("DEBUG", .when(configuration: .debug))]
let package = Package(
    name: "Loom",
    platforms: [.macOS(.v10_13), .iOS(.v15)],
    products: [
        .library(name: "LoomApp", targets: ["LoomApp"]),
        .library(name: "LoomCore", targets: ["LoomCore"]),
        .library(name: "LoomCoreShared", targets: ["LoomCore"]),
        .library(name: "LoomCompiler", targets: ["LoomCompiler"]),
        .library(name: "LoomGlassHosting", targets: ["LoomGlassHosting"]),
        .library(name: "CLoomHost", targets: ["CLoomHost"]),
        .library(name: "LoomUI", targets: ["LoomUI"]),
        .library(name: "LoomUIShared", targets: ["LoomUI"]),
        .library(name: "LoomNavigation", targets: ["LoomNavigation"]),
        .library(name: "LoomCoreAnimation", targets: ["LoomCoreAnimation"]),
        .library(name: "LoomCoreAnimationCA", targets: ["LoomCoreAnimationCA"]),
        .library(name: "LoomGeometry", type: .static, targets: ["LoomGeometry"]),
    ] + [
        "LoomTools", "Loom2D", "LoomModelPayload", "LoomWireBytes",
        "LoomSpelling", "LoomAssetWire", "LoomAssetClient", "LoomAssetCore", "LoomCMSVerifierServer",
        "Loom3D", "LoomGLTF", "LoomAudio"
    ].map { Product.library(name: $0, targets: [$0]) } + [
    ]
)
package.targets = [
        .target(name: "LoomGeometry", dependencies: ["CLoomBridge", "LoomBridge"]),
        .target(name: "LoomCoreAnimation", dependencies: ["LoomGeometry", "CLoomBridge", "LoomBridge"]),
        .target(name: "LoomCoreAnimationCA", dependencies: ["CLoomBridge", "LoomCoreAnimation", "LoomCore", "LoomGeometry"]),
        .target(name: "LoomApp", dependencies: ["CLoomBridge", "LoomGeometry", "LoomCore", "LoomBridge"]),
        .testTarget(name: "LoomAppTests", dependencies: ["LoomApp", "LoomCore", "LoomUI", "LoomCompiler"]),
        .target(name: "LoomCore", dependencies: ["CLoomBridge", "LoomBridge", "LoomCoreAnimation", "LoomGeometry"],
                swiftSettings: portableOnly ? [.define("LOOM_PORTABLE")] : []),
        .target(name: "LoomCompiler", dependencies: ["LoomGeometry", "LoomCore", "LoomBridge"],
                resources: [.copy("Docs")],
                swiftSettings: onAndroid ? [.define("LOOM_WITHOUT_METAL")] : []),
        .target(name: "LoomGlassHosting", dependencies: ["LoomGeometry"]),
        .target(name: "CLoomMacDisplay", dependencies: ["CLoomBridge"], cSettings: macDisplaySettings, linkerSettings: [.linkedFramework("AppKit"), .linkedFramework("QuartzCore"), .linkedFramework("CoreImage"), .linkedFramework("Metal"), .unsafeFlags(["_loom_ca_picture_fit", "_loom_ca_inside", "_loom_ca_viewport", "_loom_ca_present", "_loom_picture_read", "_loom_bridge_free", "_loom_ca_scene_asset"].flatMap { ["-Xlinker", "-U", "-Xlinker", $0] })]),
        .target(name: "LoomUI", dependencies: ["LoomApp", .target(name: "CLoomMacDisplay", condition: .when(platforms: [.macOS])), "LoomCoreAnimation", "LoomCoreAnimationCA", "LoomGlassHosting", "LoomCore", "LoomNavigation", "LoomGeometry", "LoomWireBytes", "CLoomBridge", "LoomBridge"],
                exclude: ["Renderer"], resources: [.process("Shaders")],
                swiftSettings: benchSettings),
        .target(name: "CLoomHost", path: "Devkit/desktop/Sources/CLoomHost"),
        .target(name: "LoomNavigation", dependencies: ["CLoomBridge", "LoomBridge", "LoomCoreAnimation", "LoomCoreAnimationCA", "LoomCore", "LoomGeometry"]),
        .target(name: "Loom2D", dependencies: ["LoomBridge", "LoomCore", "LoomUI"]),
        .target(name: "LoomWireBytes", dependencies: ["CLoomBridge", "LoomBridge"]),
        .target(name: "LoomSpelling", dependencies: ["CLoomBridge", "LoomBridge"]),
        .target(name: "CLoomBridge", path: "rust/bridge/include", sources: ["headers.c"], publicHeadersPath: "."),
        .plugin(name: "LoomRustLibrary", capability: .buildTool()),
        .target(name: "LoomBridge", dependencies: ["CLoomBridge"], linkerSettings: programLink, plugins: portableOnly ? [] : ["LoomRustLibrary"]),
        .target(name: "LoomAssetWire", dependencies: ["CLoomBridge", "LoomBridge", "LoomWireBytes"]),
        .target(name: "LoomAssetClient", dependencies: ["LoomAssetWire", "LoomCore"]),
        .target(name: "LoomAssetCore", dependencies: ["CLoomBridge", "LoomAssetWire", "LoomBridge"]),
        .target(name: "LoomCMSVerifierServer", dependencies: ["CLoomBridge", "LoomAssetWire", "LoomBridge"]),
        .target(name: "LoomModelPayload", dependencies: ["CLoomBridge", "LoomBridge"]),
        .target(name: "Loom3D", dependencies: ["CLoomBridge", "LoomBridge", "LoomWireBytes", "LoomCore", "LoomUI", "LoomModelPayload"]),
        .target(name: "LoomGLTF", dependencies: ["CLoomBridge", "LoomBridge", "LoomModelPayload"]),
        .target(name: "LoomAudio", dependencies: ["CLoomBridge", "LoomCore", "LoomUI"], linkerSettings: [.linkedFramework("AVFoundation")]),
        .target(name: "LoomTools", dependencies: ["LoomApp", "CLoomBridge", "LoomBridge", "LoomCore", "LoomCompiler", "LoomUI", "LoomAssetClient", "LoomAssetWire"], swiftSettings: benchSettings),
        .testTarget(name: "Loom2DTests", dependencies: ["CLoomBridge", "LoomBridge", "Loom2D", "LoomCore", "LoomCompiler", "LoomUI", "LoomTools"]),
        .testTarget(name: "Loom3DTests", dependencies: ["LoomApp", "Loom3D", "LoomCore", "LoomCompiler", "LoomUI"]),
        .testTarget(name: "Loom3DPortableTests", dependencies: ["Loom3D", "LoomCore", "LoomCompiler", "LoomModelPayload"]),
        .testTarget(name: "LoomBridgeTests", dependencies: ["CLoomBridge", "LoomBridge", "LoomSpelling"]),
        .testTarget(name: "LoomGLTFTests", dependencies: ["LoomGLTF", "LoomModelPayload", "Loom3D"]),
        .testTarget(name: "LoomAudioTests", dependencies: ["CLoomBridge", "LoomApp", "LoomAudio", "LoomCore", "LoomCompiler", "LoomUI"]),
        .testTarget(name: "LoomAssetTests", dependencies: ["LoomAssetCore", "LoomAssetClient", "LoomAssetWire", "LoomCMSVerifierServer", "LoomWireBytes"]),
        .testTarget(name: "LoomGameTests", dependencies: ["LoomWireBytes"]),
        .testTarget(name: "LoomTests", dependencies: ["LoomApp", "LoomBridge", "LoomCoreAnimation", "LoomCore", "LoomCompiler", "LoomGeometry", "LoomTools"]),
        .testTarget(name: "LoomNavigationTests", dependencies: ["LoomNavigation", "LoomGeometry"]),
        .testTarget(name: "LoomToolsPortableTests", dependencies: ["LoomTools", "LoomCore", "LoomCompiler", "LoomUI", "LoomNavigation"]),
        .testTarget(name: "LoomUIPortableTests", dependencies: ["LoomApp", "CLoomBridge", "LoomUI", "LoomCore", "LoomCompiler", "LoomNavigation", "LoomTools"]),
        .testTarget(name: "LoomUITests", dependencies: ["LoomApp", "LoomCoreAnimation", "LoomCoreAnimationCA", "LoomCore", "LoomCompiler", "LoomUI", "LoomNavigation", "LoomTools", "CLoomBridge"],
                    exclude: [
                        "AccessibilityGroupRefreshTests.swift", "AnimateNextFlushTests.swift", "AnimatedScrollUpdateTests.swift", "AppKitTrackpadPipelineTests.swift",
                        "ChatBubbleSliceMaskTests.swift", "ChatHistoryArrivalSlideTests.swift", "ChatSelectionRenderTests.swift", "CoreTextBackendTests.swift",
                        "FlightTests.swift", "HostTextActionTests.swift", "HostTextRichTests.swift", "HostTextTests.swift",
                        "HostedPlaybackTests.swift", "HostedRowMotionTests.swift", "InlineEmojiTests.swift", "InteractionTests.swift",
                        "InterfaceScaleTests.swift", "KeyRoutingTests.swift", "LayerScrollTests.swift", "LazyRowResourceTests.swift", "ListMoveAnimationTests.swift",
                        "ListStabilityDebugTests.swift", "ListStabilityFuzzTests.swift", "ListStabilityHarness.swift", "ListStabilityRegressionTests.swift",
                        "LiveResizeTests.swift", "NativeFollowTests.swift", "NativeScrollFollowTests.swift", "NavigationResumeTests.swift", "OffMainLayoutTests.swift",
                        "PagerTests.swift", "PassThroughTests.swift", "RendererTests.swift", "RestingRowsTests.swift", "RippleTests.swift",
                        "RustFirstBounceTests.swift", "RustPageChangeTests.swift", "SceneProjectionTests.swift", "ScrollPathTests.swift", "ScrollTargetsTests.swift",
                        "SearchTests.swift", "ShapingBatchTests.swift", "SharedTextBoxTests.swift", "SharedTypesetterTests.swift",
                        "SpoilerTests.swift", "SurfaceTests.swift", "ToggleLensTests.swift", "TokenFieldTests.swift", "WindowTransitionTests.swift"
                    ]),
]

if portableOnly {
    #if os(Linux) || os(Windows)
    let platformTargets: Set<String> = ["LoomAssetWire", "LoomAssetCore", "LoomAssetClient"]
    #else
    let platformTargets = Set(["LoomAssetWire", "LoomAssetCore", "LoomAssetClient"])
    #endif
    let portableTargets = platformTargets.union(["LoomApp", "LoomAppTests", "LoomGeometry", "LoomCoreAnimation", "LoomGameTests", "LoomWireBytes", "LoomSpelling", "CLoomBridge", "LoomRustLibrary", "LoomBridge", "LoomBridgeTests", "LoomModelPayload", "LoomGLTF", "LoomGLTFTests", "LoomCore", "LoomCompiler"])
    package.targets = package.targets.filter { portableTargets.contains($0.name) || $0.name == "LoomUIPortableTests" || $0.name == "LoomToolsPortableTests" || $0.name == "LoomNavigationTests" || $0.name == "Loom3DPortableTests" }
    for target in package.targets where ["LoomAppTests", "LoomNavigationTests", "LoomUIPortableTests", "LoomToolsPortableTests"].contains(target.name) {
        target.swiftSettings = [.define("LOOM_PORTABLE")]
    }
    package.targets.append(.target(name: "LoomUI", dependencies: ["LoomApp", "CLoomBridge", "LoomBridge", "LoomCore", "LoomCoreAnimation", "LoomGeometry", "LoomNavigation", "LoomSpelling", "LoomWireBytes"], path: "Sources/LoomUI/Portable", swiftSettings: [.define("LOOM_PORTABLE")]))
    package.targets.append(.target(name: "LoomTools", dependencies: ["LoomApp", "CLoomBridge", "LoomBridge", "LoomCore", "LoomCompiler", "LoomUI"], path: "Sources/LoomTools/Portable", swiftSettings: rendererSettings + [.define("LOOM_PORTABLE")]))
    package.targets.append(.target(name: "LoomAudio", dependencies: ["CLoomBridge", "LoomCore", "LoomUI"], path: "Sources/LoomAudio/Portable", swiftSettings: [.define("LOOM_PORTABLE")]))
    package.targets.append(.testTarget(name: "LoomTests", dependencies: ["LoomApp", "LoomBridge", "LoomCoreAnimation", "LoomCore", "LoomCompiler", "LoomGeometry"],
                                       exclude: ["CommandCheckModuleTests.swift", "CommandModuleFolderTests.swift", "CommandShotAllTests.swift", "EmbeddedDocPagesTests.swift", "FixtureLibraryIsolationTests.swift", "LoomMockupsCompileTests.swift", "MockupImageAdmissionTests.swift", "TextMeasureDocumentTests.swift"]))
    package.products = package.products.filter { portableTargets.contains($0.name) || ["LoomAudio", "LoomCoreShared", "LoomTools", "LoomUI", "LoomUIShared", "Loom3D"].contains($0.name) }
    package.targets.append(.target(name: "Loom3D", dependencies: ["CLoomBridge", "LoomBridge", "LoomWireBytes", "LoomCore", "LoomUI", "LoomModelPayload"], path: "Sources/Loom3D/Portable", swiftSettings: [.define("LOOM_PORTABLE")]))
    package.targets.append(.target(name: "LoomNavigation", dependencies: ["CLoomBridge", "LoomBridge", "LoomCoreAnimation", "LoomCore", "LoomGeometry"], path: "Sources/LoomNavigation/Portable", swiftSettings: [.define("LOOM_PORTABLE")]))
    package.products.append(.library(name: "LoomNavigation", targets: ["LoomNavigation"]))
    package.targets.append(.target(name: "CLoomHost", path: "Devkit/desktop/Sources/CLoomHost"))
    package.targets.append(.target(name: "LoomRenderer", dependencies: rendererDependencies + [.target(name: "LoomAudio", condition: hosts), .target(name: "LoomSpelling", condition: hosts)], path: "Sources/LoomUI/Renderer", swiftSettings: rendererSettings + [.define("LOOM_PORTABLE", .when(platforms: [.macOS, .linux, .windows, .android]))]))
    package.products += [.library(name: "CLoomHost", targets: ["CLoomHost"]), .library(name: "LoomRenderer", targets: ["LoomRenderer"])]
    package.targets.append(.target(name: "LoomToolsGallery", dependencies: ["LoomApp", "LoomAssetClient", "LoomAssetWire", "LoomCore", "LoomTools", "LoomUI"], path: "Sources/LoomTools/Gallery", sources: ["LoomDemoCatalog.swift"], swiftSettings: [.define("LOOM_PORTABLE")]))
    package.products.append(.library(name: "LoomToolsGallery", targets: ["LoomToolsGallery"]))
    package.targets.append(.testTarget(name: "LoomDemoCatalogTests", dependencies: ["LoomToolsGallery", "LoomUI"], path: "Tests/LoomUITests", sources: ["LoomDemoCatalogTests.swift"], swiftSettings: [.define("LOOM_PORTABLE")]))
    #if os(Linux) || os(Windows)
    package.targets.append(.target(name: "LoomCMSVerifierServer", dependencies: ["CLoomBridge", "LoomAssetWire", "LoomBridge"]))
    package.products.append(.library(name: "LoomCMSVerifierServer", targets: ["LoomCMSVerifierServer"]))
    package.targets.append(.testTarget(name: "LoomAssetTests", dependencies: ["LoomAssetCore", "LoomAssetClient", "LoomAssetWire", "LoomCMSVerifierServer", "LoomWireBytes"],
                                       exclude: ["CMSSignerRecordTests.swift", "CMSDecoderComparisonTests.swift"]))
    #endif
}
if Context.environment["LOOM_OPTIMIZED_DEBUG"] == "1" {
    for target in package.targets where target.type == .regular && target.name != "CLoomHost" {
        target.swiftSettings = (target.swiftSettings ?? []) + [.unsafeFlags(["-O", "-whole-module-optimization", "-num-threads", "8"], .when(configuration: .debug))]
    }
}
if portableOnly {
    for target in package.targets where target.type == .test || target.type == .executable {
        target.linkerSettings = (target.linkerSettings ?? []) + rustLink
        if !onAndroid { target.plugins = (target.plugins ?? []) + ["LoomRustLibrary"] }
    }
}
