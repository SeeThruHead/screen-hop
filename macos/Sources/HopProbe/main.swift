import Foundation
import HopLink
import HopWire

enum Log {
  static func line(_ event: String, _ fields: [String: Any] = [:]) {
    let object = fields.merging(["event": event, "at_micros": HostClock.nowMicros()]) { _, new in new }
    let data = (try? JSONSerialization.data(withJSONObject: object, options: [.sortedKeys])) ?? Data()
    FileHandle.standardOutput.write(data + Data([0x0A]))
  }

  static func describe(_ kind: InputKind) -> [String: Any] {
    switch kind {
    case .move(let x, let y): ["kind": "move", "x": x, "y": y]
    case .button(let button, let down): ["kind": "button", "button": button.rawValue, "down": down]
    case .scroll(let dx, let dy): ["kind": "scroll", "dx": dx, "dy": dy]
    case .key(let usage, let down, let modifiers):
      ["kind": "key", "code": usage.rawValue, "down": down, "modifiers": modifiers.rawValue]
    }
  }
}

enum Stats {
  static func percentile(_ values: [Double], _ fraction: Double) -> Double {
    let sorted = values.sorted()
    guard !sorted.isEmpty else { return 0 }
    return sorted[min(sorted.count - 1, Int(Double(sorted.count - 1) * fraction))]
  }
}

enum Run {
  static func forSeconds(_ seconds: Double, then finish: @escaping @Sendable () -> Void) -> Never {
    DispatchQueue.main.asyncAfter(deadline: .now() + seconds) {
      finish()
      exit(0)
    }
    dispatchMain()
  }

  static func every(_ interval: Double, on queue: DispatchQueue, _ tick: @escaping @Sendable () -> Void) -> DispatchSourceTimer {
    let timer = DispatchSource.makeTimerSource(queue: queue)
    timer.schedule(deadline: .now(), repeating: interval, leeway: .milliseconds(1))
    timer.setEventHandler(handler: tick)
    timer.resume()
    return timer
  }
}

enum CaptureProbe {
  static func run(_ arguments: Arguments, paths: HopPaths) -> Never {
    let synthetic = Synthetic(width: arguments.int("width", default: 5120), height: arguments.int("height", default: 2880))
    let echo = Guarded<Marker?>(nil)
    let sent = Guarded<UInt64>(0)
    let framesWanted = Guarded(false)
    let attachment = Attachment(path: paths.frames, role: .capture) { event in
      if let wanted = CaptureDemand.framesWanted(after: event) {
        let changed = framesWanted.update { previous in (wanted, previous != wanted) }
        if changed { Log.line("frames_wanted", ["wanted": wanted, "frames_sent": sent.read()]) }
      }
      switch event {
      case .message(.input(let input)):
        Log.line("input", Log.describe(input.kind).merging(["marker": input.marker?.rawValue ?? 0]) { _, new in new })
        if let marker = input.marker { echo.replace { current in max(current ?? marker, marker) } }
      case .message:
        return
      case .attached(let welcome):
        Log.line("attached", ["role": "capture", "tile_width": welcome.tileWidth, "version": welcome.version])
      case .refused(let reason):
        Log.line("refused", ["reason": reason])
      case .detached(let reason, let retry):
        Log.line("detached", ["reason": reason, "retry_in_seconds": retry])
      }
    }
    attachment.start()
    let queue = DispatchQueue(label: "probe.capture", qos: .userInteractive)
    let timer = Run.every(1 / arguments.double("fps", default: 60), on: queue) {
      guard framesWanted.read(), let connection = attachment.connection else { return }
      let seq = sent.read() + 1
      let pixels = synthetic.frame(seq)
      let header = FrameHeader(
        seq: seq, ageMicros: 0, echoesMarker: echo.read(), width: synthetic.width, height: synthetic.height,
        stride: synthetic.width * 4)
      let written = (try? pixels.withUnsafeBytes { try connection.sendFrame(header, pixels: $0) }) != nil
      if written { sent.replace { _ in seq } }
    }
    Run.forSeconds(arguments.double("seconds", default: 10)) {
      timer.cancel()
      Log.line("capture_summary", ["frames_sent": sent.read()])
    }
  }
}

struct ViewStats: Sendable {
  let batches: Int
  let tiles: Int
  let fullBatches: Int
  let verified: Int
  let mismatched: Int
  let echoMillis: [Double]
  let firstPictureMicros: UInt64?
  let lastSeq: UInt64

  static let empty = ViewStats(
    batches: 0, tiles: 0, fullBatches: 0, verified: 0, mismatched: 0, echoMillis: [], firstPictureMicros: nil, lastSeq: 0)

