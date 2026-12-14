import AppKit
import HopLink
import HopWire

public enum ViewerReport: Sendable {
  case firstPicture(peer: String, openToPictureMicros: UInt64)
  case back(backMicros: UInt64, returned: Bool)
  case link(peer: String, LinkState)
  case log(String)
}

struct ViewerState: Sendable {
  let frame: FrameSize
  let link: LinkState
  let held: Held
  let nextMarker: UInt64
  let lastMarkedMoveMicros: UInt64
  let openedAtMicros: UInt64
  let pictured: Bool

  static func opened(at micros: UInt64) -> ViewerState {
    ViewerState(
      frame: .none, link: .down, held: Held(), nextMarker: 1, lastMarkedMoveMicros: 0, openedAtMicros: micros,
      pictured: false)
  }

  func with(
    frame: FrameSize? = nil, link: LinkState? = nil, held: Held? = nil, nextMarker: UInt64? = nil,
    lastMarkedMoveMicros: UInt64? = nil, openedAtMicros: UInt64? = nil, pictured: Bool? = nil
  ) -> ViewerState {
    ViewerState(
      frame: frame ?? self.frame, link: link ?? self.link, held: held ?? self.held, nextMarker: nextMarker ?? self.nextMarker,
      lastMarkedMoveMicros: lastMarkedMoveMicros ?? self.lastMarkedMoveMicros,
      openedAtMicros: openedAtMicros ?? self.openedAtMicros, pictured: pictured ?? self.pictured)
  }

  static let markedMoveEveryMicros: UInt64 = 250_000

  func marking(_ kind: InputKind, nowMicros: UInt64) -> (ViewerState, LocalInput) {
    let held = held.after(kind)
    let due: Bool =
      switch kind {
      case .move: nowMicros - lastMarkedMoveMicros >= ViewerState.markedMoveEveryMicros
      case .scroll: false
      case .button, .key: true
      }
    guard due else { return (with(held: held), LocalInput(marker: nil, kind: kind)) }
    let isMove = if case .move = kind { true } else { false }
    let next = with(
      held: held, nextMarker: nextMarker + 1, lastMarkedMoveMicros: isMove ? nowMicros : lastMarkedMoveMicros)
    return (next, LocalInput(marker: Marker(rawValue: nextMarker), kind: kind))
  }
}

@MainActor
public final class ViewerSession: NSObject, NSWindowDelegate {
  public let peer: String
  private let paths: HopPaths
  private let report: @Sendable (ViewerReport) -> Void
  private let state: Guarded<ViewerState>
  private let renderer: TileRenderer
  private let attachment: Attachment
  private var window: NSWindow?
  private var previous: NSRunningApplication?
  private var backObserver: NSObjectProtocol?

  public init(peer: String, paths: HopPaths, report: @escaping @Sendable (ViewerReport) -> Void) throws {
    self.peer = peer
    self.paths = paths
    self.report = report
    let state = Guarded(ViewerState.opened(at: HostClock.nowMicros()))
    let renderer = try TileRenderer()
    self.state = state
    self.renderer = renderer
    self.attachment = Attachment(path: paths.frames, role: .viewer(peer: peer)) { event in
      ViewerSession.handle(event, peer: peer, state: state, renderer: renderer, report: report)
    }
    super.init()
  }

  public func open(openedAtMicros: UInt64) {
    previous = ViewerSession.frontmostOther()
    report(.log("viewer of \(peer) coming forward; back returns to \(previous?.localizedName ?? "nothing")"))
    DispatchQueue.main.asyncAfter(deadline: .now() + 1) { [report] in
      report(.log("viewer active: \(NSApp.isActive)"))
    }
    state.replace { $0.with(openedAtMicros: openedAtMicros, pictured: false) }
    let window = self.window ?? makeWindow()
    self.window = window
    NSApp.unhide(nil)
    NSApp.activate(ignoringOtherApps: true)
    window.makeKeyAndOrderFront(nil)
    if !window.styleMask.contains(.fullScreen) { window.toggleFullScreen(nil) }
    if attachment.connection == nil { attachment.start() }
    let alreadyPictured = state.update { current in (current.with(pictured: current.frame != .none), current.frame != .none) }
    if alreadyPictured {
      report(.firstPicture(peer: peer, openToPictureMicros: HostClock.nowMicros() - openedAtMicros))
    }
  }

  public func back() {
    releaseHeld()
    let started = HostClock.nowMicros()
    let previousApp = PreviousApp.of(previous)
    let steps = BackPlan.steps(previous: previousApp)
    steps.forEach { perform($0, startedAt: started) }
    report(.log("back from \(peer): previous \(previous?.localizedName ?? "nothing") was \(previousApp), steps \(steps)"))
    guard !steps.contains(.activatePrevious) else { return }
    report(.back(backMicros: HostClock.nowMicros() - started, returned: previousApp == .active))
  }

