import CoreGraphics
import HopHost
import HopWire
import Testing

let fiveK = DisplayGeometry(frameWidth: 5120, frameHeight: 2880, bounds: CGRect(x: 1000, y: 0, width: 2560, height: 1440))

func run(_ kinds: [InputKind], from state: InjectionState = InjectionState(), at nowMicros: UInt64 = 0) -> (InjectionState, [Synthetic]) {
  kinds.reduce((state, [Synthetic]())) { sofar, kind in
    let (next, events) = Injection.apply(kind, to: sofar.0, geometry: fiveK, nowMicros: nowMicros)
    return (next, sofar.1 + events)
  }
}

@Suite struct InjectionRules {
  @Test func noInjectorExistsWithoutAccessibilityOrInboundInput() {
    #expect(Injector.make(geometry: fiveK, accessibilityTrusted: false, inputAgreedInbound: true) == nil)
    #expect(Injector.make(geometry: fiveK, accessibilityTrusted: true, inputAgreedInbound: false) == nil)
    #expect(Injector.make(geometry: fiveK, accessibilityTrusted: false, inputAgreedInbound: false) == nil)
    #expect(Injector.make(geometry: fiveK, accessibilityTrusted: true, inputAgreedInbound: true) != nil)
  }

  @Test func framePixelsMapOntoTheDisplayInPointsAndClamp() {
    #expect(fiveK.point(x: 0, y: 0) == CGPoint(x: 1000, y: 0))
    #expect(fiveK.point(x: 2560, y: 1440) == CGPoint(x: 2280, y: 720))
    #expect(fiveK.point(x: 99999, y: -5) == CGPoint(x: 1000 + 5119.0 / 2, y: 0))
  }

  @Test func movingWithAButtonHeldDrags() {
    let (_, events) = run([.move(x: 10, y: 10), .button(.left, down: true), .move(x: 20, y: 20), .button(.left, down: false)])
    #expect(events == [
      .pointer(.moved, .left, at: CGPoint(x: 1005, y: 5), clicks: 0),
      .pointer(.down, .left, at: CGPoint(x: 1005, y: 5), clicks: 1),
      .pointer(.dragged, .left, at: CGPoint(x: 1010, y: 10), clicks: 1),
      .pointer(.up, .left, at: CGPoint(x: 1010, y: 10), clicks: 1),
    ])
  }

  @Test func aQuickSecondClickInPlaceIsADoubleClick() {
    let (afterFirst, _) = run([.button(.left, down: true), .button(.left, down: false)], at: 0)
    let (_, events) = run([.button(.left, down: true)], from: afterFirst, at: 200_000)
    #expect(events == [.pointer(.down, .left, at: .zero, clicks: 2)])
    let (_, late) = run([.button(.left, down: true)], from: afterFirst, at: 900_000)
    #expect(late == [.pointer(.down, .left, at: .zero, clicks: 1)])
  }

  @Test func scrollTowardTheEndOfTheDocumentIsANegativeWheel() {
    let (_, events) = run([.scroll(dx: 40, dy: 120)])
    #expect(events == [.scroll(wheelY: -120, wheelX: -40, at: .zero)])
  }

  @Test func keysCarryTheirModifiersAndModifierKeysOnlyChangeFlags() {
    let (state, events) = run([
      .key(.leftSuper, down: true, modifiers: .command),
      .key(HIDUsage(rawValue: 0x06), down: true, modifiers: .command),
    ])
    #expect(events == [
      .key(MacKeyCode(rawValue: 0x37), down: true, modifiers: .command, flagsOnly: true),
      .key(MacKeyCode(rawValue: 0x08), down: true, modifiers: .command, flagsOnly: false),
    ])
    let (released, ups) = Injection.releaseAll(state)
    #expect(released.keys.isEmpty)
    #expect(ups.count == 2)
  }
}

@Suite struct Markers {
  @Test func aMarkerIsEchoedOnlyByAFrameCapturedAfterItsInjection() {
    let ledger = MarkerLedger()
      .injected(Marker(rawValue: 1), atMicros: 100)
      .injected(Marker(rawValue: 2), atMicros: 300)
    let early = ledger.framed(capturedAtMicros: 50)
    #expect(early.echoing == nil)
    let middle = early.framed(capturedAtMicros: 200)
    #expect(middle.echoing == Marker(rawValue: 1))
    let late = middle.framed(capturedAtMicros: 400)
    #expect(late.echoing == Marker(rawValue: 2))
    #expect(late.framed(capturedAtMicros: 500).echoing == Marker(rawValue: 2))
  }

  @Test func theMailboxKeepsOnlyTheNewest() {
    let (first, startFirst) = Mailbox<Int>().offered(1)
    let (second, startSecond) = first.offered(2)
    #expect(startFirst && !startSecond)
    let (drained, item) = second.taken()
    #expect(item == 2)
    let (idle, nothing) = drained.taken()
    #expect(nothing == nil && !idle.sending)
  }
}
