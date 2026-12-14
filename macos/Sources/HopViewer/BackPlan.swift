import AppKit

public enum PreviousApp: Equatable, Sendable {
  case gone
  case active
  case inactive

  @MainActor
  static func of(_ app: NSRunningApplication?) -> PreviousApp {
    guard let app, !app.isTerminated else { return .gone }
    return app.isActive ? .active : .inactive
  }
}

public enum BackStep: Equatable, Sendable {
  case leaveViewer
  case activatePrevious
}

public enum BackPlan {
  public static func steps(previous: PreviousApp) -> [BackStep] {
    switch previous {
    case .gone, .active: [.leaveViewer]
    case .inactive: [.leaveViewer, .activatePrevious]
    }
  }
}
