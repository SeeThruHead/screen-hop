import Darwin
import Foundation
import HopLink
import HopWire

struct Options {
  let mode: String
  let frames: Int
  let width: Int
  let height: Int
  let stateDirectory: String?

  static func parse(_ arguments: [String]) -> Options {
    let parsed = Arguments.parse(arguments)
    return Options(
      mode: parsed.command ?? "pair",
      frames: parsed.int("frames", default: 120),
      width: parsed.int("width", default: 5120),
      height: parsed.int("height", default: 2880),
      stateDirectory: parsed.string("state-dir"))
  }
}

struct Summary: Encodable {
  let mode: String
  let frames: Int
  let width: Int
  let height: Int
  let bytesPerFrame: Int
  let medianMillis: Double
  let p95Millis: Double
  let throughputGigabytesPerSecond: Double
  let memcpyMedianMillis: Double
  let framesPerSecondCeiling: Double
}

enum Stats {
  static func percentile(_ values: [Double], _ fraction: Double) -> Double {
    let sorted = values.sorted()
    guard !sorted.isEmpty else { return 0 }
    return sorted[min(sorted.count - 1, Int(Double(sorted.count - 1) * fraction))]
  }

  static func millis(_ startMicros: UInt64, _ endMicros: UInt64) -> Double {
    Double(endMicros - startMicros) / 1000
  }
}

enum Pattern {
  static func pixels(width: Int, height: Int) -> [UInt8] {
    (0..<(width * height * 4)).map { UInt8(truncatingIfNeeded: ($0 &* 2654435761) >> 13) }
  }
}

enum Baseline {
  static func memcpyMillis(_ source: [UInt8], runs: Int) -> [Double] {
    (0..<runs).map { _ in
      let start = HostClock.nowMicros()
      let copy = [UInt8](unsafeUninitializedCapacity: source.count) { buffer, initialized in
        source.withUnsafeBytes { from in
          _ = memcpy(buffer.baseAddress, from.baseAddress, source.count)
        }
        initialized = source.count
      }
      let end = HostClock.nowMicros()
      precondition(copy.count == source.count)
      return Stats.millis(start, end)
    }
  }
}

enum PairBench {
  static func frames(_ options: Options) throws -> Summary {
    let (client, daemon) = try UnixSocket.pair()
    let header = { (seq: Int) in
      FrameHeader(seq: UInt64(seq), ageMicros: 0, echoesMarker: nil, width: options.width, height: options.height, stride: options.width * 4)
    }
    let pixels = Pattern.pixels(width: options.width, height: options.height)
    let received = Guarded<[UInt64]>([])
    let arrived = DispatchSemaphore(value: 0)
    let reader = Thread {
      _ = try? readBody(daemon)
      try? daemon.write(FrameWire.enveloped([0x81, 1, 0, 128, 0, 64, 0]))
      (0..<options.frames).forEach { _ in
        _ = try? readBody(daemon)
        received.replace { $0 + [HostClock.nowMicros()] }
        arrived.signal()
      }
    }
    reader.start()
    let connection = try FrameConnection.attach(client, role: .capture)
    let sent = try (0..<options.frames).map { seq -> UInt64 in
      let start = HostClock.nowMicros()
      try pixels.withUnsafeBytes { try connection.sendFrame(header(seq), pixels: $0) }
      arrived.wait()
      return start
    }
    let latencies = zip(sent, received.read()).map { Stats.millis($0, $1) }
    return summary(options, mode: "socketpair-frame", latencies: latencies, bytes: pixels.count + 41, baseline: pixels)
  }

  static func tiles(_ options: Options) throws -> Summary {
    let (writer, reader) = try UnixSocket.pair()
    let batch = TileBatchBuilder.full(width: options.width, height: options.height)
    let latencies = try (0..<options.frames).map { _ -> Double in
      let start = HostClock.nowMicros()
      let sending = Thread { try? writer.write(batch) }
      sending.start()
      let body = try readBody(reader)
      guard case .tiles(let decoded) = try DaemonMessage.decode(body), decoded.tiles.count > 0 else {
        throw ControlError.unexpected("tiles")
      }
      return Stats.millis(start, HostClock.nowMicros())
    }
    return summary(options, mode: "socketpair-full-5k-tiles", latencies: latencies, bytes: batch.count, baseline: batch)
  }

