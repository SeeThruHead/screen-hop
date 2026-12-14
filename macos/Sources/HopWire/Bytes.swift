import Foundation

public enum WireError: Error, Equatable, CustomStringConvertible {
  case truncated
  case unknownType(UInt8)
  case unknownInput(UInt8)
  case notUTF8
  case tooLarge(Int)

  public var description: String {
    switch self {
    case .truncated: "message ends early"
    case .unknownType(let type): "message type \(type) is not part of frame socket version \(FrameWire.version)"
    case .unknownInput(let kind): "input kind \(kind) is not move, button, scroll or key"
    case .notUTF8: "text is not UTF-8"
    case .tooLarge(let length): "message of \(length) bytes is over the \(FrameWire.maxBodyBytes) byte limit"
    }
  }
}

public struct ByteReader {
  public let body: [UInt8]

  public init(_ body: [UInt8]) {
    self.body = body
  }

  public func u8(_ at: Int) throws -> UInt8 {
    guard at >= 0, at < body.count else { throw WireError.truncated }
    return body[at]
  }

  public func flag(_ at: Int) throws -> Bool {
    try u8(at) != 0
  }

  public func u16(_ at: Int) throws -> UInt16 {
    UInt16(littleEndian: try load(at))
  }

  public func u32(_ at: Int) throws -> UInt32 {
    UInt32(littleEndian: try load(at))
  }

  public func i32(_ at: Int) throws -> Int32 {
    Int32(littleEndian: try load(at))
  }

  public func u64(_ at: Int) throws -> UInt64 {
    UInt64(littleEndian: try load(at))
  }

  public func text(from start: Int, count: Int? = nil) throws -> String {
    let end = count.map { start + $0 } ?? body.count
    guard start >= 0, start <= end, end <= body.count else { throw WireError.truncated }
    guard let text = String(bytes: body[start..<end], encoding: .utf8) else {
      throw WireError.notUTF8
    }
    return text
  }

  private func load<T: FixedWidthInteger>(_ at: Int) throws -> T {
    let size = MemoryLayout<T>.size
    guard at >= 0, at + size <= body.count else { throw WireError.truncated }
    return body.withUnsafeBytes { $0.loadUnaligned(fromByteOffset: at, as: T.self) }
  }
}

public enum LittleEndian {
  public static func bytes<T: FixedWidthInteger>(_ value: T) -> [UInt8] {
    withUnsafeBytes(of: value.littleEndian) { Array($0) }
  }

  public static func flag(_ value: Bool) -> [UInt8] {
    [value ? 1 : 0]
  }
}
