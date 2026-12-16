// swift-tools-version:5.9
// ArtisanKit: everything of the iOS app except the thin app target in ../App.
//
// The Rust core comes in as the binary target `artisan_ffiFFI`, an XCFramework
// built by ../scripts/build-xcframework.sh (iOS device, iOS simulator and macOS
// slices, so `swift test` runs on a Mac). The Swift bindings in
// Sources/ArtisanCore/Generated are produced by ../scripts/generate-bindings.sh.
import PackageDescription

let package = Package(
    name: "ArtisanKit",
    platforms: [.iOS(.v17), .macOS(.v14)],
    products: [
        .library(name: "ArtisanCore", targets: ["ArtisanCore"]),
        .library(name: "ArtisanDesign", targets: ["ArtisanDesign"]),
        .library(name: "ArtisanChart", targets: ["ArtisanChart"]),
        .library(name: "ArtisanLibrary", targets: ["ArtisanLibrary"]),
        .library(name: "ArtisanDetail", targets: ["ArtisanDetail"]),
        .library(name: "ArtisanLive", targets: ["ArtisanLive"]),
        .library(name: "ArtisanSettings", targets: ["ArtisanSettings"]),
    ],
    targets: [
        .binaryTarget(name: "artisan_ffiFFI", path: "Frameworks/artisan_ffiFFI.xcframework"),
        .target(name: "ArtisanCore", dependencies: ["artisan_ffiFFI"]),
        .target(name: "ArtisanDesign"),
        .target(name: "ArtisanChart", dependencies: ["ArtisanCore", "ArtisanDesign"]),
        .target(name: "ArtisanLibrary", dependencies: ["ArtisanCore", "ArtisanDesign"]),
        .target(name: "ArtisanDetail", dependencies: ["ArtisanCore", "ArtisanDesign", "ArtisanChart", "ArtisanLibrary"]),
        .target(name: "ArtisanLive", dependencies: ["ArtisanCore", "ArtisanDesign", "ArtisanChart", "ArtisanLibrary"]),
        .target(name: "ArtisanSettings", dependencies: ["ArtisanCore", "ArtisanDesign"]),
        .testTarget(
            name: "ArtisanKitTests",
            dependencies: ["ArtisanCore", "ArtisanDesign", "ArtisanLibrary", "ArtisanLive"],
            resources: [.copy("Fixtures")]
        ),
    ]
)
