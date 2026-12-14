import HopWire
import Testing

@testable import ScreenHop

let link = LinkStatus(peer: "sthdev", kind: "thunderbolt", address: "169.254.1.2:49380", sends: ["input"], receives: ["pixels", "wakeup"], sinceMillis: 0)
let status = DaemonStatus(name: "mac-mini", key: "k", listen: "0.0.0.0:49380", links: [link])

@Suite struct AppStateRules {
  @Test func theMenuOffersOnlyPeersWhosePixelsComeHere() {
    let up = AppState.initial.reduce(.daemon(.up(status)))
    #expect(up.menu.contains(.action("Show sthdev", .show("sthdev"))))
    let noPixels = DaemonStatus(name: "mac-mini", key: "k", listen: "x", links: [
      LinkStatus(peer: "work-mac", kind: "lan", address: "a", sends: ["pixels"], receives: ["input"], sinceMillis: 0)
    ])
    let other = AppState.initial.reduce(.daemon(.up(noPixels)))
    #expect(!other.menu.contains { if case .action(_, .show) = $0 { true } else { false } })
    #expect(other.inputAgreedInbound)
    #expect(!up.inputAgreedInbound)
  }

  @Test func wakeupsAreTakenOnlyWhenNotificationsCanShowThem() {
    let up = AppState.initial.reduce(.daemon(.up(status)))
    #expect(!up.takesWakeups)
    #expect(up.reduce(.notifications(.allowed)).takesWakeups)
    #expect(!up.reduce(.notifications(.allowed)).reduce(.daemon(.down("gone"))).takesWakeups)
  }

  @Test func daemonComingAndGoingIsLoggedOncePerChange() {
    let up = AppState.initial.reduce(.daemon(.up(status)))
    #expect(AppState.transition(from: .initial, to: up) == "hopd up as mac-mini, links: sthdev")
    #expect(AppState.transition(from: up, to: up) == nil)
    let down = up.reduce(.daemon(.down("connect refused")))
    #expect(AppState.transition(from: up, to: down) == "hopd down: connect refused")
    #expect(AppState.transition(from: down, to: down.reduce(.daemon(.down("again")))) == nil)
  }

  @Test func theStatusTitleSaysWhetherHopdIsUp() {
    #expect(AppState.initial.statusTitle == "hop …")
    #expect(AppState.initial.reduce(.daemon(.down("x"))).statusTitle == "hop ✕")
    #expect(AppState.initial.reduce(.daemon(.up(status))).statusTitle == "hop ●1")
  }
}
