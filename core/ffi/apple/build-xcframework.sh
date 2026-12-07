#!/bin/sh
# core/ffi/apple/build-xcframework.sh [--debug]
set -eu

here="$(cd "$(dirname "$0")" && pwd)"
core="$(cd "$here/../.." && pwd)"
repo="$(cd "$core/.." && pwd)"
build="$here/build"
profile=release
[ "${1:-}" = --debug ] && profile=debug

export MACOSX_DEPLOYMENT_TARGET=14.0
export IPHONEOS_DEPLOYMENT_TARGET=17.0
targets="aarch64-apple-ios aarch64-apple-ios-sim aarch64-apple-darwin"

python3 "$repo/engine/fetch.py" ios --check-headers
python3 "$repo/engine/fetch.py" macos-arm64 --check-headers

cd "$core"
flags="--locked"
[ $profile = release ] && flags="$flags --release"
for t in $targets; do
  echo "build-xcframework: libconic_ffi.a for $t"
  # shellcheck disable=SC2086
  cargo rustc -p ffi --lib --crate-type staticlib --target "$t" $flags
done

rm -rf "$build"
echo "build-xcframework: Swift bindings"
# shellcheck disable=SC2086
cargo run -q $flags -p ffi --features bindgen-cli --bin uniffi-bindgen -- \
  generate --library "$core/target/aarch64-apple-darwin/$profile/libconic_ffi.a" \
  --language swift --no-format --out-dir "$build/swift"
mkdir -p "$here/Sources/ConicCore"
cp "$build/swift/ConicCore.swift" "$here/Sources/ConicCore/ConicCore.swift"

# Headers in a folder of their own: Xcode copies every xcframework's
# Headers into one include folder, where two module.modulemap would clash.
headers="$build/headers/ConicCoreFFI"
mkdir -p "$headers"
cp "$build/swift/ConicCoreFFI.h" "$headers/"
cp "$build/swift/ConicCoreFFI.modulemap" "$headers/module.modulemap"

set --
for t in $targets; do
  set -- "$@" -library "$core/target/$t/$profile/libconic_ffi.a" -headers "$build/headers"
done
xcodebuild -create-xcframework "$@" -output "$build/ConicCoreFFI.xcframework"
echo "build-xcframework: $build/ConicCoreFFI.xcframework"
