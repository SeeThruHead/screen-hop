import Foundation

public enum StreamPhase: Equatable, Sendable {
  case stopped
  case starting
  case running
  case stopping
}

public enum StreamEffect: Equatable, Sendable {
  case start
  case stop
}

public enum StreamEvent: Equatable, Sendable {
  case framesWanted(Bool)
  case started
  case stopped
  case failed
}

public struct StreamSwitch: Equatable, Sendable {
  public let framesWanted: Bool
  public let phase: StreamPhase

  public init(framesWanted: Bool, phase: StreamPhase) {
    self.framesWanted = framesWanted
    self.phase = phase
  }

  public static let idle = StreamSwitch(framesWanted: false, phase: .stopped)

  public func step(_ event: StreamEvent) -> (StreamSwitch, StreamEffect?) {
    applied(event).settled()
  }

  private func applied(_ event: StreamEvent) -> StreamSwitch {
    switch event {
    case .framesWanted(let wanted): StreamSwitch(framesWanted: wanted, phase: phase)
    case .started: StreamSwitch(framesWanted: framesWanted, phase: .running)
    case .stopped: StreamSwitch(framesWanted: framesWanted, phase: .stopped)
    case .failed: StreamSwitch(framesWanted: false, phase: .stopped)
    }
  }

  private func settled() -> (StreamSwitch, StreamEffect?) {
    switch (phase, framesWanted) {
    case (.stopped, true): (StreamSwitch(framesWanted: true, phase: .starting), .start)
    case (.running, false): (StreamSwitch(framesWanted: false, phase: .stopping), .stop)
    default: (self, nil)
    }
  }
}
