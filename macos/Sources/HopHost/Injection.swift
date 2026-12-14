import ApplicationServices
import CoreGraphics
import Foundation
import HopWire

public struct DisplayGeometry: Equatable, Sendable {
  public let frameWidth: Int
  public let frameHeight: Int
  public let bounds: CGRect

  public init(frameWidth: Int, frameHeight: Int, bounds: CGRect) {
    self.frameWidth = frameWidth
    self.frameHeight = frameHeight
    self.bounds = bounds
  }

  public func point(x: Int32, y: Int32) -> CGPoint {
    let column = min(max(Double(x), 0), Double(max(frameWidth - 1, 0)))
    let row = min(max(Double(y), 0), Double(max(frameHeight - 1, 0)))
    return CGPoint(
      x: bounds.minX + column * bounds.width / Double(max(frameWidth, 1)),
      y: bounds.minY + row * bounds.height / Double(max(frameHeight, 1)))
  }
}

public enum PointerAction: Equatable, Sendable {
  case moved
  case dragged
  case down
  case up
}

public enum Synthetic: Equatable, Sendable {
  case pointer(PointerAction, MouseButton, at: CGPoint, clicks: Int)
  case scroll(wheelY: Int32, wheelX: Int32, at: CGPoint)
  case key(MacKeyCode, down: Bool, modifiers: Modifiers, flagsOnly: Bool)
}

public struct InjectionState: Equatable, Sendable {
  public struct Click: Equatable, Sendable {
    public let button: MouseButton
    public let atMicros: UInt64
    public let point: CGPoint
    public let count: Int
  }

  public let pointer: CGPoint
  public let buttons: Set<MouseButton>
  public let keys: Set<HIDUsage>
  public let lastClick: Click?

  public init(pointer: CGPoint = .zero, buttons: Set<MouseButton> = [], keys: Set<HIDUsage> = [], lastClick: Click? = nil) {
    self.pointer = pointer
    self.buttons = buttons
    self.keys = keys
    self.lastClick = lastClick
  }
}

public enum Injection {
  public static let doubleClickMicros: UInt64 = 500_000
  public static let doubleClickSlop = 4.0

  public static func apply(
    _ kind: InputKind, to state: InjectionState, geometry: DisplayGeometry, nowMicros: UInt64
  ) -> (InjectionState, [Synthetic]) {
    switch kind {
    case .move(let x, let y):
      return moved(to: geometry.point(x: x, y: y), state: state)
    case .button(let button, true):
      let count = clickCount(button, state: state, nowMicros: nowMicros)
      let click = InjectionState.Click(button: button, atMicros: nowMicros, point: state.pointer, count: count)
      return (
        InjectionState(pointer: state.pointer, buttons: state.buttons.union([button]), keys: state.keys, lastClick: click),
        [.pointer(.down, button, at: state.pointer, clicks: count)]
      )
    case .button(let button, false):
      return (
        InjectionState(pointer: state.pointer, buttons: state.buttons.subtracting([button]), keys: state.keys, lastClick: state.lastClick),
        [.pointer(.up, button, at: state.pointer, clicks: state.lastClick?.count ?? 1)]
      )
    case .scroll(let dx, let dy):
      return (state, [.scroll(wheelY: -dy, wheelX: -dx, at: state.pointer)])
    case .key(let usage, let down, let modifiers):
      return key(usage, down: down, modifiers: modifiers, state: state)
    }
  }

  public static func releaseAll(_ state: InjectionState) -> (InjectionState, [Synthetic]) {
    let buttons = state.buttons.sorted { $0.rawValue < $1.rawValue }.map {
      Synthetic.pointer(.up, $0, at: state.pointer, clicks: 1)
    }
    let keys = state.keys.sorted { $0.rawValue < $1.rawValue }.compactMap { usage in
      KeyMap.macKey(for: usage).map { Synthetic.key($0, down: false, modifiers: [], flagsOnly: usage.isModifierKey) }
    }
    return (InjectionState(pointer: state.pointer), buttons + keys)
  }

  private static func moved(to point: CGPoint, state: InjectionState) -> (InjectionState, [Synthetic]) {
    let next = InjectionState(pointer: point, buttons: state.buttons, keys: state.keys, lastClick: state.lastClick)
    guard let held = state.buttons.min(by: { $0.rawValue < $1.rawValue }) else {
      return (next, [.pointer(.moved, .left, at: point, clicks: 0)])
    }
    return (next, [.pointer(.dragged, held, at: point, clicks: state.lastClick?.count ?? 1)])
  }

