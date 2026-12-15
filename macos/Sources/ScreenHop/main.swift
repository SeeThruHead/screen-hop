import AppKit
import HopLink

guard !Launch.anotherCopyIsRunning() else { exit(0) }
let launch = LaunchOptions.parse(Arguments.parse(Launch.arguments(given: CommandLine.arguments)))
let application = NSApplication.shared
let runtime = MainActor.assumeIsolated { AppRuntime(options: launch) }
application.setActivationPolicy(.accessory)
application.delegate = runtime
application.run()
