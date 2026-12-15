import AppKit

enum Launch {
  private static let rememberedKey = "launchArguments"

  static func arguments(given: [String]) -> [String] {
    guard given.count > 1 else {
      let remembered = UserDefaults.standard.stringArray(forKey: rememberedKey) ?? []
      return given + remembered
    }
    UserDefaults.standard.set(Array(given.dropFirst()), forKey: rememberedKey)
    return given
  }

  static func anotherCopyIsRunning() -> Bool {
    let me = NSRunningApplication.current
    guard let bundle = me.bundleIdentifier else { return false }
    return NSRunningApplication.runningApplications(withBundleIdentifier: bundle)
      .contains { $0.processIdentifier != me.processIdentifier && !$0.isTerminated }
  }
}
