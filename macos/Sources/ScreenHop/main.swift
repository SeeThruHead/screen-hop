import AppKit
import HopLink

let launch = LaunchOptions.parse(Arguments.parse(CommandLine.arguments))
let application = NSApplication.shared
let runtime = MainActor.assumeIsolated { AppRuntime(options: launch) }
application.setActivationPolicy(.accessory)
application.delegate = runtime
application.run()
