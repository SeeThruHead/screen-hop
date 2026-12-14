import Foundation
import HopWire

public struct Welcome: Equatable, Sendable {
  public let version: UInt16
  public let tileWidth: Int
  public let tileHeight: Int
}

public enum AttachError: Error, Equatable, CustomStringConvertible {
  case refused(String)
  case unexpectedReply

  public var description: String {
    switch self {
    case .refused(let reason): "hopd refused: \(reason)"
    case .unexpectedReply: "hopd did not answer Hello with Welcome or Refused"
    }
  }
}

public final class FrameConnection: @unchecked Sendable {
  public static let helloTimeoutSeconds = 5

  public let welcome: Welcome
  private let socket: UnixSocket
  private let writes = NSLock()

  init(socket: UnixSocket, welcome: Welcome) {
    self.socket = socket
    self.welcome = welcome
  }

  public static func open(path: String, role: Role) throws -> FrameConnection {
    let socket = try UnixSocket.connect(path: path, timeoutSeconds: helloTimeoutSeconds)
    return try attach(socket, role: role)
  }

  public static func attach(_ socket: UnixSocket, role: Role) throws -> FrameConnection {
    try socket.write(FrameWire.enveloped(ClientMessage.hello(role).encoded))
    let reply = try read(from: socket)
    socket.clearTimeouts()
    switch reply {
    case .welcome(let version, let tileWidth, let tileHeight):
      return FrameConnection(socket: socket, welcome: Welcome(version: version, tileWidth: tileWidth, tileHeight: tileHeight))
    case .refused(let reason):
      socket.close()
      throw AttachError.refused(reason)
    default:
      socket.close()
      throw AttachError.unexpectedReply
    }
  }

  public func next() throws -> DaemonMessage {
    try FrameConnection.read(from: socket)
  }

  public func send(_ input: LocalInput) throws {
    try writes.withLock {
      try socket.write(FrameWire.enveloped(ClientMessage.input(input).encoded))
    }
  }

  public func sendFrame(_ header: FrameHeader, pixels: UnsafeRawBufferPointer) throws {
    try writes.withLock {
      try socket.write(header.envelopeAndHeader)
      try socket.write(UnsafeRawBufferPointer(rebasing: pixels.prefix(header.pixelBytes)))
    }
  }

  public func close() {
    socket.close()
  }

  static func read(from socket: UnixSocket) throws -> DaemonMessage {
    let length = try FrameWire.bodyLength(prefix: try socket.read(exactly: 4))
    return try DaemonMessage.decode(try socket.read(exactly: length))
  }
}

public struct HopPaths: Sendable {
  public let state: URL

  public init(state: URL) {
    self.state = state
  }

  public static func resolve(stateDirectory: String? = nil) -> HopPaths {
    let environment = ProcessInfo.processInfo.environment
    let explicit = stateDirectory ?? environment["HOP_STATE_DIR"]
    let xdg = environment["XDG_STATE_HOME"].map { URL(fileURLWithPath: $0).appendingPathComponent("screen-hop") }
    let home = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent(".local/state/screen-hop")
    return HopPaths(state: explicit.map { URL(fileURLWithPath: $0) } ?? xdg ?? home)
  }

  public var control: String { state.appendingPathComponent("hopd.sock").path }
  public var frames: String { state.appendingPathComponent("frames.sock").path }
  public var metrics: String { state.appendingPathComponent("metrics.jsonl").path }
}

public enum Control {
  public static let timeoutSeconds = 5

  public static func ask(_ request: ControlRequest, at path: String) throws -> ControlAnswer {
    let socket = try UnixSocket.connect(path: path, timeoutSeconds: timeoutSeconds)
    try socket.write(request.line)
    let line = try socket.readToEnd(limit: 4 * 1024 * 1024)
    socket.close()
    return try ControlAnswer.decode(line)
  }

  public static let steerWaitSeconds = 30

  public static func waitForSteer(at path: String) throws -> SteerForApp? {
    let socket = try UnixSocket.connect(path: path, timeoutSeconds: steerWaitSeconds)
    try socket.write(ControlRequest.takeSteer.line)
    let line = try socket.readToEnd(limit: 64 * 1024)
    socket.close()
    guard case .steer(let steer) = try ControlAnswer.decode(line) else {
      throw ControlError.unexpected("steer")
    }
    return steer
  }

  public static func status(at path: String) throws -> DaemonStatus {
    guard case .status(let status) = try ask(.status, at: path) else {
      throw ControlError.unexpected("status")
    }
    return status
  }
}
