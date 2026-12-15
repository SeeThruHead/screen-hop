import AppKit
import HopHost
import HopLink
import HopViewer
import HopWire

struct LaunchOptions {
  let paths: HopPaths
  let view: String?
  let host: Bool
  let target: CaptureTarget
  let notifications: Bool
  let backAfterSeconds: Double?

  static func parse(_ arguments: Arguments) -> LaunchOptions {
    LaunchOptions(
      paths: HopPaths.resolve(stateDirectory: arguments.string("state-dir")),
      view: arguments.string("view"),
      host: arguments.flags.contains("host"),
      target: CaptureTarget.parse(arguments.string("display") ?? configuredDisplay()),
      notifications: !arguments.flags.contains("no-notifications"),
      backAfterSeconds: arguments.string("back-after").flatMap(Double.init))
  }

  static func configuredDisplay() -> String? {
    let file = FileManager.default.homeDirectoryForCurrentUser
      .appendingPathComponent(".config/screen-hop/display")
    return try? String(contentsOf: file, encoding: .utf8)
  }
}

enum AppLog {
  static func line(_ text: String) {
    let stamp = ISO8601DateFormatter().string(from: Date())
    FileHandle.standardOutput.write(Data("\(stamp) \(text)\n".utf8))
  }
}

@MainActor
final class AppRuntime: NSObject, NSApplicationDelegate, NSMenuDelegate {
  private let options: LaunchOptions
  private let statusItem = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
  private var state = AppState.initial
  private var viewers: [String: ViewerSession] = [:]
  private var host: ScreenHost?
  private var notifications: WakeupNotifications?
  private let background = DispatchQueue(label: "screen-hop.control", qos: .utility)
  private let steering = DispatchQueue(label: "screen-hop.steer", qos: .userInitiated)

  init(options: LaunchOptions) {
    self.options = options
    super.init()
  }

  func applicationDidFinishLaunching(_ notification: Notification) {
    let menu = NSMenu()
    menu.delegate = self
    statusItem.menu = menu
    render()
    notifications = WakeupNotifications { [weak self] wakeup in
      Task { @MainActor in self?.clicked(wakeup) }
    }
    if options.notifications { refreshPermission() }
    Timer.scheduledTimer(withTimeInterval: 1, repeats: true) { [weak self] _ in
      Task { @MainActor in self?.poll() }
    }
    poll()
    options.view.map { show($0, openedAtMicros: HostClock.nowMicros()) }
    options.view.flatMap { peer in options.backAfterSeconds.map { (peer, $0) } }.map(scheduleBack)
    if options.host { perform(.startHosting) }
    waitForSteer()
  }

  private func scheduleBack(peer: String, after seconds: Double) {
    DispatchQueue.main.asyncAfter(deadline: .now() + seconds) { [weak self] in
      self?.viewers[peer]?.back()
    }
  }

  func applicationWillTerminate(_ notification: Notification) {
    host?.stop()
  }

  func dispatch(_ action: AppAction) {
    let next = state.reduce(action)
    AppState.transition(from: state, to: next).map(AppLog.line)
    state = next
    render()
  }

  func menuNeedsUpdate(_ menu: NSMenu) {
    menu.removeAllItems()
    state.menu.map(item).forEach(menu.addItem)
  }

  private func render() {
    statusItem.button?.title = state.statusTitle
  }

