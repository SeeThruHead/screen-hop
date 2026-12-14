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
    self.attachment = Attachment(path: paths.frames, role: .capture) { event in
      ScreenHost.handle(event, injector: injector, ledger: ledger, log: log)
    }
  }

  @MainActor
  public func start(inputAgreedInbound: Bool) async throws {
    attachment.start()
    let capture = ScreenCapture(target: target, attachment: attachment, ledger: ledger) { [log] event in
      log("capture \(event)")
    }
    self.capture.replace { _ in capture }
    let geometry = try await capture.start(showsCursor: !inputAgreedInbound)
    let made = Injector.make(
      geometry: geometry, accessibilityTrusted: Injector.accessibilityTrusted, inputAgreedInbound: inputAgreedInbound)
    injector.replace { _ in made }
    log("host capturing \(geometry.frameWidth)x\(geometry.frameHeight), input injection \(made == nil ? "off" : "on")")
  }

  public func stop() {
    injector.read()?.releaseAll()
    capture.read()?.stop(releasingDisplay: true)
    attachment.stop()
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
    case .message:
      return
    case .attached:
      log("capture attached to hopd")
    case .refused(let reason):
      log("capture refused: \(reason)")
    case .detached(let reason, let retry):
      injector.read()?.releaseAll()
      log("capture detached (\(reason)), retrying in \(retry) s")
    }
  }
}
