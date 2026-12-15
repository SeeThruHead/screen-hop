import CVirtualDisplay
import CoreGraphics
import CoreMedia
import CoreVideo
import Foundation
import HopLink
import HopWire
import ScreenCaptureKit

public enum CaptureTarget: Equatable, Sendable {
  case virtual(width: Int, height: Int, refreshRate: Double, hiDPI: Bool, mirrorsPhysical: Bool)
  case main

  public static let fiveK = CaptureTarget.virtual(
    width: 5120, height: 2880, refreshRate: 60, hiDPI: true, mirrorsPhysical: false)

  public static func parse(_ text: String?) -> CaptureTarget {
    guard let text = text?.trimmingCharacters(in: .whitespacesAndNewlines), !text.isEmpty else { return .fiveK }
    guard text != "main" else { return .main }
    return sized(text) ?? .fiveK
  }

  private static func sized(_ text: String) -> CaptureTarget? {
    let sizeAndRate = text.lowercased().split(separator: "@")
    let sides = sizeAndRate.first.map { $0.split(separator: "x").compactMap { Int($0) } } ?? []
    guard sides.count == 2, let width = sides.first, let height = sides.last else { return nil }
    guard (640...8192).contains(width), (480...8192).contains(height) else { return nil }
    let rate = sizeAndRate.dropFirst().first.flatMap { Double($0) } ?? 60
    return .virtual(width: width, height: height, refreshRate: rate, hiDPI: false, mirrorsPhysical: true)
  }
}

public enum CaptureError: Error, CustomStringConvertible {
  case noVirtualDisplay
  case displayNeverAppeared(CGDirectDisplayID)

  public var description: String {
    switch self {
    case .noVirtualDisplay: "macOS would not create the virtual display"
    case .displayNeverAppeared(let id): "display \(id) never appeared to ScreenCaptureKit"
    }
  }
}

public enum CaptureEvent: Sendable {
  case started(width: Int, height: Int)
  case paused
  case stopped(String)
}

struct Captured: @unchecked Sendable {
  let buffer: CVPixelBuffer
  let header: FrameHeader
  let capturedAtMicros: UInt64
}

struct StreamSource: @unchecked Sendable {
  let filter: SCContentFilter
  let configuration: SCStreamConfiguration
}

public final class ScreenCapture: NSObject, SCStreamOutput, SCStreamDelegate, @unchecked Sendable {
  public let target: CaptureTarget
  public let geometry: DisplayGeometry
  private let source: StreamSource
  private let attachment: Attachment
  private let ledger: Guarded<MarkerLedger>
  private let events: @Sendable (CaptureEvent) -> Void
  private let captureQueue = DispatchQueue(label: "screen-hop.capture", qos: .userInteractive)
  private let sendQueue = DispatchQueue(label: "screen-hop.send", qos: .userInteractive)
  private let mailbox = Guarded(Mailbox<Captured>())
  private let seq = Guarded<UInt64>(0)
  private let streamSwitch = Guarded(StreamSwitch.idle)
  private let running = Guarded<SCStream?>(nil)

  init(
    target: CaptureTarget, geometry: DisplayGeometry, source: StreamSource, attachment: Attachment,
    ledger: Guarded<MarkerLedger>, events: @escaping @Sendable (CaptureEvent) -> Void
  ) {
    self.target = target
    self.geometry = geometry
    self.source = source
    self.attachment = attachment
    self.ledger = ledger
    self.events = events
  }

  @MainActor
  public static func prepare(
    target: CaptureTarget, attachment: Attachment, ledger: Guarded<MarkerLedger>, showsCursor: Bool,
    events: @escaping @Sendable (CaptureEvent) -> Void
  ) async throws -> ScreenCapture {
    let display = try display(for: target)
    let screen = try await shareable(display, attemptsLeft: 60)
    let size = pixelSize(of: display)
    let source = StreamSource(
      filter: SCContentFilter(display: screen, excludingWindows: []),
      configuration: configuration(width: size.width, height: size.height, showsCursor: showsCursor))
    let geometry = DisplayGeometry(frameWidth: size.width, frameHeight: size.height, bounds: CGDisplayBounds(display))
    return ScreenCapture(
      target: target, geometry: geometry, source: source, attachment: attachment, ledger: ledger, events: events)
  }

  public func follow(framesWanted: Bool) {
    apply(.framesWanted(framesWanted))
  }

  private func apply(_ event: StreamEvent) {
    guard let effect = streamSwitch.update({ $0.step(event) }) else { return }
    perform(effect)
  }

  private func perform(_ effect: StreamEffect) {
    switch effect {
    case .start: startStream()
    case .stop: stopStream()
    }
  }

  private func startStream() {
    let stream = SCStream(filter: source.filter, configuration: source.configuration, delegate: self)
    switch Result(catching: { try stream.addStreamOutput(self, type: .screen, sampleHandlerQueue: captureQueue) }) {
    case .success:
      running.replace { _ in stream }
      stream.startCapture { error in self.started(stream, error: error) }
    case .failure(let error):
      events(.stopped("\(error)"))
      apply(.failed)
    }
  }

  private func started(_ stream: SCStream, error: Error?) {
    guard let error else {
      events(.started(width: geometry.frameWidth, height: geometry.frameHeight))
      apply(.started)
      return
    }
    forget(stream)
    events(.stopped("\(error)"))
    apply(.failed)
  }

