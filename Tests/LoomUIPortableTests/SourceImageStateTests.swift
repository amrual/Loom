import Foundation
import LoomCore
@testable import LoomUI
import XCTest

final class SourceImageStateTests: XCTestCase {
    private typealias State = LoomSourceImageState<Picture>

    private func key(_ name: String = "photo", _ side: CGFloat = 40, scale: CGFloat = 2, blur: CGFloat = 0, tint: UInt64? = nil, gray: Bool = false, greyTint: Bool = false) -> LoomSourceImageKey {
        LoomSourceImageKey(name: name, width: side, height: side, scale: scale, options: LoomImageOptions(blur: blur), tint: tint, gray: gray, greyTint: greyTint)
    }

    private func start(_ state: inout State, _ next: LoomSourceImageKey, hasPicture: Bool = true, sameContent: Bool = false, crossfade: Double? = nil) -> State.Change {
        let change = state.change(to: next, hasPicture: hasPicture, sameContent: sameContent, crossfade: crossfade)
        state.start(change)
        return change
    }

    private func shown(_ key: LoomSourceImageKey, crossfade: Double? = nil) -> State {
        var state = State()
        _ = start(&state, key, hasPicture: false, crossfade: crossfade)
        XCTAssertEqual(state.arrive(Picture(), animated: false, holdsFirst: false), .shown(fade: nil))
        return state
    }

    func testTheFirstPictureComesWithoutAFade() {
        var state = State()
        let change = start(&state, key(), hasPicture: false, crossfade: 0.4)
        XCTAssertTrue(change.clearsWhilePending)
        XCTAssertEqual(state.key, key())
        XCTAssertEqual(state.swapFade, 0)
        XCTAssertEqual(state.arrive(Picture(), animated: false, holdsFirst: false), .shown(fade: nil))
    }

    func testAnAnimatedDeliveryFadesAndAMissingOneClears() {
        var state = shown(key())
        XCTAssertEqual(state.arrive(Picture(), animated: true, holdsFirst: false), .shown(fade: 0.2))
        XCTAssertEqual(state.arrive(nil, animated: true, holdsFirst: false), .cleared)
    }

    func testAnotherPictureFadesOverTheOldOneOnce() {
        var state = shown(key("one"))
        let change = start(&state, key("two"), crossfade: 0.4)
        XCTAssertFalse(change.clearsWhilePending)
        XCTAssertEqual(state.swapFade, 0.4)
        XCTAssertEqual(state.arrive(nil, animated: false, holdsFirst: false), .cleared)
        XCTAssertEqual(state.swapFade, 0.4)
        XCTAssertEqual(state.arrive(Picture(), animated: true, holdsFirst: false), .shown(fade: 0.4))
        XCTAssertEqual(state.swapFade, 0)
        XCTAssertEqual(state.arrive(Picture(), animated: false, holdsFirst: false), .shown(fade: nil))
    }

    func testAFadeThatWaitsSurvivesANewSizeOfTheSameName() {
        var state = shown(key("one"))
        _ = start(&state, key("two"), crossfade: 0.4)
        XCTAssertFalse(start(&state, key("two", 60), sameContent: true, crossfade: 0.7).clearsWhilePending)
        XCTAssertEqual(state.swapFade, 0.4)
        _ = start(&state, key("three", 60), sameContent: true, crossfade: 0.7)
        XCTAssertEqual(state.swapFade, 0.7)
    }

    func testTheSameContentUnderAnotherNameStaysWithoutAFade() {
        var state = shown(key("one"))
        let change = start(&state, key("alias"), sameContent: true, crossfade: 0.4)
        XCTAssertEqual(state.swapFade, 0)
        XCTAssertFalse(change.clearsWhilePending)
    }

    func testNothingFadesWithoutAPictureOrTheModifier() {
        var state = shown(key("one"))
        XCTAssertTrue(start(&state, key("two")).clearsWhilePending)
        _ = start(&state, key("three"), hasPicture: false, crossfade: 0.4)
        XCTAssertEqual(state.swapFade, 0)
    }

    func testAnotherScaleKeepsThePictureUntilARealOneArrives() {
        var state = shown(key("one"))
        _ = start(&state, key("two"), crossfade: 0.4)
        _ = start(&state, key("two", scale: 1), sameContent: true, crossfade: 0.4)
        XCTAssertEqual(state.swapFade, 0)
        XCTAssertNil(state.accept(hasImage: false, animated: true))
        XCTAssertEqual(state.accept(hasImage: true, animated: true), false)
        XCTAssertEqual(state.accept(hasImage: true, animated: true), true)
        XCTAssertEqual(state.accept(hasImage: false, animated: false), false)
    }

    func testANewBlurAcceptsAnEmptyDeliveryWhenScaleChanges() {
        var state = shown(key())
        _ = start(&state, key(scale: 1, blur: 8), sameContent: true)
        XCTAssertEqual(state.accept(hasImage: false, animated: true), true)
    }

    func testTheFirstPictureOfANameIsHeldThroughNewSizes() {
        var state = shown(key())
        let later = Picture()
        XCTAssertEqual(state.arrive(Picture(), animated: true, holdsFirst: true), .held)
        XCTAssertEqual(state.arrive(later, animated: true, holdsFirst: true), .held)
        _ = start(&state, key("photo", 60), sameContent: true)
        XCTAssertNil(state.letGo())
        XCTAssertEqual(state.arrive(later, animated: true, holdsFirst: true), .held)
        XCTAssertTrue(state.letGo()?.image === later)
        XCTAssertNil(state.letGo())
        XCTAssertEqual(state.arrive(nil, animated: false, holdsFirst: true), .held)
        let missing = state.letGo()
        XCTAssertNotNil(missing)
        XCTAssertNil(missing?.image)
    }

    func testANewNameTintShadeOrBlurIsNotHeld() {
        for next in [key("other"), key(tint: 7), key(gray: true), key(greyTint: true), key(blur: 8)] {
            var state = shown(key())
            _ = start(&state, next, sameContent: true)
            XCTAssertEqual(state.arrive(Picture(), animated: false, holdsFirst: true), .shown(fade: nil), "\(next)")
            XCTAssertEqual(state.arrive(Picture(), animated: false, holdsFirst: true), .held, "\(next)")
        }
    }
}
