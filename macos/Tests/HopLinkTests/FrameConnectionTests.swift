import Foundation
import HopLink
import HopWire
import Testing

func readBody(_ socket: UnixSocket) throws -> [UInt8] {
  try socket.read(exactly: try FrameWire.bodyLength(prefix: try socket.read(exactly: 4)))
}

@Suite struct FrameConnectionOverASocketPair {
  @Test func helloIsAnsweredByWelcome() async throws {
    let (client, daemon) = try UnixSocket.pair()
    let served = Task.detached {
      let hello = try readBody(daemon)
      try daemon.write(FrameWire.enveloped([0x81, 1, 0, 128, 0, 64, 0]))
      return hello
    }
    let connection = try FrameConnection.attach(client, role: .viewer(peer: "sthdev"))
    #expect(try await served.value == ClientMessage.hello(.viewer(peer: "sthdev")).encoded)
    #expect(connection.welcome.tileWidth == 128 && connection.welcome.tileHeight == 64)
  }

  @Test func aRefusalCarriesItsReason() async throws {
    let (client, daemon) = try UnixSocket.pair()
    let served = Task.detached {
      _ = try readBody(daemon)
      try daemon.write(FrameWire.enveloped([0x8F] + Array("no pixels".utf8)))
    }
    #expect(throws: AttachError.refused("no pixels")) { try FrameConnection.attach(client, role: .capture) }
    try await served.value
  }

  @Test func aStridedFrameArrivesWholeWithItsHeader() async throws {
    let (client, daemon) = try UnixSocket.pair()
    let header = FrameHeader(seq: 5, ageMicros: 7, echoesMarker: nil, width: 2, height: 2, stride: 12)
    let pixels = (0..<24).map { UInt8($0) }
    let served = Task.detached {
      _ = try readBody(daemon)
      try daemon.write(FrameWire.enveloped([0x81, 1, 0, 128, 0, 64, 0]))
      return try readBody(daemon)
    }
    let connection = try FrameConnection.attach(client, role: .capture)
    try pixels.withUnsafeBytes { try connection.sendFrame(header, pixels: $0) }
    #expect(try await served.value == ClientMessage.frame(header, pixels: pixels).encoded)
  }

  @Test func inputFromTheDaemonIsRead() async throws {
    let (client, daemon) = try UnixSocket.pair()
    let input = LocalInput(marker: Marker(rawValue: 3), kind: .move(x: 10, y: 20))
    let served = Task.detached {
      _ = try readBody(daemon)
      try daemon.write(FrameWire.enveloped([0x81, 1, 0, 128, 0, 64, 0]))
      try daemon.write(FrameWire.enveloped(ClientMessage.input(input).encoded))
    }
    let connection = try FrameConnection.attach(client, role: .capture)
    try await served.value
    guard case .input(let received) = try connection.next() else {
      Issue.record("not input")
      return
    }
    #expect(received == input)
  }

  @Test func aVersion2CaptureWantsFramesOnlyBetweenDemands() async throws {
    let (client, daemon) = try UnixSocket.pair()
    let served = Task.detached {
      let hello = try readBody(daemon)
      try daemon.write(FrameWire.enveloped([0x81, 2, 0, 128, 0, 64, 0]))
      try daemon.write(FrameWire.enveloped([0x91, 1]))
      try daemon.write(FrameWire.enveloped([0x91, 0]))
      return hello
    }
    let connection = try FrameConnection.attach(client, role: .capture)
    #expect(try await served.value == [0x01, 2, 0, 1, 0])
    let events = [AttachmentEvent.attached(connection.welcome), .message(try connection.next()), .message(try connection.next())]
    #expect(events.map(CaptureDemand.framesWanted(after:)) == [false, true, false])
  }

  @Test func aVersion1HopdIsSentFramesWithoutAsking() async throws {
    let (client, daemon) = try UnixSocket.pair()
    let served = Task.detached {
      _ = try readBody(daemon)
      try daemon.write(FrameWire.enveloped([0x81, 1, 0, 128, 0, 64, 0]))
    }
    let connection = try FrameConnection.attach(client, role: .capture)
    try await served.value
    #expect(CaptureDemand.framesWanted(after: .attached(connection.welcome)) == true)
  }

  @Test func losingHopdStopsWantingFramesAndOtherMessagesChangeNothing() {
    #expect(CaptureDemand.framesWanted(after: .detached(reason: "gone", retryInSeconds: 0.25)) == false)
    #expect(CaptureDemand.framesWanted(after: .refused("no pixels")) == false)
    #expect(CaptureDemand.framesWanted(after: .message(.link(.down))) == nil)
  }

  @Test func backoffDoublesUpToFiveSeconds() {
    #expect((0..<7).map(Backoff.delay(afterFailures:)) == [0.25, 0.5, 1, 2, 4, 5, 5])
  }
}
