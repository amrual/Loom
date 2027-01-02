import CLoomBridge
import LoomBridge

public struct ModelPreviewLimits: Equatable {
    public static let pluginExtensions: Set<String> = ["usdz", "obj", "glb", "gltf"]

    public var maxFileSize: Int64
    public var maxMeshes: Int
    public var maxMaterials: Int
    public var maxTextures: Int
    public var maxVertices: Int
    public var maxTriangles: Int
    public var maxTextureDimension: Int
    public var maxTextureBytes: Int
    public var maxPayloadBytes: Int
    public var maxJoints: Int
    public var maxAnimationClips: Int
    public var maxKeyframesPerTrack: Int
    public var maxTotalKeyframes: Int
    public var maxEventsPerClip: Int
    public var maxNameBytes: Int
    public var maxAnimationDuration: Float

    public static let standard = ModelPreviewLimits(0)
    public static let plugin = ModelPreviewLimits(1)
    public static let untrusted = ModelPreviewLimits(2)

    private init(_ preset: UInt64) {
        guard let values = try? loom_model_summary([], 0, [preset], 1).numbers(), values.count == 16 else {
            fatalError("Invalid model preview limits")
        }
        maxFileSize = Int64(values[0])
        maxMeshes = Int(values[1])
        maxMaterials = Int(values[2])
        maxTextures = Int(values[3])
        maxVertices = Int(values[4])
        maxTriangles = Int(values[5])
        maxTextureDimension = Int(values[6])
        maxTextureBytes = Int(values[7])
        maxPayloadBytes = Int(values[8])
        maxJoints = Int(values[9])
        maxAnimationClips = Int(values[10])
        maxKeyframesPerTrack = Int(values[11])
        maxTotalKeyframes = Int(values[12])
        maxEventsPerClip = Int(values[13])
        maxNameBytes = Int(values[14])
        maxAnimationDuration = Float(bitPattern: values[15])
    }

    package var words: [UInt64] {
        [UInt64(clamping: maxFileSize), UInt64(clamping: maxMeshes), UInt64(clamping: maxMaterials),
         UInt64(clamping: maxTextures), UInt64(clamping: maxVertices), UInt64(clamping: maxTriangles),
         UInt64(clamping: maxTextureDimension), UInt64(clamping: maxTextureBytes), UInt64(clamping: maxPayloadBytes),
         UInt64(clamping: maxJoints), UInt64(clamping: maxAnimationClips), UInt64(clamping: maxKeyframesPerTrack),
         UInt64(clamping: maxTotalKeyframes), UInt64(clamping: maxEventsPerClip), UInt64(clamping: maxNameBytes),
         UInt64(maxAnimationDuration.bitPattern)]
    }
}
