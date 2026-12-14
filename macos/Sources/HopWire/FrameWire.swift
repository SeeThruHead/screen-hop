import Foundation

public enum FrameWire {
  public static let version: UInt16 = 2
  public static let demandSince: UInt16 = 2
  public static let maxBodyBytes = 256 * 1024 * 1024
  public static let frameHeaderBytes = 37
  public static let tilesHeaderBytes = 38
  public static let tileHeaderBytes = 16
  public static let bytesPerPixel = 4

  enum Tag {
    static let hello: UInt8 = 0x01
    static let frame: UInt8 = 0x10
    static let input: UInt8 = 0x30
    static let welcome: UInt8 = 0x81
    static let refused: UInt8 = 0x8F
    static let link: UInt8 = 0x90
    static let demand: UInt8 = 0x91
    static let tiles: UInt8 = 0xA0
  }

  public static func lengthPrefix(bodyBytes: Int) -> [UInt8] {
    LittleEndian.bytes(UInt32(clamping: bodyBytes))
  }

  public static func bodyLength(prefix: [UInt8]) throws -> Int {
    let length = Int(try ByteReader(prefix).u32(0))
    guard length <= maxBodyBytes else { throw WireError.tooLarge(length) }
    return length
  }

  public static func enveloped(_ body: [UInt8]) -> [UInt8] {
    lengthPrefix(bodyBytes: body.count) + body
  }

  public static func framesWantedOnWelcome(version: UInt16) -> Bool {
    version < demandSince
  }
}

public enum Role: Equatable, Sendable {
  case capture
  case viewer(peer: String)
}

public enum InputKind: Equatable, Sendable {
  case move(x: Int32, y: Int32)
  case button(MouseButton, down: Bool)
  case scroll(dx: Int32, dy: Int32)
  case key(HIDUsage, down: Bool, modifiers: Modifiers)
}

public struct MouseButton: RawRepresentable, Hashable, Sendable {
  public let rawValue: UInt8
  public init(rawValue: UInt8) { self.rawValue = rawValue }
  public static let left = MouseButton(rawValue: 1)
  public static let right = MouseButton(rawValue: 2)
  public static let middle = MouseButton(rawValue: 3)
  public static let back = MouseButton(rawValue: 4)
  public static let forward = MouseButton(rawValue: 5)
}

public struct Marker: RawRepresentable, Hashable, Comparable, Sendable {
  public let rawValue: UInt64
  public init(rawValue: UInt64) { self.rawValue = rawValue }
  public static func from(wire: UInt64) -> Marker? { wire == 0 ? nil : Marker(rawValue: wire) }
  public static func < (lhs: Marker, rhs: Marker) -> Bool { lhs.rawValue < rhs.rawValue }
}

public struct LocalInput: Equatable, Sendable {
  public let marker: Marker?
  public let kind: InputKind

  public init(marker: Marker?, kind: InputKind) {
    self.marker = marker
    self.kind = kind
  }
}

public struct LinkState: Equatable, Sendable {
  public let up: Bool
  public let pixels: Bool
  public let input: Bool

  public init(up: Bool, pixels: Bool, input: Bool) {
    self.up = up
    self.pixels = pixels
    self.input = input
  }

  public static let down = LinkState(up: false, pixels: false, input: false)
}

public struct TileRect: Equatable, Sendable {
  public let x: Int
  public let y: Int
  public let width: Int
  public let height: Int

  public init(x: Int, y: Int, width: Int, height: Int) {
    self.x = x
    self.y = y
    self.width = width
    self.height = height
  }

  public var byteCount: Int { width * height * FrameWire.bytesPerPixel }
}

public struct TileRef: Equatable, Sendable {
  public let rect: TileRect
  public let offset: Int
}

public struct TileBatch: Sendable {
  public let seq: UInt64
  public let echoesMarker: Marker?
  public let receivedAgeMicros: UInt64
  public let width: Int
  public let height: Int
  public let full: Bool
  public let tiles: [TileRef]
  public let body: [UInt8]

  public func bytes(of tile: TileRef) -> ArraySlice<UInt8> {
    body[tile.offset..<(tile.offset + tile.rect.byteCount)]
  }
}

public struct FrameHeader: Equatable, Sendable {
  public let seq: UInt64
  public let ageMicros: UInt64
  public let echoesMarker: Marker?
  public let width: Int
  public let height: Int
  public let stride: Int

  public init(seq: UInt64, ageMicros: UInt64, echoesMarker: Marker?, width: Int, height: Int, stride: Int) {
    self.seq = seq
    self.ageMicros = ageMicros
    self.echoesMarker = echoesMarker
    self.width = width
    self.height = height
    self.stride = stride
  }

  public var pixelBytes: Int { stride * height }

  public var encoded: [UInt8] {
    [FrameWire.Tag.frame]
      + LittleEndian.bytes(seq)
      + LittleEndian.bytes(ageMicros)
      + LittleEndian.bytes(echoesMarker?.rawValue ?? 0)
      + LittleEndian.bytes(UInt32(width))
      + LittleEndian.bytes(UInt32(height))
      + LittleEndian.bytes(UInt32(stride))
  }

