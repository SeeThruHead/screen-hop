// swift-tools-version:6.0
import PackageDescription

let package = Package(
  name: "ScreenHop",
  platforms: [.macOS(.v14)],
  products: [
    .executable(name: "ScreenHop", targets: ["ScreenHop"]),
    .executable(name: "hop-probe", targets: ["HopProbe"]),
    .executable(name: "hop-socket-bench", targets: ["HopSocketBench"]),
  ],
  targets: [
    .target(name: "HopWire"),
    .target(name: "HopLink", dependencies: ["HopWire"]),
    .target(name: "CVirtualDisplay", publicHeadersPath: "include"),
    .target(name: "HopHost", dependencies: ["HopWire", "HopLink", "CVirtualDisplay"]),
    .target(name: "HopViewer", dependencies: ["HopWire", "HopLink"]),
    .executableTarget(name: "ScreenHop", dependencies: ["HopWire", "HopLink", "HopHost", "HopViewer"]),
    .executableTarget(name: "HopProbe", dependencies: ["HopWire", "HopLink"]),
    .executableTarget(name: "HopSocketBench", dependencies: ["HopWire", "HopLink"]),
    .testTarget(name: "HopWireTests", dependencies: ["HopWire"]),
    .testTarget(name: "HopLinkTests", dependencies: ["HopWire", "HopLink"]),
    .testTarget(name: "HopHostTests", dependencies: ["HopWire", "HopHost"]),
    .testTarget(name: "HopViewerTests", dependencies: ["HopWire", "HopViewer"]),
    .testTarget(name: "ScreenHopTests", dependencies: ["ScreenHop", "HopWire"]),
  ],
  swiftLanguageModes: [.v5]
)
