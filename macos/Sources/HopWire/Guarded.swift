import Foundation

public final class Guarded<Value>: @unchecked Sendable {
  private let lock = NSLock()
  private var value: Value

  public init(_ value: Value) {
    self.value = value
  }

  public func read() -> Value {
    lock.withLock { value }
  }

  @discardableResult
  public func update<Result>(_ change: (Value) -> (Value, Result)) -> Result {
    lock.withLock {
      let (next, result) = change(value)
      value = next
      return result
    }
  }

  public func replace(_ change: (Value) -> Value) {
    lock.withLock { value = change(value) }
  }
}

public struct Mailbox<Item>: Sendable where Item: Sendable {
  public let newest: Item?
  public let sending: Bool

  public init(newest: Item? = nil, sending: Bool = false) {
    self.newest = newest
    self.sending = sending
  }

  public func offered(_ item: Item) -> (Mailbox, startSender: Bool) {
    (Mailbox(newest: item, sending: true), !sending)
  }

  public func taken() -> (Mailbox, Item?) {
    guard let newest else { return (Mailbox(newest: nil, sending: false), nil) }
    return (Mailbox(newest: nil, sending: true), newest)
  }
}
