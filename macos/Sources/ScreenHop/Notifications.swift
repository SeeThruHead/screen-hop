import Foundation
import HopWire
import UserNotifications

final class WakeupNotifications: NSObject, UNUserNotificationCenterDelegate, @unchecked Sendable {
  static let category = "screen-hop.wakeup"
  static let showAction = "show"

  private let clicked: @Sendable (WakeupForApp) -> Void
  private let center: UNUserNotificationCenter?

  init(clicked: @escaping @Sendable (WakeupForApp) -> Void) {
    self.clicked = clicked
    self.center = Bundle.main.bundleIdentifier == nil ? nil : UNUserNotificationCenter.current()
    super.init()
    center?.delegate = self
    center?.setNotificationCategories([
      UNNotificationCategory(
        identifier: WakeupNotifications.category,
        actions: [UNNotificationAction(identifier: WakeupNotifications.showAction, title: "Show", options: [.foreground])],
        intentIdentifiers: [])
    ])
  }

  func permission(_ answer: @escaping @Sendable (NotificationPermission) -> Void) {
    guard let center else { return answer(.unavailable) }
    center.getNotificationSettings { settings in
      answer(WakeupNotifications.permission(settings.authorizationStatus))
    }
  }

  func ask(_ answer: @escaping @Sendable (NotificationPermission) -> Void) {
    guard let center else { return answer(.unavailable) }
    center.requestAuthorization(options: [.alert, .sound]) { granted, _ in
      answer(granted ? .allowed : .denied)
    }
  }

  func post(_ wakeup: WakeupForApp) {
    let content = UNMutableNotificationContent()
    content.title = "\(wakeup.from) needs you"
    content.body = wakeup.text
    content.sound = .default
    content.categoryIdentifier = WakeupNotifications.category
    content.userInfo = ["from": wakeup.from, "id": wakeup.id, "text": wakeup.text]
    center?.add(UNNotificationRequest(identifier: "\(wakeup.from).\(wakeup.id)", content: content, trigger: nil))
  }

  static func permission(_ status: UNAuthorizationStatus) -> NotificationPermission {
    switch status {
    case .authorized, .provisional: .allowed
    case .denied: .denied
    default: .unknown
    }
  }

  func userNotificationCenter(
    _ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse,
    withCompletionHandler completionHandler: @escaping () -> Void
  ) {
    let info = response.notification.request.content.userInfo
    let wakeup = (info["from"] as? String).flatMap { from in
      (info["id"] as? String).map { WakeupForApp(from: from, id: $0, text: info["text"] as? String ?? "") }
    }
    let opened = response.actionIdentifier == UNNotificationDefaultActionIdentifier
      || response.actionIdentifier == WakeupNotifications.showAction
    if opened { wakeup.map(clicked) }
    completionHandler()
  }

  func userNotificationCenter(
    _ center: UNUserNotificationCenter, willPresent notification: UNNotification,
    withCompletionHandler completionHandler: @escaping (UNNotificationPresentationOptions) -> Void
  ) {
    completionHandler([.banner, .sound])
  }
}
