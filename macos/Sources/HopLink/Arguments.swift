import Foundation

public struct Arguments: Sendable {
  public let command: String?
  public let values: [String: String]
  public let flags: Set<String>

  public static func parse(_ arguments: [String]) -> Arguments {
    let words = Array(arguments.dropFirst())
    let options = words.indices.filter { words[$0].hasPrefix("--") }
    let valued = options.filter { $0 + 1 < words.count && !words[$0 + 1].hasPrefix("--") }
    let values = Dictionary(
      valued.map { (String(words[$0].dropFirst(2)), words[$0 + 1]) }, uniquingKeysWith: { _, last in last })
    let flags = Set(options.filter { !valued.contains($0) }.map { String(words[$0].dropFirst(2)) })
    let consumed = Set(options + valued.map { $0 + 1 })
    return Arguments(command: words.indices.first { !consumed.contains($0) }.map { words[$0] }, values: values, flags: flags)
  }

  public func int(_ key: String, default fallback: Int) -> Int {
    values[key].flatMap(Int.init) ?? fallback
  }

  public func double(_ key: String, default fallback: Double) -> Double {
    values[key].flatMap(Double.init) ?? fallback
  }

  public func string(_ key: String) -> String? {
    values[key]
  }
}
