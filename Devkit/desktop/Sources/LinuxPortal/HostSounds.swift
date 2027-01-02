import CLoomHost
import Foundation
import HostInput
import PlatformLinux
import PlatformServices

final class HostSounds: LinuxSoundHost {
    private let folders: String

    init(folders: [String] = HostFiles.dataFolders()) { self.folders = folders.joined(separator: "\n") }

    func isAudible(_ output: PlatformSoundOutput) -> Bool { loom_sound_audible() }
    func bell() { makeSound(named: "bell")?.play() }
    func playSystemSound(fileURL: URL) -> Bool { makeSound(fileURL: fileURL, byReference: true)?.play() ?? false }
    func makeSound(named name: String) -> LinuxSoundPlayback? { HostSound(HostFiles.answer(loom_sound_open(name, folders))) }
    func makeSound(fileURL: URL, byReference: Bool) -> LinuxSoundPlayback? { HostSound(Self.read(fileURL)) }
    func makeRepeatingSound(fileURL: URL, repeats: Int) -> LinuxSoundPlayback? { HostSound(Self.read(fileURL), repeats: Int32(clamping: repeats)) }
    func makeSound(data: Data) -> LinuxSoundPlayback? { HostSound([UInt8](data)) }

    private static func read(_ fileURL: URL) -> [UInt8] {
        guard let values = try? fileURL.resolvingSymlinksInPath().resourceValues(forKeys: [.isRegularFileKey, .fileSizeKey]), values.isRegularFile == true,
              let size = values.fileSize, size <= LinuxFeedback.defaultMaxSoundDataBytes, let data = try? Data(contentsOf: fileURL) else { return [] }
        return [UInt8](data)
    }
}

final class HostSound: LinuxSoundPlayback {
    private let file: [UInt8]
    private let repeats: Int32
    private let lock = NSLock()
    private var id: UInt32 = 0
    private var level: Float = 1
    var volume: Float {
        get { lock.withLock { level } }
        set {
            lock.withLock {
                level = newValue
                if id != 0 { loom_sound_volume(id, newValue) }
            }
        }
    }

    init?(_ file: [UInt8], repeats: Int32 = 0) {
        guard !file.isEmpty, file.count <= LinuxFeedback.defaultMaxSoundDataBytes else { return nil }
        (self.file, self.repeats) = (file, repeats)
    }

    func play() -> Bool {
        lock.withLock {
            if id != 0 { loom_sound_stop(id) }
            id = loom_start_sound(file, file.count, level, repeats)
            return id != 0
        }
    }

    @discardableResult
    func stop() -> Bool {
        lock.withLock {
            defer { id = 0 }
            if id != 0 { loom_sound_stop(id) }
            return id != 0
        }
    }
}
