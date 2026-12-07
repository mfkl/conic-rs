#!/bin/sh
set -eu

platform=macos-arm64
dist="$SRCROOT/../../engine/dist/$platform"
dest="$TARGET_BUILD_DIR/$FRAMEWORKS_FOLDER_PATH"

if [ ! -e "$dist/lib/libvlc.dylib" ]; then
  echo "error: libvlc is not staged: python3 engine/fetch.py $platform" >&2
  exit 1
fi

mkdir -p "$dest"
cp -f "$dist/lib/libvlc.dylib" "$dist/lib/libvlccore.dylib" "$dest/"
rm -rf "$dest/plugins"
cp -R "$dist/lib/vlc/plugins" "$dest/plugins"
# codesign rejects data files in Contents/Frameworks.
rm -f "$dest/plugins/plugins.dat"

identity="${EXPANDED_CODE_SIGN_IDENTITY:--}"
find "$dest" -name '*.dylib' -exec codesign --force --timestamp=none --sign "$identity" {} +
