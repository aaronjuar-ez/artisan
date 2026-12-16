# Artisan iOS

SwiftUI app for viewing and recording roasts, backed by the Rust core of Artisan.

## Architecture

```
rust/crates/*            Rust core (profiles, analysis, devices)
  └─ artisan-ffi         UniFFI 0.29 proc-macro API (lib.rs is the frozen surface)
        │ scripts/build-xcframework.sh
        ├─ ios/ArtisanKit/Frameworks/artisan_ffiFFI.xcframework   static libs (iOS, simulator, macOS)
        └─ ios/ArtisanKit/Sources/ArtisanCore/Generated/artisan_ffi.swift   generated Swift
ios/ArtisanKit           Swift package with the feature modules:
  ArtisanCore            models, settings store, wrappers around the generated API
  ArtisanDesign          design system (tokens, components)
  ArtisanChart           roast chart
  ArtisanLibrary         roast list and library
  ArtisanDetail          roast detail screen
  ArtisanLive            live recording screen
  ArtisanSettings        settings screen
ios/project.yml          XcodeGen spec for the App target (ios/App)
```

## Prerequisites

- macOS with Xcode 15 or newer
- Rust via rustup (the iOS and macOS targets are added by the build script)
- XcodeGen: `brew install xcodegen`

## Build steps

```sh
ios/scripts/build-xcframework.sh     # bindings, Rust libraries, XCFramework
cd ios && xcodegen generate          # creates Artisan.xcodeproj from project.yml
open Artisan.xcodeproj
```

Useful options for `build-xcframework.sh`: `CONFIGURATION=debug` and `SKIP_X86=1`
(Apple silicon only, faster). Deployment targets are iOS 17.0 and macOS 14.0.

`ios/scripts/generate-bindings.sh` runs on Linux too. It only regenerates the Swift
file and headers.

## Tests

Swift tests run on a Mac:

```sh
cd ios/ArtisanKit && swift test
```

The Rust core is tested with `cargo test -p artisan-ffi` (run from `rust/`).

CI is in `.github/workflows/ios.yml`. The Rust job runs the tests, clippy with
`-D warnings`, an iOS `cargo check`, and `ios/scripts/check-bindings.sh`, which fails
when the committed Swift file is stale. The iOS job builds the app and runs the
ArtisanKit tests on macOS.

## Changing the FFI API

1. Edit the exported types and functions in `rust/crates/artisan-ffi/src/lib.rs`.
2. Run `ios/scripts/generate-bindings.sh`.
3. Update the Swift code that uses the changed API.
4. Commit `ios/ArtisanKit/Sources/ArtisanCore/Generated/artisan_ffi.swift` together with the Rust change.

Do not edit the generated Swift file by hand.

## Device protocols

Bluetooth codecs come from `rust/crates/artisan-ble` (Acaia scales, BlueDOT,
ColorTrack, Santoker R, Lebrew) and are exposed as `DeviceProtocol`; CoreBluetooth
scanning, connections and GATT writes live in `ArtisanLive/BLEManager.swift`.
