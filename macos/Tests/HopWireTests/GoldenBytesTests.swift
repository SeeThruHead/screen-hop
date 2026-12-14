import Foundation
import HopWire
import Testing

func le<T: FixedWidthInteger>(_ value: T) -> [UInt8] { LittleEndian.bytes(value) }

@Suite struct GoldenBytes {
  @Test func aViewerHelloHasTheDocumentedBytes() {
    let golden: [UInt8] = [0x01, 2, 0, 2, 8] + Array("work-mac".utf8)
    #expect(ClientMessage.hello(.viewer(peer: "work-mac")).encoded == golden)
  }

  @Test func aCaptureHelloHasNoName() {
    #expect(ClientMessage.hello(.capture).encoded == [0x01, 2, 0, 1, 0])
  }

  @Test func aCaptureFrameHasTheDocumentedBytes() {
    let header = FrameHeader(seq: 2, ageMicros: 3, echoesMarker: Marker(rawValue: 4), width: 1, height: 1, stride: 4)
    let golden: [UInt8] =
      [0x10] + le(UInt64(2)) + le(UInt64(3)) + le(UInt64(4)) + le(UInt32(1)) + le(UInt32(1)) + le(UInt32(4))
      + [10, 20, 30, 255]
    #expect(ClientMessage.frame(header, pixels: [10, 20, 30, 255]).encoded == golden)
    #expect(header.envelopeAndHeader == le(UInt32(41)) + Array(golden.prefix(37)))
  }

  @Test func inputHasTheDocumentedBytesInBothDirections() throws {
    let input = LocalInput(
      marker: Marker(rawValue: 9), kind: .key(HIDUsage(rawValue: 0x41), down: true, modifiers: .control))
    let golden: [UInt8] = [0x30] + le(UInt64(9)) + [4] + le(UInt32(0x41)) + [1] + le(UInt32(2))
    #expect(ClientMessage.input(input).encoded == golden)
    guard case .input(let decoded) = try DaemonMessage.decode(golden) else {
      Issue.record("not input")
      return
    }
    #expect(decoded == input)
  }

  @Test func everyInputKindRoundTrips() throws {
    let kinds: [InputKind] = [
      .move(x: -5, y: 2879), .button(.right, down: true), .button(.left, down: false),
      .scroll(dx: -40, dy: 120), .key(.leftShift, down: false, modifiers: [.shift, .command]),
    ]
    try kinds.forEach { kind in
      let input = LocalInput(marker: nil, kind: kind)
      guard case .input(let decoded) = try DaemonMessage.decode(ClientMessage.input(input).encoded) else {
        Issue.record("not input")
        return
      }
      #expect(decoded == input)
    }
  }

  @Test func aTileBatchHasTheDocumentedBytes() throws {
    let golden: [UInt8] =
      [0xA0] + le(UInt64(7)) + le(UInt64(0)) + le(UInt64(5)) + le(UInt32(2)) + le(UInt32(1)) + [1]
      + le(UInt32(1)) + le(UInt32(1)) + le(UInt32(0)) + le(UInt32(1)) + le(UInt32(1)) + [1, 2, 3, 4]
    guard case .tiles(let batch) = try DaemonMessage.decode(golden) else {
      Issue.record("not tiles")
      return
    }
    #expect(batch.seq == 7)
    #expect(batch.echoesMarker == nil)
    #expect(batch.receivedAgeMicros == 5)
    #expect(batch.width == 2 && batch.height == 1 && batch.full)
    #expect(batch.tiles.map(\.rect) == [TileRect(x: 1, y: 0, width: 1, height: 1)])
    #expect(Array(batch.bytes(of: batch.tiles[0])) == [1, 2, 3, 4])
  }

  @Test func aTruncatedTileBatchIsRefused() {
    let golden: [UInt8] =
      [0xA0] + le(UInt64(7)) + le(UInt64(0)) + le(UInt64(5)) + le(UInt32(2)) + le(UInt32(1)) + [1]
      + le(UInt32(1)) + le(UInt32(1)) + le(UInt32(0)) + le(UInt32(1)) + le(UInt32(1)) + [1, 2, 3]
    #expect(throws: WireError.truncated) { try DaemonMessage.decode(golden) }
  }

