#!/bin/sh
# Outside an app bundle libvlc does not know where its plugins are, so
# VLC_PLUGIN_PATH says. (In Conic.app they sit in Contents/Frameworks/plugins,
# where libvlc looks on its own.) Setting DYLD_LIBRARY_PATH here, not in the
# caller, survives System Integrity Protection, which strips DYLD_* variables
# when a protected program such as /bin/sh starts.
platform="$1"
shift
dist="$(cd "$(dirname "$0")" && pwd)/dist/$platform"
if [ ! -e "$dist/lib/libvlc.dylib" ]; then
  echo "libvlc is not staged: run \"python3 engine/fetch.py $platform\"" >&2
  exit 1
fi
DYLD_LIBRARY_PATH="$dist/lib${DYLD_LIBRARY_PATH:+:$DYLD_LIBRARY_PATH}" \
VLC_PLUGIN_PATH="$dist/lib/vlc/plugins" \
  exec "$@"