  private func stopStream() {
    guard let stream = running.update({ (nil, $0) }) else { return apply(.stopped) }
    stream.stopCapture { _ in
      self.events(.paused)
      self.apply(.stopped)
    }
  }

  @discardableResult
  private func forget(_ stream: SCStream) -> Bool {
    running.update { current in current === stream ? (nil, true) : (current, false) }
  }

  public static func display(for target: CaptureTarget) throws -> CGDirectDisplayID {
    switch target {
    case .main:
      return CGMainDisplayID()
    case .virtual(let width, let height, let rate, let hiDPI, let mirrorsPhysical):
      let id = hop_virtual_display_create(
        UInt32(width), UInt32(height), rate, hiDPI ? 1 : 0, mirrorsPhysical ? 1 : 0)
      guard id != 0 else { throw CaptureError.noVirtualDisplay }
      return id
    }
  }

  public static func pixelSize(of display: CGDirectDisplayID) -> (width: Int, height: Int) {
    let mode = CGDisplayCopyDisplayMode(display)
    return (mode?.pixelWidth ?? Int(CGDisplayPixelsWide(display)), mode?.pixelHeight ?? Int(CGDisplayPixelsHigh(display)))
  }

  public func stop(releasingDisplay: Bool) {
    streamSwitch.replace { _ in .idle }
    running.update { stream in (nil, stream) }?.stopCapture(completionHandler: nil)
    if releasingDisplay, case .virtual = target { hop_virtual_display_release() }
  }

  static func configuration(width: Int, height: Int, showsCursor: Bool) -> SCStreamConfiguration {
    let configuration = SCStreamConfiguration()
    configuration.width = width
    configuration.height = height
    configuration.pixelFormat = kCVPixelFormatType_32BGRA
    configuration.colorSpaceName = CGColorSpace.sRGB
    configuration.showsCursor = showsCursor
    configuration.minimumFrameInterval = CMTime(value: 1, timescale: 120)
    configuration.queueDepth = 5
    return configuration
  }

  static func shareable(_ display: CGDirectDisplayID, attemptsLeft: Int) async throws -> SCDisplay {
    let content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)
    if let screen = content.displays.first(where: { $0.displayID == display }) { return screen }
    guard attemptsLeft > 0 else { throw CaptureError.displayNeverAppeared(display) }
    try await Task.sleep(nanoseconds: 50_000_000)
    return try await shareable(display, attemptsLeft: attemptsLeft - 1)
  }

  public func stream(_ stream: SCStream, didStopWithError error: Error) {
    guard forget(stream) else { return }
    events(.stopped("\(error)"))
    apply(.failed)
  }

  public func stream(_ stream: SCStream, didOutputSampleBuffer sample: CMSampleBuffer, of type: SCStreamOutputType) {
    guard type == .screen, let frame = SampleFrame(sample), let buffer = sample.imageBuffer else { return }
    let capturedAt = frame.displayMicros ?? HostClock.nowMicros()
    let marker = ledger.update { ledger in
      let next = ledger.framed(capturedAtMicros: capturedAt)
      return (next, next.echoing)
    }
    let number = seq.update { ($0 + 1, $0 + 1) }
    let header = FrameHeader(
      seq: number, ageMicros: 0, echoesMarker: marker,
      width: CVPixelBufferGetWidth(buffer), height: CVPixelBufferGetHeight(buffer),
      stride: CVPixelBufferGetBytesPerRow(buffer))
    offer(Captured(buffer: buffer, header: header, capturedAtMicros: capturedAt))
  }

  private func offer(_ captured: Captured) {
    let startSender = mailbox.update { $0.offered(captured) }
    guard startSender else { return }
    sendQueue.async { self.drain() }
  }

  private func drain() {
    guard let captured = mailbox.update({ $0.taken() }) else { return }
    send(captured)
    sendQueue.async { self.drain() }
  }

  private func send(_ captured: Captured) {
    guard let connection = attachment.connection else { return }
    let buffer = captured.buffer
    guard CVPixelBufferLockBaseAddress(buffer, .readOnly) == kCVReturnSuccess else { return }
    defer { CVPixelBufferUnlockBaseAddress(buffer, .readOnly) }
    guard let base = CVPixelBufferGetBaseAddress(buffer) else { return }
    let now = HostClock.nowMicros()
    let header = FrameHeader(
      seq: captured.header.seq, ageMicros: now >= captured.capturedAtMicros ? now - captured.capturedAtMicros : 0,
      echoesMarker: captured.header.echoesMarker, width: captured.header.width,
      height: captured.header.height, stride: captured.header.stride)
    try? connection.sendFrame(header, pixels: UnsafeRawBufferPointer(start: base, count: header.pixelBytes))
  }
}

struct SampleFrame {
  let displayMicros: UInt64?

  init?(_ sample: CMSampleBuffer) {
    let attachments = CMSampleBufferGetSampleAttachmentsArray(sample, createIfNecessary: false) as? [[SCStreamFrameInfo: Any]]
    guard let info = attachments?.first, let raw = info[.status] as? Int else { return nil }
    guard SCFrameStatus(rawValue: raw) == .complete else { return nil }
    displayMicros = (info[.displayTime] as? UInt64).map(HostClock.micros(machTime:))
  }
}
