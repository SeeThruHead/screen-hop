import Foundation
import HopWire

enum Daemon: Equatable {
  case unknown
  case down(String)
  case up(DaemonStatus)
}

enum Hosting: Equatable {
  case off
  case starting
  case on(String)
  case failed(String)
}

enum NotificationPermission: Equatable {
  case unavailable
  case unknown
  case allowed
  case denied
}

enum AppAction {
  case daemon(Daemon)
  case hosting(Hosting)
  case viewing(String?)
  case notifications(NotificationPermission)
}

enum Command: Equatable {
  case show(String)
  case startHosting
  case stopHosting
  case allowNotifications
  case quit
}

enum MenuEntry: Equatable {
  case text(String)
  case action(String, Command)
  case separator
}

struct AppState: Equatable {
  let daemon: Daemon
  let hosting: Hosting
  let viewing: String?
  let notifications: NotificationPermission

  static let initial = AppState(daemon: .unknown, hosting: .off, viewing: nil, notifications: .unknown)

  func reduce(_ action: AppAction) -> AppState {
    switch action {
    case .daemon(let daemon): AppState(daemon: daemon, hosting: hosting, viewing: viewing, notifications: notifications)
    case .hosting(let hosting): AppState(daemon: daemon, hosting: hosting, viewing: viewing, notifications: notifications)
    case .viewing(let viewing): AppState(daemon: daemon, hosting: hosting, viewing: viewing, notifications: notifications)
    case .notifications(let permission): AppState(daemon: daemon, hosting: hosting, viewing: viewing, notifications: permission)
    }
  }

  var links: [LinkStatus] {
    guard case .up(let status) = daemon else { return [] }
    return status.links
  }

  var watchable: [String] {
    links.filter(\.receivesPixels).map(\.peer)
  }

  var inputAgreedInbound: Bool {
    links.contains { $0.receives.contains("input") }
  }

  var takesWakeups: Bool {
    guard case .up = daemon else { return false }
    return notifications == .allowed
  }

  var statusTitle: String {
    switch daemon {
    case .unknown: "hop …"
    case .down: "hop ✕"
    case .up(let status): status.links.isEmpty ? "hop ○" : "hop ●\(status.links.count)"
    }
  }

  var menu: [MenuEntry] {
    daemonLines + [.separator] + linkLines + showActions + [.separator] + hostingLines + notificationLines
      + [.separator, .action("Quit screen-hop", .quit)]
  }

  private var daemonLines: [MenuEntry] {
    switch daemon {
    case .unknown: [.text("hopd: checking")]
    case .down(let reason): [.text("hopd: not reachable"), .text("  \(reason)")]
    case .up(let status): [.text("hopd: \(status.name) on \(status.listen)")]
    }
  }

  private var linkLines: [MenuEntry] {
    guard case .up = daemon else { return [] }
    guard !links.isEmpty else { return [.text("No links up")] }
    return links.map { link in
      .text("\(link.peer) over \(link.kind): sends \(link.sends.joined(separator: ", ")), receives \(link.receives.joined(separator: ", "))")
    }
  }

  private var showActions: [MenuEntry] {
    watchable.map { .action("Show \($0)", .show($0)) }
  }

  private var hostingLines: [MenuEntry] {
    switch hosting {
    case .off: [.action("Share this Mac's screen", .startHosting)]
    case .starting: [.text("Starting screen sharing…")]
    case .on(let detail): [.text("Sharing: \(detail)"), .action("Stop sharing", .stopHosting)]
    case .failed(let reason): [.text("Sharing failed: \(reason)"), .action("Share this Mac's screen", .startHosting)]
    }
  }

  private var notificationLines: [MenuEntry] {
    switch notifications {
    case .unknown: [.action("Allow wake-up notifications…", .allowNotifications)]
    case .denied: [.text("Notifications are off in System Settings")]
    case .allowed, .unavailable: []
    }
  }

  static func transition(from old: AppState, to new: AppState) -> String? {
    switch (old.daemon, new.daemon) {
    case (.up(let before), .up(let after)) where before.links.map(\.peer) == after.links.map(\.peer): nil
    case (_, .up(let status)): "hopd up as \(status.name), links: \(status.links.map(\.peer).joined(separator: ", "))"
    case (.down, .down): nil
    case (_, .down(let reason)): "hopd down: \(reason)"
    default: nil
    }
  }
}
