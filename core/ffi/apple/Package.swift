// swift-tools-version:5.9

import PackageDescription

let package = Package(
    name: "ConicCore",
    platforms: [.macOS(.v14), .iOS(.v17)],
    products: [
        .library(name: "ConicCore", targets: ["ConicCore"])
    ],
    targets: [
        .binaryTarget(name: "ConicCoreFFI", path: "build/ConicCoreFFI.xcframework"),
        .target(name: "ConicCore", dependencies: ["ConicCoreFFI"], path: "Sources/ConicCore"),
    ],
    swiftLanguageVersions: [.v5]
)