  private func item(_ entry: MenuEntry) -> NSMenuItem {
    switch entry {
    case .separator:
      return .separator()
    case .text(let text):
      let item = NSMenuItem(title: text, action: nil, keyEquivalent: "")
      item.isEnabled = false
      return item
    case .action(let title, let command):
      let item = NSMenuItem(title: title, action: #selector(choose(_:)), keyEquivalent: "")
      item.target = self
      item.representedObject = CommandBox(command)
      return item
    }
  }

  @objc private func choose(_ sender: NSMenuItem) {
    (sender.representedObject as? CommandBox).map { perform($0.command) }
  }

  private func perform(_ command: Command) {
    switch command {
    case .show(let peer): show(peer, openedAtMicros: HostClock.nowMicros())
    case .startHosting: startHosting()
    case .stopHosting: stopHosting()
    case .allowNotifications: askPermission()
    case .quit: NSApp.terminate(nil)
    }
  }

  private func poll() {
    let path = options.paths.control
    let takesWakeups = state.takesWakeups
    background.async { [weak self] in
      let daemon: Daemon =
        switch Result(catching: { try Control.status(at: path) }) {
        case .success(let status): .up(status)
        case .failure(let error): .down("\(error)")
        }
      let wakeups = takesWakeups ? AppRuntime.takeWakeups(at: path) : []
      Task { @MainActor in
        self?.dispatch(.daemon(daemon))
        wakeups.forEach { wakeup in
          AppLog.line("wake-up from \(wakeup.from): \(wakeup.text)")
          self?.notifications?.post(wakeup)
        }
      }
    }
  }

  nonisolated static func takeWakeups(at path: String) -> [WakeupForApp] {
    guard case .wakeups(let wakeups) = try? Control.ask(.takeWakeups, at: path) else { return [] }
    return wakeups
  }

  private func refreshPermission() {
    notifications?.permission { permission in
      Task { @MainActor [weak self] in self?.dispatch(.notifications(permission)) }
    }
  }

  private func askPermission() {
    notifications?.ask { permission in
      Task { @MainActor [weak self] in self?.dispatch(.notifications(permission)) }
    }
  }

  private func clicked(_ wakeup: WakeupForApp) {
    let clickedAt = HostClock.nowMicros()
    AppLog.line("clicked wake-up from \(wakeup.from)")
    report(.clicked(from: wakeup.from, id: wakeup.id))
    show(wakeup.from, openedAtMicros: clickedAt)
  }

  @discardableResult
  private func show(_ peer: String, openedAtMicros: UInt64) -> Bool {
    switch Result(catching: { try viewers[peer] ?? makeViewer(peer) }) {
    case .success(let viewer):
      viewers[peer] = viewer
      dispatch(.viewing(peer))
      viewer.open(openedAtMicros: openedAtMicros)
      return true
    case .failure(let error):
      AppLog.line("viewer for \(peer) failed: \(error)")
      return false
    }
  }

  private func waitForSteer() {
    let path = options.paths.control
    steering.async { [weak self] in
      let waited = Result { try Control.waitForSteer(at: path) }
      Task { @MainActor in self?.steerArrived(waited) }
    }
  }

  private func steerArrived(_ waited: Result<SteerForApp?, Error>) {
    switch waited {
    case .success(let steer):
      steer.map(steered)
      waitForSteer()
    case .failure:
      DispatchQueue.main.asyncAfter(deadline: .now() + 1) { [weak self] in self?.waitForSteer() }
    }
  }

  private func steered(_ steer: SteerForApp) {
    let (outcome, detail) = perform(steer.hop)
    AppLog.line("hop \(steer.action) \(steer.machine ?? ""): \(outcome.rawValue)")
    report(.steered(id: steer.id, outcome: outcome, detail: detail))
  }

  private func perform(_ hop: SteerForApp.Hop) -> (SteerOutcomeForApp, String?) {
    switch hop {
    case .to(let machine):
      let opened = show(machine, openedAtMicros: HostClock.nowMicros())
      return opened ? (.shown, nil) : (.failed, "the viewer of \(machine) could not open")
    case .back:
      guard let peer = state.viewing, let viewer = viewers[peer] else { return (.nothingToGoBackTo, nil) }
      viewer.back()
      return (.wentBack, nil)
    case .unknown(let action):
      return (.failed, "this app does not know the hop action \(action)")
    }
  }

  private func makeViewer(_ peer: String) throws -> ViewerSession {
    try ViewerSession(peer: peer, paths: options.paths) { [weak self] report in
      Task { @MainActor in self?.viewerReported(report) }
    }
  }

  private func viewerReported(_ viewerReport: ViewerReport) {
    switch viewerReport {
    case .firstPicture(let peer, let micros):
      AppLog.line("view_shown \(peer) \(micros) µs")
      report(.viewShown(peer: peer, openToPictureMicros: micros))
    case .back(let micros, let returned):
      AppLog.line("back_done \(micros) µs returned=\(returned)")
      dispatch(.viewing(nil))
      report(.backDone(backMicros: micros, returned: returned))
    case .link(let peer, let link):
      AppLog.line("link to \(peer): up=\(link.up) pixels=\(link.pixels) input=\(link.input)")
    case .log(let text):
      AppLog.line(text)
    }
  }

  private func report(_ request: ControlRequest) {
    let path = options.paths.control
    background.async { _ = try? Control.ask(request, at: path) }
  }

  private func startHosting() {
    let host = ScreenHost(paths: options.paths, target: options.target) { AppLog.line($0) }
    self.host = host
    dispatch(.hosting(.starting))
    let path = options.paths.control
    Task { @MainActor in
      let fresh = await Task.detached { try? Control.status(at: path) }.value
      fresh.map { dispatch(.daemon(.up($0))) }
      let inbound = state.inputAgreedInbound
      AppLog.line("hosting with input \(inbound ? "agreed inbound" : "not agreed")")
      switch await Result(catchingAsync: { try await host.start(inputAgreedInbound: inbound) }) {
      case .success: dispatch(.hosting(.on(options.target == .main ? "main display" : "5K virtual display")))
      case .failure(let error): dispatch(.hosting(.failed("\(error)")))
      }
    }
  }

  private func stopHosting() {
    host?.stop()
    host = nil
    dispatch(.hosting(.off))
  }
}

final class CommandBox: NSObject {
  let command: Command
  init(_ command: Command) { self.command = command }
}

extension Result where Failure == Error {
  init(catchingAsync body: () async throws -> Success) async {
    do { self = .success(try await body()) } catch { self = .failure(error) }
  }
}
