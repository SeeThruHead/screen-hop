import Foundation
import HopLink
import HopWire

public final class ScreenHost: @unchecked Sendable {
  public let target: CaptureTarget
  private let log: @Sendable (String) -> Void
  private let ledger = Guarded(MarkerLedger())
  private let injector = Guarded<Injector?>(nil)
  private let attachment: Attachment
  private let capture: Guarded<ScreenCapture?> = Guarded(nil)

  public init(paths: HopPaths, target: CaptureTarget, log: @escaping @Sendable (String) -> Void) {
    self.target = target
    self.log = log
    let injector = self.injector
    let ledger = self.ledger
    let capture = self.capture
    self.attachment = Attachment(path: paths.frames, role: .capture) { event in
      if let wanted = CaptureDemand.framesWanted(after: event) { capture.read()?.follow(framesWanted: wanted) }
      ScreenHost.handle(event, injector: injector, ledger: ledger, log: log)
    }
  }

  @MainActor
  public func start(inputAgreedInbound: Bool) async throws {
    let capture = try await ScreenCapture.prepare(
      target: target, attachment: attachment, ledger: ledger, showsCursor: !inputAgreedInbound
    ) { [log] event in
      log("capture \(event)")
    }
    self.capture.replace { _ in capture }
    let geometry = capture.geometry
    let made = Injector.make(
      geometry: geometry, accessibilityTrusted: Injector.accessibilityTrusted, inputAgreedInbound: inputAgreedInbound)
    injector.replace { _ in made }
    attachment.start()
    log(
      "host ready on \(geometry.frameWidth)x\(geometry.frameHeight), capturing while hopd wants frames, input injection \(made == nil ? "off" : "on")"
    )
  }

  public func stop() {
    injector.read()?.releaseAll()
    attachment.stop()
    capture.read()?.stop(releasingDisplay: true)
  }

  static func handle(
    _ event: AttachmentEvent, injector: Guarded<Injector?>, ledger: Guarded<MarkerLedger>,
    log: @Sendable (String) -> Void
  ) {
    switch event {
    case .message(.input(let input)):
      guard let injector = injector.read() else { return }
      injector.inject(input.kind)
      if let marker = input.marker {
        ledger.replace { $0.injected(marker, atMicros: HostClock.nowMicros()) }
      }
    case .message(.demand(let wanted)):
      log("hopd \(wanted ? "wants" : "no longer wants") frames")
    case .message:
      return
    case .attached(let welcome):
      log("capture attached to hopd (frame socket \(welcome.version))")
    case .refused(let reason):
      log("capture refused: \(reason)")
    case .detached(let reason, let retry):
      injector.read()?.releaseAll()
      log("capture detached (\(reason)), retrying in \(retry) s")
    }
  }
}
