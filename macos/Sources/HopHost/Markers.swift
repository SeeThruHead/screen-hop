import Foundation
import HopWire

public struct MarkerLedger: Equatable, Sendable {
  public struct Injected: Equatable, Sendable {
    public let marker: Marker
    public let atMicros: UInt64
  }

  public let waiting: [Injected]
  public let echoing: Marker?

  public init(waiting: [Injected] = [], echoing: Marker? = nil) {
    self.waiting = waiting
    self.echoing = echoing
  }

  public func injected(_ marker: Marker, atMicros: UInt64) -> MarkerLedger {
    MarkerLedger(waiting: waiting + [Injected(marker: marker, atMicros: atMicros)], echoing: echoing)
  }

  public func framed(capturedAtMicros: UInt64) -> MarkerLedger {
    let painted = waiting.filter { $0.atMicros <= capturedAtMicros }.map(\.marker)
    let newest = (painted + [echoing].compactMap { $0 }).max()
    return MarkerLedger(waiting: waiting.filter { $0.atMicros > capturedAtMicros }, echoing: newest)
  }
}
