import Foundation

public struct Canvas: Sendable {
  public let width: Int
  public let height: Int
  public let pixels: [UInt8]

  public static func blank(width: Int, height: Int) -> Canvas {
    Canvas(width: width, height: height, pixels: [UInt8](repeating: 0, count: width * height * FrameWire.bytesPerPixel))
  }

  public var rowBytes: Int { width * FrameWire.bytesPerPixel }

  public consuming func applying(_ batch: TileBatch) -> Canvas {
    let sized = batch.width == width && batch.height == height ? self : Canvas.blank(width: batch.width, height: batch.height)
    let rowBytes = sized.rowBytes
    let painted = batch.tiles
      .filter { $0.rect.x + $0.rect.width <= batch.width && $0.rect.y + $0.rect.height <= batch.height }
      .reduce(into: sized.pixels) { pixels, tile in
        Canvas.paint(tile, of: batch, into: &pixels, rowBytes: rowBytes)
      }
    return Canvas(width: sized.width, height: sized.height, pixels: painted)
  }

  private static func paint(_ tile: TileRef, of batch: TileBatch, into pixels: inout [UInt8], rowBytes: Int) {
    let tileRow = tile.rect.width * FrameWire.bytesPerPixel
    pixels.withUnsafeMutableBytes { canvas in
      batch.body.withUnsafeBytes { body in
        (0..<tile.rect.height).forEach { row in
          let target = (tile.rect.y + row) * rowBytes + tile.rect.x * FrameWire.bytesPerPixel
          let source = tile.offset + row * tileRow
          _ = canvas.baseAddress.map { base in
            body.baseAddress.map { from in
              memcpy(base + target, from + source, tileRow)
            }
          }
        }
      }
    }
  }
}

public struct EchoClock: Sendable {
  public let pending: [Marker: UInt64]

  public init(pending: [Marker: UInt64] = [:]) {
    self.pending = pending
  }

  public func sent(_ marker: Marker, atMicros: UInt64) -> EchoClock {
    EchoClock(pending: pending.merging([marker: atMicros]) { _, new in new })
  }

  public func echoed(_ marker: Marker?, atMicros: UInt64) -> (clock: EchoClock, latencies: [(Marker, UInt64)]) {
    guard let marker else { return (self, []) }
    let answered = pending.filter { $0.key <= marker }
    let latencies = answered
      .sorted { $0.key < $1.key }
      .map { ($0.key, atMicros >= $0.value ? atMicros - $0.value : 0) }
    return (EchoClock(pending: pending.filter { $0.key > marker }), latencies)
  }
}