  private static func clickCount(_ button: MouseButton, state: InjectionState, nowMicros: UInt64) -> Int {
    guard let last = state.lastClick, last.button == button else { return 1 }
    guard nowMicros >= last.atMicros, nowMicros - last.atMicros <= doubleClickMicros else { return 1 }
    guard abs(last.point.x - state.pointer.x) <= doubleClickSlop else { return 1 }
    guard abs(last.point.y - state.pointer.y) <= doubleClickSlop else { return 1 }
    return last.count + 1
  }

  private static func key(
    _ usage: HIDUsage, down: Bool, modifiers: Modifiers, state: InjectionState
  ) -> (InjectionState, [Synthetic]) {
    let keys = down ? state.keys.union([usage]) : state.keys.subtracting([usage])
    let next = InjectionState(pointer: state.pointer, buttons: state.buttons, keys: keys, lastClick: state.lastClick)
    guard let code = KeyMap.macKey(for: usage) else { return (next, []) }
    return (next, [.key(code, down: down, modifiers: modifiers.intersection(.known), flagsOnly: usage.isModifierKey)])
  }
}

public final class Injector: @unchecked Sendable {
  private let geometry: DisplayGeometry
  private let state = Guarded(InjectionState())

  init(geometry: DisplayGeometry) {
    self.geometry = geometry
  }

  public static func make(geometry: DisplayGeometry, accessibilityTrusted: Bool, inputAgreedInbound: Bool) -> Injector? {
    guard accessibilityTrusted, inputAgreedInbound else { return nil }
    return Injector(geometry: geometry)
  }

  public static var accessibilityTrusted: Bool { AXIsProcessTrusted() }

  public func inject(_ kind: InputKind) {
    let events = state.update { Injection.apply(kind, to: $0, geometry: geometry, nowMicros: HostClock.nowMicros()) }
    events.forEach(EventPoster.post)
  }

  public func releaseAll() {
    state.update(Injection.releaseAll).forEach(EventPoster.post)
  }
}

enum EventPoster {
  static func post(_ synthetic: Synthetic) {
    event(for: synthetic)?.post(tap: .cghidEventTap)
  }

  static func event(for synthetic: Synthetic) -> CGEvent? {
    switch synthetic {
    case .pointer(let action, let button, let point, let clicks):
      let event = CGEvent(
        mouseEventSource: nil, mouseType: type(action, button), mouseCursorPosition: point,
        mouseButton: cgButton(button))
      event?.setIntegerValueField(.mouseEventButtonNumber, value: Int64(button.rawValue) - 1)
      event?.setIntegerValueField(.mouseEventClickState, value: Int64(clicks))
      return event
    case .scroll(let wheelY, let wheelX, let point):
      let event = CGEvent(
        scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 2, wheel1: wheelY, wheel2: wheelX, wheel3: 0)
      event?.location = point
      return event
    case .key(let code, let down, let modifiers, let flagsOnly):
      let event = CGEvent(keyboardEventSource: nil, virtualKey: code.rawValue, keyDown: down)
      event?.flags = flags(modifiers)
      if flagsOnly { event?.type = .flagsChanged }
      return event
    }
  }

  static func flags(_ modifiers: Modifiers) -> CGEventFlags {
    let pairs: [(Modifiers, CGEventFlags)] = [
      (.shift, .maskShift), (.control, .maskControl), (.alt, .maskAlternate), (.command, .maskCommand),
      (.capsLock, .maskAlphaShift),
    ]
    return pairs.filter { modifiers.contains($0.0) }.reduce(CGEventFlags()) { $0.union($1.1) }
  }

  static func cgButton(_ button: MouseButton) -> CGMouseButton {
    switch button {
    case .left: .left
    case .right: .right
    default: .center
    }
  }

  static func type(_ action: PointerAction, _ button: MouseButton) -> CGEventType {
    switch (action, cgButton(button)) {
    case (.moved, _): .mouseMoved
    case (.down, .left): .leftMouseDown
    case (.down, .right): .rightMouseDown
    case (.down, _): .otherMouseDown
    case (.up, .left): .leftMouseUp
    case (.up, .right): .rightMouseUp
    case (.up, _): .otherMouseUp
    case (.dragged, .left): .leftMouseDragged
    case (.dragged, .right): .rightMouseDragged
    case (.dragged, _): .otherMouseDragged
    }
  }
}
