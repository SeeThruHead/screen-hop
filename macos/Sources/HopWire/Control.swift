import Foundation

public enum ControlRequest: Equatable, Sendable {
  case status
  case takeWakeups
  case clicked(from: String, id: String)
  case viewShown(peer: String, openToPictureMicros: UInt64)
  case backDone(backMicros: UInt64, returned: Bool)

  public var line: [UInt8] {
    Array((try? JSONSerialization.data(withJSONObject: json, options: [.sortedKeys])) ?? Data()) + [0x0A]
  }

  var json: [String: Any] {
    switch self {
    case .status: ["request": "status"]
    case .takeWakeups: ["request": "take_wakeups"]
    case .clicked(let from, let id): ["request": "clicked", "from": from, "id": id]
    case .viewShown(let peer, let micros):
      ["request": "view_shown", "peer": peer, "open_to_picture_micros": micros]
    case .backDone(let micros, let returned):
      ["request": "back_done", "back_micros": micros, "returned": returned]
    }
  }
}

public struct LinkStatus: Codable, Equatable, Sendable {
  public let peer: String
  public let kind: String
  public let address: String
  public let sends: [String]
  public let receives: [String]
  public let sinceMillis: UInt64

  enum CodingKeys: String, CodingKey {
    case peer, kind, address, sends, receives
    case sinceMillis = "since_millis"
  }

  public init(peer: String, kind: String, address: String, sends: [String], receives: [String], sinceMillis: UInt64) {
    self.peer = peer
    self.kind = kind
    self.address = address
    self.sends = sends
    self.receives = receives
    self.sinceMillis = sinceMillis
  }

  public var receivesPixels: Bool { receives.contains("pixels") }
  public var sendsInput: Bool { sends.contains("input") }
}

public struct DaemonStatus: Codable, Equatable, Sendable {
  public let name: String
  public let key: String
  public let listen: String
  public let links: [LinkStatus]

  public init(name: String, key: String, listen: String, links: [LinkStatus]) {
    self.name = name
    self.key = key
    self.listen = listen
    self.links = links
  }
}

public struct WakeupForApp: Codable, Equatable, Sendable {
  public let from: String
  public let id: String
  public let text: String

  public init(from: String, id: String, text: String) {
    self.from = from
    self.id = id
    self.text = text
  }
}

public enum ControlAnswer: Equatable, Sendable {
  case status(DaemonStatus)
  case poked
  case wakeups([WakeupForApp])
  case recorded(known: Bool)

  struct Tag: Decodable { let answer: String }
  struct Wakeups: Decodable { let wakeups: [WakeupForApp] }
  struct Recorded: Decodable { let known: Bool }

  public static func decode(_ line: Data) throws -> ControlAnswer {
    let decoder = JSONDecoder()
    switch try decoder.decode(Tag.self, from: line).answer {
    case "status": return .status(try decoder.decode(DaemonStatus.self, from: line))
    case "poked": return .poked
    case "wakeups": return .wakeups(try decoder.decode(Wakeups.self, from: line).wakeups)
    case "recorded": return .recorded(known: try decoder.decode(Recorded.self, from: line).known)
    case let other: throw ControlError.unknownAnswer(other)
    }
  }
}

public enum ControlError: Error, Equatable {
  case unknownAnswer(String)
  case unexpected(String)
}
