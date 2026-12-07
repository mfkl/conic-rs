# Conic for macOS and iOS

The playback screen in SwiftUI, over the core's UniFFI Swift bindings, in
VLC 4's look with Conic's icons. The core decides everything: the screen,
where each control over the video goes and what it shows (the same layout
as the Windows shell, `presenters::overlay`), and what pressing or dragging
it does. The apps draw and forward input.

## Layout

```
project.yml   XcodeGen: the ConicMac and ConicIOS apps (Conic.xcodeproj is generated, not committed)
Shared/       Both apps: the model over the core's session, the player view
              and its controls, icons drawn from the core's paths, the video view
macOS/        The app, its window and menus, keys, full screen, the open panel (AppKit)
iOS/          The app, the document picker, background audio (UIKit)
scripts/      embed-libvlc-macos.sh, the Mac app's build phase
```

The core comes as a Swift package, `core/ffi/apple` (ConicCore, over the
ConicCoreFFI xcframework).

libvlc is linked by the apps, not the package: the Mac app links
`engine/dist/macos-arm64/lib/libvlc.dylib` and copies libvlc, libvlccore
and the plugins into `Conic.app/Contents/Frameworks` (where libvlc looks
inside a bundle), signed ad hoc. The iOS app embeds VLCKit.xcframework,
whose framework exports the libvlc C API with its plugins built in.

## Build

Needs an Apple silicon Mac, Xcode 16+, Python 3.11+, rustup and XcodeGen
(`brew install xcodegen`, or its release binary). From the repository's
root:

```sh
(cd core && rustup target add aarch64-apple-darwin aarch64-apple-ios aarch64-apple-ios-sim)
core/ffi/apple/build-xcframework.sh          # stages libvlc; --debug for a debug core
cd shells/apple && xcodegen generate && open Conic.xcodeproj
```

Run the ConicMac scheme, or ConicIOS on a simulator. On an iPhone or iPad,
set a development team in the target's Signing settings first.

Rebuild the xcframework after changing the core; run `xcodegen generate`
again after adding or removing files.
