import Darwin
import Foundation
import HopWire

struct Synthetic: Sendable {
  let width: Int
  let height: Int
  let background: [UInt8]

  static let side = 256

  init(width: Int, height: Int) {
    self.width = width
    self.height = height
    self.background = [UInt8](unsafeUninitializedCapacity: width * height * 4) { buffer, initialized in
      (0..<height).forEach { y in
        (0..<width).forEach { x in
          let at = (y * width + x) * 4
          buffer[at] = UInt8(truncatingIfNeeded: x)
          buffer[at + 1] = UInt8(truncatingIfNeeded: y)
          buffer[at + 2] = UInt8(truncatingIfNeeded: x ^ y)
          buffer[at + 3] = 255
        }
      }
      initialized = width * height * 4
    }
  }

  func square(for seq: UInt64) -> (x: Int, y: Int, colour: UInt32) {
    let x = Int((seq &* 16) % UInt64(max(width - Synthetic.side, 1)))
    let y = Int((seq &* 8) % UInt64(max(height - Synthetic.side, 1)))
    let colour = UInt32(0xFF00_0000) | UInt32(truncatingIfNeeded: seq &* 2_654_435_761) & 0x00FF_FFFF
    return (x, y, colour)
  }

  func frame(_ seq: UInt64) -> [UInt8] {
    let square = square(for: seq)
    let rowBytes = width * 4
    return [UInt8](unsafeUninitializedCapacity: background.count) { buffer, initialized in
      guard let base = buffer.baseAddress else { return }
      background.withUnsafeBytes { from in _ = memcpy(base, from.baseAddress, background.count) }
      let pattern = [square.colour.littleEndian]
      (0..<Synthetic.side).forEach { row in
        pattern.withUnsafeBytes { bytes in
          _ = bytes.baseAddress.map { memset_pattern4(base + (square.y + row) * rowBytes + square.x * 4, $0, Synthetic.side * 4) }
        }
      }
      initialized = background.count
    }
  }
}
