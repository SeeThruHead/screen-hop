import Foundation
import HopWire

public enum CaptureDemand {
  public static func framesWanted(after event: AttachmentEvent) -> Bool? {
    switch event {
    case .attached(let welcome): FrameWire.framesWantedOnWelcome(version: welcome.version)
    case .message(.demand(let wanted)): wanted
    case .message: nil
    case .refused, .detached: false
    }
  }
}