  func adding(_ batch: TileBatch, check: Bool?, echoes: [Double], atMicros: UInt64) -> ViewStats {
    ViewStats(
      batches: batches + 1, tiles: tiles + batch.tiles.count, fullBatches: fullBatches + (batch.full ? 1 : 0),
      verified: verified + (check == true ? 1 : 0), mismatched: mismatched + (check == false ? 1 : 0),
      echoMillis: echoMillis + echoes, firstPictureMicros: firstPictureMicros ?? atMicros, lastSeq: batch.seq)
  }
}

enum ViewProbe {
  static func run(_ arguments: Arguments, paths: HopPaths) -> Never {
    let peer = arguments.string("peer") ?? "mac-mini"
    let synthetic = arguments.flags.contains("verify")
      ? Synthetic(width: arguments.int("width", default: 5120), height: arguments.int("height", default: 2880)) : nil
    let canvas = Guarded(Canvas.blank(width: 0, height: 0))
    let clock = Guarded(EchoClock())
    let stats = Guarded(ViewStats.empty)
    let opened = HostClock.nowMicros()
    let attachment = Attachment(path: paths.frames, role: .viewer(peer: peer)) { event in
      switch event {
      case .message(.tiles(let batch)):
        let now = HostClock.nowMicros()
        let painted = canvas.update { current in
          let next = current.applying(batch)
          return (next, next)
        }
        let echoes = clock.update { $0.echoed(batch.echoesMarker, atMicros: now) }.map { Double($0.1) / 1000 }
        let check = synthetic.flatMap { synthetic in
          batch.seq % 30 == 1 || batch.full ? painted.pixels == synthetic.frame(batch.seq) : nil
        }
        stats.replace { $0.adding(batch, check: check, echoes: echoes, atMicros: now) }
      case .message(.link(let link)):
        Log.line("link", ["up": link.up, "pixels": link.pixels, "input": link.input])
      case .message:
        return
      case .attached:
        Log.line("attached", ["role": "viewer", "peer": peer])
      case .refused(let reason):
        Log.line("refused", ["reason": reason])
      case .detached(let reason, let retry):
        Log.line("detached", ["reason": reason, "retry_in_seconds": retry])
      }
    }
    attachment.start()
    let markers = Guarded<UInt64>(0)
    let queue = DispatchQueue(label: "probe.markers")
    let interval = arguments.double("marker-every", default: 0.25)
    let timer = Run.every(interval, on: queue) {
      let marker = Marker(rawValue: markers.update { ($0 + 1, $0 + 1) })
      let x = Int32(truncatingIfNeeded: marker.rawValue * 7 % 1000)
      clock.replace { $0.sent(marker, atMicros: HostClock.nowMicros()) }
      attachment.send(LocalInput(marker: marker, kind: .move(x: x, y: 10)))
    }
    Run.forSeconds(arguments.double("seconds", default: 10)) {
      timer.cancel()
      let result = stats.read()
      let seconds = arguments.double("seconds", default: 10)
      Log.line(
        "view_summary",
        [
          "peer": peer, "batches": result.batches, "tiles": result.tiles, "full_batches": result.fullBatches,
          "batches_per_second": Double(result.batches) / seconds, "verified_bit_exact": result.verified,
          "mismatched": result.mismatched, "echoes": result.echoMillis.count,
          "input_to_photon_p50_ms": Stats.percentile(result.echoMillis, 0.5),
          "input_to_photon_p95_ms": Stats.percentile(result.echoMillis, 0.95),
          "open_to_first_picture_ms": result.firstPictureMicros.map { Double($0 - opened) / 1000 } ?? -1,
          "last_seq": result.lastSeq, "width": canvas.read().width, "height": canvas.read().height,
        ])
    }
  }
}

enum ControlProbe {
  static func run(_ request: ControlRequest, paths: HopPaths) {
    switch Result(catching: { try Control.ask(request, at: paths.control) }) {
    case .success(let answer): Log.line("answer", ["answer": "\(answer)"])
    case .failure(let error): Log.line("control_failed", ["error": "\(error)"])
    }
  }
}

let arguments = Arguments.parse(CommandLine.arguments)
let paths = HopPaths.resolve(stateDirectory: arguments.string("state-dir"))
switch arguments.command {
case "capture":
  CaptureProbe.run(arguments, paths: paths)
case "view":
  ViewProbe.run(arguments, paths: paths)
case "status":
  ControlProbe.run(.status, paths: paths)
case "take-wakeups":
  ControlProbe.run(.takeWakeups, paths: paths)
default:
  FileHandle.standardError.write(
    Data("usage: hop-probe capture|view|status|take-wakeups [--state-dir D] [--peer P] [--seconds S] [--verify]\n".utf8))
  exit(2)
}
