import Foundation
import LoomCore

extension LoomInputEvent {
    var shortcutName: String? { LoomKeyNames.shortcut(keyCode, characters: charactersIgnoringModifiers, modifiers: eventModifiers) }
}

extension LoomPlatformView {
    @_disfavoredOverload public static func keyModifiers(_ flags: LoomModifierFlags) -> Value { flags.names }
}