  public var envelopeAndHeader: [UInt8] {
    FrameWire.lengthPrefix(bodyBytes: FrameWire.frameHeaderBytes + pixelBytes) + encoded
  }
}

public enum ClientMessage: Equatable, Sendable {
  case hello(Role)
  case frame(FrameHeader, pixels: [UInt8])
  case input(LocalInput)

  public var encoded: [UInt8] {
    switch self {
    case .hello(let role): Self.hello(role)
    case .frame(let header, let pixels): header.encoded + pixels
    case .input(let input): InputCodec.encode(input)
    }
  }

  private static func hello(_ role: Role) -> [UInt8] {
    let (roleByte, name): (UInt8, [UInt8]) =
      switch role {
      case .capture: (1, [])
      case .viewer(let peer): (2, Array(Array(peer.utf8).prefix(255)))
      }
    return [FrameWire.Tag.hello] + LittleEndian.bytes(FrameWire.version) + [roleByte, UInt8(name.count)] + name
  }
}

public enum DaemonMessage: Sendable {
  case welcome(version: UInt16, tileWidth: Int, tileHeight: Int)
  case refused(reason: String)
  case link(LinkState)
  case tiles(TileBatch)
  case input(LocalInput)
  case demand(wanted: Bool)

  public static func decode(_ body: [UInt8]) throws -> DaemonMessage {
    let reader = ByteReader(body)
    switch try reader.u8(0) {
    case FrameWire.Tag.welcome:
      return .welcome(
        version: try reader.u16(1), tileWidth: Int(try reader.u16(3)), tileHeight: Int(try reader.u16(5)))
    case FrameWire.Tag.refused:
      return .refused(reason: try reader.text(from: 1))
    case FrameWire.Tag.link:
      return .link(LinkState(up: try reader.flag(1), pixels: try reader.flag(2), input: try reader.flag(3)))
    case FrameWire.Tag.tiles:
      return .tiles(try TilesCodec.decode(reader))
    case FrameWire.Tag.input:
      return .input(try InputCodec.decode(reader))
    case FrameWire.Tag.demand:
      return .demand(wanted: try reader.flag(1))
    case let other:
      throw WireError.unknownType(other)
    }
  }
}

enum InputCodec {
  static func encode(_ input: LocalInput) -> [UInt8] {
    [FrameWire.Tag.input] + LittleEndian.bytes(input.marker?.rawValue ?? 0) + kind(input.kind)
  }

  static func kind(_ kind: InputKind) -> [UInt8] {
    switch kind {
    case .move(let x, let y): [1] + LittleEndian.bytes(x) + LittleEndian.bytes(y)
    case .button(let button, let down): [2, button.rawValue] + LittleEndian.flag(down)
    case .scroll(let dx, let dy): [3] + LittleEndian.bytes(dx) + LittleEndian.bytes(dy)
    case .key(let usage, let down, let modifiers):
      [4] + LittleEndian.bytes(usage.rawValue) + LittleEndian.flag(down) + LittleEndian.bytes(modifiers.rawValue)
    }
  }

  static func decode(_ reader: ByteReader) throws -> LocalInput {
    LocalInput(marker: Marker.from(wire: try reader.u64(1)), kind: try kind(reader))
  }

  private static func kind(_ reader: ByteReader) throws -> InputKind {
    switch try reader.u8(9) {
    case 1: return .move(x: try reader.i32(10), y: try reader.i32(14))
    case 2: return .button(MouseButton(rawValue: try reader.u8(10)), down: try reader.flag(11))
    case 3: return .scroll(dx: try reader.i32(10), dy: try reader.i32(14))
    case 4:
      return .key(
        HIDUsage(rawValue: try reader.u32(10)), down: try reader.flag(14),
        modifiers: Modifiers(rawValue: try reader.u32(15)))
    case let other: throw WireError.unknownInput(other)
    }
  }
}

enum TilesCodec {
  static func decode(_ reader: ByteReader) throws -> TileBatch {
    let count = Int(try reader.u32(34))
    let tiles = try offsets(reader, count: count)
    return TileBatch(
      seq: try reader.u64(1),
      echoesMarker: Marker.from(wire: try reader.u64(9)),
      receivedAgeMicros: try reader.u64(17),
      width: Int(try reader.u32(25)),
      height: Int(try reader.u32(29)),
      full: try reader.flag(33),
      tiles: tiles,
      body: reader.body)
  }

  private static func offsets(_ reader: ByteReader, count: Int) throws -> [TileRef] {
    let walked = try (0..<count).reduce(into: (at: FrameWire.tilesHeaderBytes, tiles: [TileRef]())) { walk, _ in
      let tile = try tile(reader, at: walk.at)
      walk.at = tile.offset + tile.rect.byteCount
      walk.tiles.append(tile)
    }
    return walked.tiles
  }

  private static func tile(_ reader: ByteReader, at: Int) throws -> TileRef {
    let rect = TileRect(
      x: Int(try reader.u32(at)), y: Int(try reader.u32(at + 4)),
      width: Int(try reader.u32(at + 8)), height: Int(try reader.u32(at + 12)))
    let offset = at + FrameWire.tileHeaderBytes
    guard offset + rect.byteCount <= reader.body.count else { throw WireError.truncated }
    return TileRef(rect: rect, offset: offset)
  }
}