  static func summary(_ options: Options, mode: String, latencies: [Double], bytes: Int, baseline: [UInt8]) -> Summary {
    let median = Stats.percentile(latencies, 0.5)
    return Summary(
      mode: mode, frames: latencies.count, width: options.width, height: options.height, bytesPerFrame: bytes,
      medianMillis: median, p95Millis: Stats.percentile(latencies, 0.95),
      throughputGigabytesPerSecond: Double(bytes) / (median / 1000) / 1e9,
      memcpyMedianMillis: Stats.percentile(Baseline.memcpyMillis(baseline, runs: 20), 0.5),
      framesPerSecondCeiling: 1000 / median)
  }
}

enum TileBatchBuilder {
  static func full(width: Int, height: Int) -> [UInt8] {
    let columns = (width + 127) / 128
    let rows = (height + 63) / 64
    let rects = (0..<(columns * rows)).map { index -> TileRect in
      let x = (index % columns) * 128
      let y = (index / columns) * 64
      return TileRect(x: x, y: y, width: min(128, width - x), height: min(64, height - y))
    }
    let header: [UInt8] =
      [0xA0] + LittleEndian.bytes(UInt64(1)) + LittleEndian.bytes(UInt64(0)) + LittleEndian.bytes(UInt64(0))
      + LittleEndian.bytes(UInt32(width)) + LittleEndian.bytes(UInt32(height)) + [1]
      + LittleEndian.bytes(UInt32(rects.count))
    let body = rects.reduce(into: header) { body, rect in
      body.append(contentsOf: LittleEndian.bytes(UInt32(rect.x)) + LittleEndian.bytes(UInt32(rect.y)))
      body.append(contentsOf: LittleEndian.bytes(UInt32(rect.width)) + LittleEndian.bytes(UInt32(rect.height)))
      body.append(contentsOf: repeatElement(UInt8(rect.x & 0xFF), count: rect.byteCount))
    }
    return FrameWire.enveloped(body)
  }
}

enum HopdBench {
  static func frames(_ options: Options) throws -> Summary {
    let paths = HopPaths.resolve(stateDirectory: options.stateDirectory)
    let connection = try FrameConnection.open(path: paths.frames, role: .capture)
    let pixels = Pattern.pixels(width: options.width, height: options.height)
    let latencies = try (0..<options.frames).map { seq -> Double in
      let header = FrameHeader(
        seq: UInt64(seq + 1), ageMicros: 0, echoesMarker: nil, width: options.width, height: options.height,
        stride: options.width * 4)
      let start = HostClock.nowMicros()
      try pixels.withUnsafeBytes { try connection.sendFrame(header, pixels: $0) }
      return Stats.millis(start, HostClock.nowMicros())
    }
    connection.close()
    return PairBench.summary(options, mode: "hopd-capture-write", latencies: latencies, bytes: pixels.count + 41, baseline: pixels)
  }
}

func readBody(_ socket: UnixSocket) throws -> [UInt8] {
  try socket.read(exactly: try FrameWire.bodyLength(prefix: try socket.read(exactly: 4)))
}

let options = Options.parse(CommandLine.arguments)
let encoder = JSONEncoder()
encoder.keyEncodingStrategy = .convertToSnakeCase
encoder.outputFormatting = [.sortedKeys]
let summaries: [Summary] =
  switch options.mode {
  case "hopd": [try HopdBench.frames(options)]
  case "tiles": [try PairBench.tiles(options)]
  default: [try PairBench.frames(options), try PairBench.tiles(options)]
  }
summaries.forEach { summary in
  print(String(decoding: (try? encoder.encode(summary)) ?? Data(), as: UTF8.self))
}