  @Test func welcomeLinkAndRefusalHaveTheDocumentedBytes() throws {
    guard case .welcome(let version, let tileWidth, let tileHeight) = try DaemonMessage.decode([0x81, 1, 0, 128, 0, 64, 0])
    else {
      Issue.record("not welcome")
      return
    }
    #expect(version == 1 && tileWidth == 128 && tileHeight == 64)
    guard case .link(let link) = try DaemonMessage.decode([0x90, 1, 1, 0]) else {
      Issue.record("not link")
      return
    }
    #expect(link == LinkState(up: true, pixels: true, input: false))
    guard case .refused(let reason) = try DaemonMessage.decode([0x8F, UInt8(ascii: "n"), UInt8(ascii: "o")]) else {
      Issue.record("not refused")
      return
    }
    #expect(reason == "no")
  }

  @Test func aDemandHasTheDocumentedBytes() throws {
    guard case .demand(let on) = try DaemonMessage.decode([0x91, 1]),
      case .demand(let off) = try DaemonMessage.decode([0x91, 0])
    else {
      Issue.record("not demand")
      return
    }
    #expect(on == true && off == false)
    #expect(throws: WireError.truncated) { try DaemonMessage.decode([0x91]) }
  }

  @Test func onlyAVersion1HopdWantsFramesWithoutADemand() throws {
    guard case .welcome(let version, _, _) = try DaemonMessage.decode([0x81, 2, 0, 128, 0, 64, 0]) else {
      Issue.record("not welcome")
      return
    }
    #expect(version == FrameWire.version)
    #expect(FrameWire.framesWantedOnWelcome(version: 1))
    #expect(!FrameWire.framesWantedOnWelcome(version: 2))
  }

  @Test func theEnvelopeIsALittleEndianLength() throws {
    #expect(FrameWire.lengthPrefix(bodyBytes: 300) == [44, 1, 0, 0])
    #expect(try FrameWire.bodyLength(prefix: [44, 1, 0, 0]) == 300)
    #expect(throws: WireError.tooLarge(Int(UInt32.max))) { try FrameWire.bodyLength(prefix: le(UInt32.max)) }
  }

  @Test func unknownTypesAreRefused() {
    #expect(throws: WireError.unknownType(0x42)) { try DaemonMessage.decode([0x42]) }
  }
}

@Suite struct Keys {
  @Test func everyMappedKeyRoundTrips() {
    let usages = (0...0xE7).map { HIDUsage(rawValue: UInt32($0)) }
    let mapped = usages.compactMap { usage in KeyMap.macKey(for: usage).map { (usage, $0) } }
    #expect(mapped.count > 100)
    mapped.forEach { usage, key in #expect(KeyMap.usage(for: key) == usage) }
  }

  @Test func lettersAndModifiersMapToMacVirtualKeys() {
    #expect(KeyMap.macKey(for: HIDUsage(rawValue: 0x04)) == MacKeyCode(rawValue: 0x00))
    #expect(KeyMap.macKey(for: .b) == MacKeyCode(rawValue: 0x0B))
    #expect(KeyMap.macKey(for: .leftSuper) == MacKeyCode(rawValue: 0x37))
    #expect(KeyMap.macKey(for: HIDUsage(rawValue: 0x28)) == MacKeyCode(rawValue: 0x24))
  }
}

@Suite struct CanvasAndEchoes {
  @Test func tilesPaintOntoTheCanvasAtTheirRectangles() throws {
    let golden: [UInt8] =
      [0xA0] + le(UInt64(1)) + le(UInt64(0)) + le(UInt64(0)) + le(UInt32(2)) + le(UInt32(2)) + [1]
      + le(UInt32(1)) + le(UInt32(1)) + le(UInt32(1)) + le(UInt32(1)) + le(UInt32(1)) + [9, 8, 7, 6]
    guard case .tiles(let batch) = try DaemonMessage.decode(golden) else {
      Issue.record("not tiles")
      return
    }
    let canvas = Canvas.blank(width: 1, height: 1).applying(batch)
    #expect(canvas.width == 2 && canvas.height == 2)
    #expect(canvas.pixels == [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 9, 8, 7, 6])
  }