  private func perform(_ step: BackStep, startedAt: UInt64) {
    switch step {
    case .leaveViewer:
      NSApp.hide(nil)
    case .activatePrevious:
      previous.map { app in
        watchActivation(of: app, startedAt: startedAt)
        NSApp.yieldActivation(to: app)
        app.activate()
      }
    }
  }

  public func close() {
    releaseHeld()
    attachment.stop()
    window?.delegate = nil
    window?.close()
    window = nil
  }

  public func windowDidResignKey(_ notification: Notification) {
    releaseHeld()
  }

  public func windowWillClose(_ notification: Notification) {
    releaseHeld()
    attachment.stop()
    window = nil
  }

  static func frontmostOther() -> NSRunningApplication? {
    NSWorkspace.shared.frontmostApplication.flatMap { $0.processIdentifier == getpid() ? nil : $0 }
  }

  private func watchActivation(of app: NSRunningApplication, startedAt: UInt64) {
    backObserver.map(NSWorkspace.shared.notificationCenter.removeObserver)
    let pid = app.processIdentifier
    let report = self.report
    let finished = Guarded(false)
    let finish: @Sendable (Bool) -> Void = { returned in
      let first = finished.update { (true, !$0) }
      if first { report(.back(backMicros: HostClock.nowMicros() - startedAt, returned: returned)) }
    }
    backObserver = NSWorkspace.shared.notificationCenter.addObserver(
      forName: NSWorkspace.didActivateApplicationNotification, object: nil, queue: .main
    ) { note in
      let activated = note.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication
      if activated?.processIdentifier == pid { finish(true) }
    }
    DispatchQueue.main.asyncAfter(deadline: .now() + 2) { finish(false) }
  }

  private func makeWindow() -> NSWindow {
    let screen = NSScreen.main?.frame ?? CGRect(x: 0, y: 0, width: 1440, height: 900)
    let window = NSWindow(
      contentRect: screen, styleMask: [.titled, .closable, .resizable, .fullSizeContentView], backing: .buffered,
      defer: false)
    window.title = "screen-hop: \(peer)"
    window.titlebarAppearsTransparent = true
    window.titleVisibility = .hidden
    window.collectionBehavior = [.fullScreenPrimary, .managed]
    window.acceptsMouseMovedEvents = true
    window.isReleasedWhenClosed = false
    window.backgroundColor = .black
    window.delegate = self
    let state = self.state
    let view = ViewerView(renderer: renderer, frameSize: { state.read().frame }) { [weak self] gesture in
      self?.handle(gesture)
    }
    window.contentView = view
    window.addTitlebarAccessoryViewController(backButton())
    window.makeFirstResponder(view)
    return window
  }

  private func backButton() -> NSTitlebarAccessoryViewController {
    let button = NSButton(title: "Back  ⌃⌥⌘B", target: self, action: #selector(backPressed))
    button.bezelStyle = .accessoryBarAction
    let controller = NSTitlebarAccessoryViewController()
    controller.view = button
    controller.layoutAttribute = .trailing
    return controller
  }

  @objc private func backPressed() {
    back()
  }

  private func handle(_ gesture: ViewerGesture) {
    switch gesture {
    case .back:
      back()
    case .input(let kind):
      let input = state.update { $0.marking(kind, nowMicros: HostClock.nowMicros()) }
      attachment.send(input)
    }
  }

  private func releaseHeld() {
    let releases = state.update { current in (current.with(held: Held()), current.held.releases) }
    releases.forEach { attachment.send(LocalInput(marker: nil, kind: $0)) }
  }

  nonisolated static func handle(
    _ event: AttachmentEvent, peer: String, state: Guarded<ViewerState>, renderer: TileRenderer,
    report: @Sendable (ViewerReport) -> Void
  ) {
    switch event {
    case .message(.tiles(let batch)):
      renderer.show(batch)
      let firstPicture = state.update { current -> (ViewerState, UInt64?) in
        let size = FrameSize(width: batch.width, height: batch.height)
        guard !current.pictured else { return (current.with(frame: size), nil) }
        return (current.with(frame: size, pictured: true), HostClock.nowMicros() - current.openedAtMicros)
      }
      firstPicture.map { report(.firstPicture(peer: peer, openToPictureMicros: $0)) }
    case .message(.link(let link)):
      state.replace { $0.with(link: link) }
      report(.link(peer: peer, link))
    case .message:
      return
    case .attached:
      report(.log("viewer of \(peer) attached to hopd"))
    case .refused(let reason):
      report(.log("viewer of \(peer) refused: \(reason)"))
    case .detached(let reason, let retry):
      report(.log("viewer of \(peer) detached (\(reason)), retrying in \(retry) s"))
    }
  }
}
