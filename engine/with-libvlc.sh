#!/bin/sh
# Cargo runner for Linux targets (see core/.cargo/config.toml).
# Binaries link libvlc.so at load time, and libvlc needs the libraries
# staged beside it from the snap (see engine/fetch.py): the staged lib/ goes
# first on the loader path. It holds none of the system libraries GTK loads
# (fetch.py's SYSTEM_LIBRARIES), so it shadows none of those. libvlccore
# finds vlc/plugins next to itself.
lib="$(cd "$(dirname "$0")" && pwd)/dist/linux-x86_64/lib"
if [ ! -e "$lib/libvlc.so" ]; then
  echo 'libvlc is not staged: run "python3 engine/fetch.py linux-x86_64"' >&2
  exit 1
fi
LD_LIBRARY_PATH="$lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}" exec "$@"
