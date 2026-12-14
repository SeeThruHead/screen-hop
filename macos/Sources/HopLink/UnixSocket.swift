import Darwin
import Foundation

public enum SocketError: Error, Equatable, CustomStringConvertible {
  case system(String, Int32)
  case closed
  case pathTooLong(String)

  public var description: String {
    switch self {
    case .system(let operation, let code): "\(operation): \(String(cString: strerror(code)))"
    case .closed: "the other side closed the socket"
    case .pathTooLong(let path): "socket path is too long: \(path)"
    }
  }
}

public final class UnixSocket: @unchecked Sendable {
  public let descriptor: Int32
  private let closeOnce = NSLock()
  private let closedFlag = ClosedFlag()

  init(descriptor: Int32) {
    self.descriptor = descriptor
    UnixSocket.configure(descriptor)
  }

  deinit {
    close()
  }

  public static func connect(path: String, timeoutSeconds: Int) throws -> UnixSocket {
    let descriptor = Darwin.socket(AF_UNIX, SOCK_STREAM, 0)
    guard descriptor >= 0 else { throw SocketError.system("socket", errno) }
    let socket = UnixSocket(descriptor: descriptor)
    socket.setTimeouts(seconds: timeoutSeconds)
    try socket.connect(to: path)
    return socket
  }

  public static func pair() throws -> (UnixSocket, UnixSocket) {
    var descriptors: [Int32] = [0, 0]
    guard socketpair(AF_UNIX, SOCK_STREAM, 0, &descriptors) == 0 else {
      throw SocketError.system("socketpair", errno)
    }
    return (UnixSocket(descriptor: descriptors[0]), UnixSocket(descriptor: descriptors[1]))
  }

  public func setTimeouts(seconds: Int) {
    var interval = timeval(tv_sec: seconds, tv_usec: 0)
    let size = socklen_t(MemoryLayout<timeval>.size)
    setsockopt(descriptor, SOL_SOCKET, SO_RCVTIMEO, &interval, size)
    setsockopt(descriptor, SOL_SOCKET, SO_SNDTIMEO, &interval, size)
  }

  public func clearTimeouts() {
    setTimeouts(seconds: 0)
  }

  public func write(_ bytes: [UInt8]) throws {
    try bytes.withUnsafeBytes { try write($0) }
  }

  public func write(_ bytes: UnsafeRawBufferPointer) throws {
    guard let base = bytes.baseAddress, !bytes.isEmpty else { return }
    try Transfer.run(total: bytes.count, operation: "write") { done in
      Darwin.write(descriptor, base + done, bytes.count - done)
    }
  }

  public func read(exactly count: Int) throws -> [UInt8] {
    try [UInt8](unsafeUninitializedCapacity: count) { buffer, initialized in
      guard let base = buffer.baseAddress, count > 0 else {
        initialized = 0
        return
      }
      try Transfer.run(total: count, operation: "read") { done in
        Darwin.read(descriptor, base + done, count - done)
      }
      initialized = count
    }
  }

  public func readToEnd(limit: Int) throws -> Data {
    let chunks = sequence(state: 0) { total -> Result<[UInt8], Error>? in
      guard total < limit else { return nil }
      let chunk = Result { try self.readSome(64 * 1024) }
      if case .success(let bytes) = chunk, bytes.isEmpty { return nil }
      total += (try? chunk.get().count) ?? limit
      return chunk
    }
    return Data(try chunks.flatMap { try $0.get() })
  }

  private func readSome(_ most: Int) throws -> [UInt8] {
    try [UInt8](unsafeUninitializedCapacity: most) { buffer, initialized in
      let count = Darwin.read(descriptor, buffer.baseAddress, most)
      guard count >= 0 else { throw SocketError.system("read", errno) }
      initialized = count
    }
  }

  public func shutdownWrites() {
    Darwin.shutdown(descriptor, SHUT_WR)
  }

  public func close() {
    closeOnce.withLock {
      guard !closedFlag.value else { return }
      closedFlag.value = true
      Darwin.shutdown(descriptor, SHUT_RDWR)
      Darwin.close(descriptor)
    }
  }

  private func connect(to path: String) throws {
    var address = sockaddr_un()
    address.sun_family = sa_family_t(AF_UNIX)
    let pathBytes = Array(path.utf8)
    let capacity = MemoryLayout.size(ofValue: address.sun_path)
    guard pathBytes.count < capacity else { throw SocketError.pathTooLong(path) }
    withUnsafeMutableBytes(of: &address.sun_path) { raw in
      raw.copyBytes(from: pathBytes + [0])
    }
    let connected = withUnsafePointer(to: &address) {
      $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
        Darwin.connect(descriptor, $0, socklen_t(MemoryLayout<sockaddr_un>.size))
      }
    }
    guard connected == 0 else { throw SocketError.system("connect \(path)", errno) }
  }

  private static func configure(_ descriptor: Int32) {
    var on: Int32 = 1
    var buffer: Int32 = 8 * 1024 * 1024
    let size = socklen_t(MemoryLayout<Int32>.size)
    setsockopt(descriptor, SOL_SOCKET, SO_NOSIGPIPE, &on, size)
    setsockopt(descriptor, SOL_SOCKET, SO_SNDBUF, &buffer, size)
    setsockopt(descriptor, SOL_SOCKET, SO_RCVBUF, &buffer, size)
  }
}

final class ClosedFlag: @unchecked Sendable {
  var value = false
}

enum Transfer {
  enum Step {
    case moved(Int)
    case failed(SocketError)
  }

  static func run(total: Int, operation: String, once: (Int) -> Int) throws {
    let last = withoutActuallyEscaping(once) { once in
      sequence(first: Step.moved(0)) { step in
        guard case .moved(let done) = step, done < total else { return nil }
        let count = once(done)
        if count > 0 { return .moved(done + count) }
        if count < 0, errno == EINTR { return .moved(done) }
        return .failed(count == 0 ? .closed : .system(operation, errno))
      }.reduce(Step.moved(0)) { _, step in step }
    }
    if case .failed(let error) = last { throw error }
  }
}
