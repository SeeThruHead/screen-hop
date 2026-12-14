import AppKit
import HopWire

public struct FrameSize: Equatable, Sendable {
  public let width: Int
  public let height: Int

  public init(width: Int, height: Int) {
    self.width = width
    self.height = height
  }

  public static let none = FrameSize(width: 0, height: 0)
}

public struct ModifierKeyEvent: Equatable, Sendable {
  public let key: MacKeyCode
  public let flags: NSEvent.ModifierFlags

  public init(key: MacKeyCode, flags: NSEvent.ModifierFlags) {
    self.key = key
    self.flags = flags
  }
}

public enum InputMapping {
  public static let backKey = MacKeyCode(rawValue: 0x0B)
  public static let backModifiers: NSEvent.ModifierFlags = [.control, .option, .command]
  public static let pixelsPerWheelNotch = 40.0

  public static func contentRect(frame: FrameSize, in bounds: CGSize) -> CGRect {
    guard frame.width > 0, frame.height > 0, bounds.width > 0, bounds.height > 0 else { return .zero }
    let scale = min(bounds.width / Double(frame.width), bounds.height / Double(frame.height))
    let size = CGSize(width: Double(frame.width) * scale, height: Double(frame.height) * scale)
    return CGRect(x: (bounds.width - size.width) / 2, y: (bounds.height - size.height) / 2, width: size.width, height: size.height)
  }

  public static func pixel(at location: CGPoint, bounds: CGSize, frame: FrameSize) -> (x: Int32, y: Int32)? {
    let content = contentRect(frame: frame, in: bounds)
    guard content.width > 0, content.contains(location) else { return nil }
    let x = (location.x - content.minX) / content.width * Double(frame.width)
    let y = (content.maxY - location.y) / content.height * Double(frame.height)
    return (Int32(min(max(x, 0), Double(frame.width - 1))), Int32(min(max(y, 0), Double(frame.height - 1))))
  }

  public static func button(number: Int) -> MouseButton {
    switch number {
    case 0: .left
    case 1: .right
    case 3: .back
    case 4: .forward
    default: .middle
    }
  }

  public static func scroll(deltaX: Double, deltaY: Double, precise: Bool, pixelsPerPoint: Double) -> InputKind? {
    let scale = precise ? pixelsPerPoint : pixelsPerWheelNotch
    let dx = Int32((-deltaX * scale).rounded())
    let dy = Int32((-deltaY * scale).rounded())
    guard dx != 0 || dy != 0 else { return nil }
    return .scroll(dx: dx, dy: dy)
  }

  public static func modifiers(_ flags: NSEvent.ModifierFlags) -> Modifiers {
    let pairs: [(NSEvent.ModifierFlags, Modifiers)] = [
      (.shift, .shift), (.control, .control), (.option, .alt), (.command, .command), (.capsLock, .capsLock),
    ]
    return pairs.filter { flags.contains($0.0) }.reduce(Modifiers()) { $0.union($1.1) }
  }

  public static func isBack(key: MacKeyCode, flags: NSEvent.ModifierFlags) -> Bool {
    key == backKey && flags.intersection(.deviceIndependentFlagsMask).isSuperset(of: backModifiers)
  }

  public static func key(_ key: MacKeyCode, down: Bool, flags: NSEvent.ModifierFlags) -> InputKind? {
    KeyMap.usage(for: key).map { .key($0, down: down, modifiers: modifiers(flags)) }
  }

  public static func modifierKey(_ event: ModifierKeyEvent) -> InputKind? {
    guard let usage = KeyMap.usage(for: event.key) else { return nil }
    let down = modifierClass(of: usage).map { event.flags.contains($0) } ?? false
    return .key(usage, down: down, modifiers: modifiers(event.flags))
  }

  static func modifierClass(of usage: HIDUsage) -> NSEvent.ModifierFlags? {
    switch usage {
    case .leftShift, .rightShift: .shift
    case .leftControl, .rightControl: .control
    case .leftAlt, .rightAlt: .option
    case .leftSuper, .rightSuper: .command
    case .capsLock: .capsLock
    default: nil
    }
  }
}

public struct Held: Equatable, Sendable {
  public let keys: Set<HIDUsage>
  public let buttons: Set<MouseButton>

  public init(keys: Set<HIDUsage> = [], buttons: Set<MouseButton> = []) {
    self.keys = keys
    self.buttons = buttons
  }

  public func after(_ kind: InputKind) -> Held {
    switch kind {
    case .key(let usage, true, _): Held(keys: keys.union([usage]), buttons: buttons)
    case .key(let usage, false, _): Held(keys: keys.subtracting([usage]), buttons: buttons)
    case .button(let button, true): Held(keys: keys, buttons: buttons.union([button]))
    case .button(let button, false): Held(keys: keys, buttons: buttons.subtracting([button]))
    default: self
    }
  }

  public var releases: [InputKind] {
    buttons.sorted { $0.rawValue < $1.rawValue }.map { InputKind.button($0, down: false) }
      + keys.sorted { $0.rawValue < $1.rawValue }.map { InputKind.key($0, down: false, modifiers: []) }
  }
}
