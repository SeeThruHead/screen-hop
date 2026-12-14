import AppKit
import HopWire

public enum ViewerGesture: Sendable {
  case input(InputKind)
  case back
}

public final class ViewerView: NSView {
  private let renderer: TileRenderer
  private let frameSize: () -> FrameSize
  private let gesture: (ViewerGesture) -> Void

  public init(renderer: TileRenderer, frameSize: @escaping () -> FrameSize, gesture: @escaping (ViewerGesture) -> Void) {
    self.renderer = renderer
    self.frameSize = frameSize
    self.gesture = gesture
    super.init(frame: .zero)
    wantsLayer = true
    layerContentsRedrawPolicy = .never
  }

  required init?(coder: NSCoder) { nil }

  public override func makeBackingLayer() -> CALayer { renderer.layer }
  public override var acceptsFirstResponder: Bool { true }
  public override var isFlipped: Bool { false }
  public override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

  public override func viewDidChangeBackingProperties() {
    super.viewDidChangeBackingProperties()
    renderer.layer.contentsScale = window?.backingScaleFactor ?? 2
  }

  public override func updateTrackingAreas() {
    super.updateTrackingAreas()
    trackingAreas.forEach(removeTrackingArea)
    addTrackingArea(NSTrackingArea(rect: bounds, options: [.mouseMoved, .activeInKeyWindow, .inVisibleRect], owner: self))
  }

  public override func mouseMoved(with event: NSEvent) { pointer(event) }
  public override func mouseDragged(with event: NSEvent) { pointer(event) }
  public override func rightMouseDragged(with event: NSEvent) { pointer(event) }
  public override func otherMouseDragged(with event: NSEvent) { pointer(event) }
  public override func mouseDown(with event: NSEvent) { press(event, down: true) }
  public override func mouseUp(with event: NSEvent) { press(event, down: false) }
  public override func rightMouseDown(with event: NSEvent) { press(event, down: true) }
  public override func rightMouseUp(with event: NSEvent) { press(event, down: false) }
  public override func otherMouseDown(with event: NSEvent) { press(event, down: true) }
  public override func otherMouseUp(with event: NSEvent) { press(event, down: false) }

  public override func scrollWheel(with event: NSEvent) {
    let kind = InputMapping.scroll(
      deltaX: event.scrollingDeltaX, deltaY: event.scrollingDeltaY, precise: event.hasPreciseScrollingDeltas,
      pixelsPerPoint: Double(window?.backingScaleFactor ?? 2))
    kind.map { gesture(.input($0)) }
  }

  public override func keyDown(with event: NSEvent) { key(event, down: true) }
  public override func keyUp(with event: NSEvent) { key(event, down: false) }

  public override func flagsChanged(with event: NSEvent) {
    InputMapping.modifierKey(ModifierKeyEvent(key: MacKeyCode(rawValue: event.keyCode), flags: event.modifierFlags))
      .map { gesture(.input($0)) }
  }

  public override func performKeyEquivalent(with event: NSEvent) -> Bool {
    guard event.type == .keyDown else { return false }
    key(event, down: true)
    return true
  }

  private func pointer(_ event: NSEvent) {
    let location = convert(event.locationInWindow, from: nil)
    InputMapping.pixel(at: location, bounds: bounds.size, frame: frameSize())
      .map { gesture(.input(.move(x: $0.x, y: $0.y))) }
  }

  private func press(_ event: NSEvent, down: Bool) {
    pointer(event)
    gesture(.input(.button(InputMapping.button(number: event.buttonNumber), down: down)))
  }

  private func key(_ event: NSEvent, down: Bool) {
    let code = MacKeyCode(rawValue: event.keyCode)
    if InputMapping.isBack(key: code, flags: event.modifierFlags) {
      if down { gesture(.back) }
      return
    }
    InputMapping.key(code, down: down, flags: event.modifierFlags).map { gesture(.input($0)) }
  }
}