  @Test func anEchoAnswersEveryMarkerUpToIt() {
    let clock = EchoClock()
      .sent(Marker(rawValue: 1), atMicros: 100)
      .sent(Marker(rawValue: 2), atMicros: 200)
      .sent(Marker(rawValue: 3), atMicros: 300)
    let (after, latencies) = clock.echoed(Marker(rawValue: 2), atMicros: 1000)
    #expect(latencies.map(\.0) == [Marker(rawValue: 1), Marker(rawValue: 2)])
    #expect(latencies.map(\.1) == [900, 800])
    #expect(after.pending.keys.sorted() == [Marker(rawValue: 3)])
  }
}

@Suite struct ControlLines {
  @Test func requestsAreSnakeCaseJSONLines() throws {
    let line = ControlRequest.viewShown(peer: "sthdev", openToPictureMicros: 12).line
    #expect(line.last == 0x0A)
    let object = try JSONSerialization.jsonObject(with: Data(line.dropLast())) as? [String: Any]
    #expect(object?["request"] as? String == "view_shown")
    #expect(object?["open_to_picture_micros"] as? Int == 12)
  }

  @Test func statusAnswersDecode() throws {
    let line = Data(
      #"{"answer":"status","name":"mac-mini","key":"k","listen":"0.0.0.0:49380","links":[{"peer":"sthdev","kind":"lan","address":"1.2.3.4:5","sends":["input"],"receives":["pixels","wakeup"],"since_millis":3}]}"#
        .utf8)
    guard case .status(let status) = try ControlAnswer.decode(line) else {
      Issue.record("not status")
      return
    }
    #expect(status.links.first?.receivesPixels == true)
    #expect(status.links.first?.sendsInput == true)
  }

  @Test func wakeupAndRecordedAnswersDecode() throws {
    let wakeups = Data(#"{"answer":"wakeups","wakeups":[{"from":"work-mac","id":"ab","text":"hi"}]}"#.utf8)
    #expect(try ControlAnswer.decode(wakeups) == .wakeups([WakeupForApp(from: "work-mac", id: "ab", text: "hi")]))
    #expect(try ControlAnswer.decode(Data(#"{"answer":"recorded","known":false}"#.utf8)) == .recorded(known: false))
  }

  @Test func steerRequestsAndAnswersMatchHopd() throws {
    #expect(String(decoding: ControlRequest.takeSteer.line, as: UTF8.self) == "{\"request\":\"take_steer\"}\n")
    let steered = ControlRequest.steered(id: 7, outcome: .nothingToGoBackTo, detail: nil).line
    #expect(
      String(decoding: steered, as: UTF8.self)
        == "{\"id\":7,\"outcome\":\"nothing_to_go_back_to\",\"request\":\"steered\"}\n")
    let failed = ControlRequest.steered(id: 8, outcome: .failed, detail: "no").line
    let object = try JSONSerialization.jsonObject(with: Data(failed.dropLast())) as? [String: Any]
    #expect(object?["detail"] as? String == "no")
    let to = Data(#"{"answer":"steer","steer":{"id":3,"action":"to","machine":"sthdev"}}"#.utf8)
    guard case .steer(let steer) = try ControlAnswer.decode(to) else {
      Issue.record("not steer")
      return
    }
    #expect(steer?.hop == .to("sthdev"))
    let back = Data(#"{"answer":"steer","steer":{"id":4,"action":"back","machine":null}}"#.utf8)
    guard case .steer(let backSteer) = try ControlAnswer.decode(back) else {
      Issue.record("not steer")
      return
    }
    #expect(backSteer?.hop == .back)
    #expect(try ControlAnswer.decode(Data(#"{"answer":"steer","steer":null}"#.utf8)) == .steer(nil))
  }
}
