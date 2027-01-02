import AVFoundation
import CLoomBridge
import LoomUI

extension LoomMacPageView: LoomAudioHost {}

final class SoundCard {
    static var shared: SoundCard? = SoundCard()
    static let mix = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: 48_000, channels: 2, interleaved: true)!

    let queue = DispatchQueue(label: "org.telegram.loom.audio", qos: .userInitiated)
    private var places = SoundRoom.places
    private(set) var output: AUAudioUnit?
    private var room: SoundRoom?
    private var next: DispatchWorkItem?

    func wake() { queue.async(execute: turn) }

    private func turn() {
        next?.cancel()
        let count = loom_mixer_sources(&places, places.count)
        guard count > 0 else {
            output?.stopHardware()
            room?.engine.pause()
            return
        }
        if output == nil { output = try? Self.open() }
        if output?.isRunning == false { try? output?.startHardware() }
        if #available(macOS 10.15, *), count > 1 {
            room = room ?? SoundRoom()
            room?.place(places.prefix((count - 1) * 3))
        } else {
            room?.engine.pause()
        }
        let work = DispatchWorkItem(block: turn)
        next = work
        queue.asyncAfter(deadline: .now() + (count > 1 ? 1.0 / 60 : 0.25), execute: work)
    }

    private static func open() throws -> AUAudioUnit {
        let unit = try AUAudioUnit(componentDescription: AudioComponentDescription(
            componentType: kAudioUnitType_Output, componentSubType: kAudioUnitSubType_DefaultOutput,
            componentManufacturer: kAudioUnitManufacturer_Apple, componentFlags: 0, componentFlagsMask: 0))
        try unit.inputBusses[0].setFormat(mix)
        unit.maximumFramesToRender = 4096
        unit.outputProvider = { _, _, frames, _, list in
            guard let samples = list.pointee.mBuffers.mData else { return kAudioUnitErr_InvalidParameter }
            _ = loom_mixer_render(0, samples, Int(frames) * 2)
            return noErr
        }
        try unit.allocateRenderResources()
        return unit
    }
}

final class SoundRoom {
    static let size = 32
    static let mono = AVAudioFormat(standardFormatWithSampleRate: 48_000, channels: 1)!
    static let stereo = AVAudioFormat(standardFormatWithSampleRate: 48_000, channels: 2)!
    static var places: [Float] {
        guard #available(macOS 10.15, *) else { return [] }
        return [Float](repeating: 0, count: size * 3)
    }

    let engine = AVAudioEngine()
    private let node = AVAudioEnvironmentNode()
    private var voices: [AVAudio3DMixing] = []

    @available(macOS 10.15, *)
    func place(_ places: ArraySlice<Float>) {
        while voices.count * 3 < places.count { addVoice() }
        for (voice, at) in zip(voices, stride(from: places.startIndex, to: places.endIndex, by: 3)) {
            voice.position = AVAudio3DPoint(x: places[at], y: places[at + 1], z: places[at + 2])
        }
        if !engine.isRunning { try? engine.start() }
    }

    @available(macOS 10.15, *)
    private func addVoice() {
        if voices.isEmpty {
            engine.attach(node)
            engine.connect(node, to: engine.mainMixerNode, format: Self.stereo)
        }
        let source = voices.count + 1
        let voice = AVAudioSourceNode(format: Self.mono) { isSilent, _, frames, list in
            guard let samples = list.pointee.mBuffers.mData else { return kAudioUnitErr_InvalidParameter }
            isSilent.pointee = ObjCBool(!loom_mixer_render(source, samples, Int(frames)))
            return noErr
        }
        voice.renderingAlgorithm = .HRTFHQ
        engine.attach(voice)
        engine.connect(voice, to: node, fromBus: 0, toBus: Self.size - source, format: Self.mono)
        voices.append(voice)
    }
}
