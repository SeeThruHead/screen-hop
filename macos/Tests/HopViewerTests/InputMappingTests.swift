import AppKit
import HopViewer
import HopWire
import Testing

let fiveK = FrameSize(width: 5120, height: 2880)

@Suite struct ViewerInput {
  @Test func aFiveKFrameFillsAFiveKRetinaWindowOneToOne() {
    let bounds = CGSize(width: 2560, height: 1440)
    #expect(InputMapping.contentRect(frame: fiveK, in: bounds) == CGRect(x: 0, y: 0, width: 2560, height: 1440))
    let topLeft = InputMapping.pixel(at: CGPoint(x: 0.1, y: 1439.9), bounds: bounds, frame: fiveK)
    #expect(topLeft?.x == 0 && topLeft?.y == 0)
    let middle = InputMapping.pixel(at: CGPoint(x: 1280, y: 720), bounds: bounds, frame: fiveK)
    #expect(middle?.x == 2560 && middle?.y == 1440)
  }

  @Test func aWiderWindowLetterboxesAndIgnoresTheBars() {
    let bounds = CGSize(width: 3440, height: 1440)
    let content = InputMapping.contentRect(frame: fiveK, in: bounds)
    #expect(content.minX == 440 && content.width == 2560)
    #expect(InputMapping.pixel(at: CGPoint(x: 100, y: 700), bounds: bounds, frame: fiveK) == nil)
  }

  @Test func scrollingTowardTheEndIsPositiveAndANotchIsFortyPixels() {
    #expect(InputMapping.scroll(deltaX: 0, deltaY: -1, precise: false, pixelsPerPoint: 2) == .scroll(dx: 0, dy: 40))
    #expect(InputMapping.scroll(deltaX: 3, deltaY: 5, precise: true, pixelsPerPoint: 2) == .scroll(dx: -6, dy: -10))
    #expect(InputMapping.scroll(deltaX: 0, deltaY: 0, precise: true, pixelsPerPoint: 2) == nil)
  }

  @Test func theBackShortcutIsCaughtAndNothingElseIs() {
    #expect(InputMapping.isBack(key: InputMapping.backKey, flags: [.control, .option, .command]))
    #expect(InputMapping.isBack(key: InputMapping.backKey, flags: [.control, .option, .command, .shift]))
    #expect(!InputMapping.isBack(key: InputMapping.backKey, flags: [.control, .command]))
    #expect(!InputMapping.isBack(key: MacKeyCode(rawValue: 0x00), flags: [.control, .option, .command]))
  }

  @Test func keysBecomeHIDUsagesWithModifierBits() {
    #expect(InputMapping.key(MacKeyCode(rawValue: 0x00), down: true, flags: [.command, .shift])
      == .key(HIDUsage(rawValue: 0x04), down: true, modifiers: [.command, .shift]))
    #expect(InputMapping.modifierKey(ModifierKeyEvent(key: MacKeyCode(rawValue: 0x37), flags: [.command]))
      == .key(.leftSuper, down: true, modifiers: .command))
    #expect(InputMapping.modifierKey(ModifierKeyEvent(key: MacKeyCode(rawValue: 0x37), flags: []))
      == .key(.leftSuper, down: false, modifiers: []))
  }

  @Test func heldKeysAndButtonsAreReleasedOnFocusLoss() {
    let held = Held()
      .after(.key(.leftShift, down: true, modifiers: .shift))
      .after(.button(.left, down: true))
      .after(.key(HIDUsage(rawValue: 0x04), down: true, modifiers: .shift))
      .after(.key(HIDUsage(rawValue: 0x04), down: false, modifiers: .shift))
    #expect(held.releases == [.button(.left, down: false), .key(.leftShift, down: false, modifiers: [])])
  }

  @Test func buttonsAreNumberedAsTheDesignSays() {
    #expect([0, 1, 2, 3, 4].map(InputMapping.button(number:)) == [.left, .right, .middle, .back, .forward])
  }
}
