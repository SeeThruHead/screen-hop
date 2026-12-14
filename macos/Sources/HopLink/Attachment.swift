import Foundation
import HopWire

public enum AttachmentEvent: Sendable {
  case attached(Welcome)
  case refused(String)
  case message(DaemonMessage)
  case detached(reason: String, retryInSeconds: Double)
}

public enum Backoff {
  public static let first = 0.25
  public static let longest = 5.0

  public static func delay(afterFailures failures: Int) -> Double {
    min(first * pow(2, Double(min(failures, 16))), longest)
  }
}

public final class Attachment: @unchecked Sendable {
  public let path: String
  public let role: Role
  private let events: @Sendable (AttachmentEvent) -> Void
  private let queue: DispatchQueue
  private let held = NSLock()
  private let current = Current()

  public init(path: String, role: Role, events: @escaping @Sendable (AttachmentEvent) -> Void) {
    self.path = path
    self.role = role
    self.events = events
    self.queue = DispatchQueue(label: "screen-hop.attachment", qos: .userInteractive)
  }

  public func start() {
    held.withLock { current.stopped = false }
    queue.async { self.cycle(failures: 0) }
  }

  public func stop() {
    held.withLock {
      current.stopped = true
      current.connection?.close()
      current.connection = nil
    }
  }

  public var connection: FrameConnection? {
    held.withLock { current.connection }
  }

  @discardableResult
  public func send(_ input: LocalInput) -> Bool {
    guard let connection else { return false }
    return (try? connection.send(input)) != nil
  }

  private var stopped: Bool {
    held.withLock { current.stopped }
  }

  private func cycle(failures: Int) {
    guard !stopped else { return }
    switch Result(catching: { try FrameConnection.open(path: path, role: role) }) {
    case .success(let connection):
      held.withLock { current.connection = connection }
      events(.attached(connection.welcome))
      pump(connection)
    case .failure(AttachError.refused(let reason)):
      events(.refused(reason))
      retry(after: Backoff.longest, failures: failures, reason: reason)
    case .failure(let error):
      retry(after: Backoff.delay(afterFailures: failures), failures: failures, reason: "\(error)")
    }
  }

  private func pump(_ connection: FrameConnection) {
    switch Result(catching: { try connection.next() }) {
    case .success(let message):
      events(.message(message))
      queue.async { self.pump(connection) }
    case .failure(let error):
      held.withLock { current.connection = nil }
      connection.close()
      retry(after: Backoff.first, failures: 0, reason: "\(error)")
    }
  }

  private func retry(after seconds: Double, failures: Int, reason: String) {
    guard !stopped else { return }
    events(.detached(reason: reason, retryInSeconds: seconds))
    queue.asyncAfter(deadline: .now() + seconds) { self.cycle(failures: failures + 1) }
  }
}

final class Current: @unchecked Sendable {
  var connection: FrameConnection?
  var stopped = false
}
