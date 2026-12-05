#!/usr/bin/env python3
"""Fetch, verify and stage the pinned prebuilt libvlc 4.

    python engine/fetch.py win64                 download (or reuse the cache) and stage
    python engine/fetch.py win64 --from FILE     use a local copy of the pinned archive
    python engine/fetch.py win64 --check-headers also fail if the staged headers differ
                                                 from core/vlc-sys/include/vlc
    python engine/fetch.py android-x86_64        the same for an Android ABI
    python engine/fetch.py linux-x86_64          the nightly snap; --check-headers compares
                                                 its exported libvlc_* symbols instead

Pins live in engine/libvlc.toml. Archives are cached by SHA-512 in
$CONIC_LIBVLC_CACHE (default: %LOCALAPPDATA%/conic-rs/libvlc or
~/.cache/conic-rs/libvlc). Output goes to engine/dist/<platform>/:

    bin/      libvlc.dll, libvlccore.dll, plugins/   (what a process loads)
    lib/      libvlc.lib                            (what the linker reads)
    include/  vlc/*.h                               (the public libvlc headers)

Android ABIs stage lib/libvlc.so (plugins built in), lib/libc++_shared.so when
the build links the shared C++ runtime, and include/vlc/*.h.

linux-x86_64 stages the runtime from VideoLAN's nightly snap, which carries
no headers (the bindings' own include/vlc is the API):

    lib/      libvlc.so*, libvlccore.so*, and the libraries the snap bundles
              that this host lacks (by soname); never one the host has, so a
              GTK process never loads a second glib, GL or libstdc++
    lib/vlc/  plugins/ (without gui/: Qt and skins) and plugins.dat
    libexec/  vlc/ (lua scripts, vlc-preparser)

What lib/ needs from the snap depends on the host's libraries: stage again
after a distribution upgrade (delete engine/dist/linux-x86_64).

Needs Python 3.11+ (standard library only); for win64, 7-Zip: only the
nightly's .7z carries the SDK; for linux-x86_64, unsquashfs (squashfs-tools)
and readelf and nm (binutils).
"""

from __future__ import annotations

import argparse
import filecmp
import hashlib
import os
import shutil
import subprocess
import sys
import re
import tarfile
import tomllib
import urllib.request
from pathlib import Path

ENGINE = Path(__file__).resolve().parent
REPO = ENGINE.parent
DIST = ENGINE / "dist"
BINDINGS_HEADERS = REPO / "core" / "vlc-sys" / "include" / "vlc"
SUPPORTED = ("win64", "android-arm64-v8a", "android-x86_64", "linux-x86_64")


def cache_dir() -> Path:
    if env := os.environ.get("CONIC_LIBVLC_CACHE"):
        return Path(env)
    if base := os.environ.get("LOCALAPPDATA"):
        return Path(base) / "conic-rs" / "libvlc"
    return Path.home() / ".cache" / "conic-rs" / "libvlc"


def sha512_of(path: Path) -> str:
    h = hashlib.sha512()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def download(url: str, dest: Path) -> None:
    """Download with curl when present, else urllib.

    curl comes first because Python's OpenSSL on Windows only sees roots the
    Windows store already holds: artifacts.videolan.org chains to ISRG Root X2,
    which Windows fetches on demand, so urllib ends on an expired cross-sign.
    Integrity does not depend on TLS here: the caller checks the SHA-512.
    """
    print(f"fetch: downloading {url}")
    tmp = dest.with_suffix(dest.suffix + ".part")
    curl = shutil.which("curl")
    if curl:
        done = subprocess.run([curl, "-fL", "--retry", "3", "-sS", "-o", str(tmp), url])
        if done.returncode != 0:
            tmp.unlink(missing_ok=True)
            raise OSError(f"curl exited with {done.returncode}")
    else:
        req = urllib.request.Request(url, headers={"User-Agent": "conic-rs-fetch"})
        with urllib.request.urlopen(req, timeout=60) as resp, tmp.open("wb") as out:
            shutil.copyfileobj(resp, out, 1 << 20)
    tmp.replace(dest)


def obtain(pin: dict, local: Path | None) -> Path:
    """Return a cached archive whose SHA-512 matches the pin."""
    want = pin["sha512"]
    cached = cache_dir() / f"{want[:32]}-{pin['file']}"
    cached.parent.mkdir(parents=True, exist_ok=True)

    if cached.exists() and sha512_of(cached) == want:
        return cached

    if local is not None:
        if sha512_of(local) != want:
            sys.exit(f"fetch: {local} does not match the pinned SHA-512")
        shutil.copyfile(local, cached)
        return cached

    sources = [s for s in (pin.get("url"), os.environ.get("CONIC_LIBVLC_MIRROR"), pin.get("mirror")) if s]
    errors = []
    for src in sources:
        if not src.endswith(pin["file"]):
            src = src.rstrip("/") + "/" + pin["file"]
        try:
            download(src, cached)
        except OSError as e:
            errors.append(f"  {src}: {e}")
            continue
        if sha512_of(cached) == want:
            return cached
        cached.unlink()
        errors.append(f"  {src}: SHA-512 mismatch")
    sys.exit("fetch: no source served the pinned archive:\n" + "\n".join(errors))


def find_7z() -> str:
    for name in ("7z", "7zz", "7za"):
        if found := shutil.which(name):
            return found
    default = Path(os.environ.get("ProgramFiles", r"C:\Program Files")) / "7-Zip" / "7z.exe"
    if default.exists():
        return str(default)
    sys.exit("fetch: 7-Zip is needed to unpack the win64 nightly (winget install 7zip.7zip, apt install 7zip, brew install sevenzip)")


def stage_win64(archive: Path, pin: dict, out: Path) -> None:
    raw = out / ".raw"
    done = subprocess.run([find_7z(), "x", "-y", "-bso0", "-bsp0", f"-o{raw}", str(archive)])
    if done.returncode != 0:
        sys.exit(f"fetch: 7-Zip failed on {archive}")
    root = raw / pin["root"]
    moves = [
        (root / "libvlc.dll", out / "bin" / "libvlc.dll"),
        (root / "libvlccore.dll", out / "bin" / "libvlccore.dll"),
        (root / "plugins", out / "bin" / "plugins"),
        (root / "sdk" / "lib" / "libvlc.lib", out / "lib" / "libvlc.lib"),
    ]
    for src, dst in moves:
        if not src.exists():
            sys.exit(f"fetch: {src.relative_to(raw)} missing from {archive.name}; is the pin's root right?")
        dst.parent.mkdir(parents=True, exist_ok=True)
        src.replace(dst)
    # Only the libvlc headers: sdk/include/vlc/plugins/ is VLC's module API.
    headers = out / "include" / "vlc"
    headers.mkdir(parents=True)
    for h in (root / "sdk" / "include" / "vlc").glob("*.h"):
        h.replace(headers / h.name)
    if not (headers / "libvlc.h").exists():
        sys.exit(f"fetch: sdk/include/vlc/libvlc.h missing from {archive.name}")
    shutil.rmtree(raw)


def stage_android(archive: Path, pin: dict, out: Path) -> None:
    """Stage a libvlc-android build: libvlcjni/libvlc/jni/libs/<abi>/*.so and
    libvlcjni/vlc/include/vlc/*.h. libvlcjni.so is left out: the core hands
    libvlc an ANativeWindow itself (libvlc_video_engine_anw)."""
    raw = out / ".raw"
    with tarfile.open(archive) as tar:
        tar.extractall(raw, filter="data")
    jni = raw / "vlc-android" / "libvlcjni"
    libs = jni / "libvlc" / "jni" / "libs" / pin["abi"]
    (out / "lib").mkdir(parents=True)
    for name in ("libvlc.so", "libc++_shared.so"):
        if (libs / name).exists():
            (libs / name).replace(out / "lib" / name)
    if not (out / "lib" / "libvlc.so").exists():
        sys.exit(f"fetch: libs/{pin['abi']}/libvlc.so missing from {archive.name}")
    headers = out / "include" / "vlc"
    headers.mkdir(parents=True)
    for h in (jni / "vlc" / "include" / "vlc").glob("*.h"):
        h.replace(headers / h.name)
    if not (headers / "libvlc.h").exists():
        sys.exit(f"fetch: vlc/include/vlc/libvlc.h missing from {archive.name}")
    shutil.rmtree(raw)


def need(tool: str, package: str) -> str:
    found = shutil.which(tool) or shutil.which(tool, path="/usr/sbin:/sbin")
    if not found:
        sys.exit(f"fetch: {tool} is needed to stage linux-x86_64 (apt install {package})")
    return found


def elf_needed(path: Path) -> list[str]:
    out = subprocess.run([need("readelf", "binutils"), "-d", str(path)], capture_output=True, text=True).stdout
    return re.findall(r"\(NEEDED\)\s+Shared library: \[([^\]]+)\]", out)


def host_sonames() -> set[str]:
    """Sonames the host's dynamic loader resolves for x86_64."""
    out = subprocess.run([need("ldconfig", "libc-bin"), "-p"], capture_output=True, text=True).stdout
    return {line.split()[0] for line in out.splitlines()[1:] if "x86-64" in line}


def stage_linux(archive: Path, pin: dict, out: Path) -> None:
    """Stage libvlc from the nightly snap so it runs outside the snap.

    Same layout as the snap's usr/: libvlccore finds lib/vlc/plugins and
    libexec/vlc next to itself, so nothing needs VLC_PLUGIN_PATH. The snap's
    own library folder is mostly Ubuntu 24.04 (core24); of those, only the
    sonames this host lacks are staged, beside libvlc in lib/, so the loader
    search path (LD_LIBRARY_PATH=lib, see engine/with-libvlc.sh) shadows
    nothing the host provides."""
    raw = out / ".raw"
    done = subprocess.run([need("unsquashfs", "squashfs-tools"), "-q", "-n", "-d", str(raw), str(archive),
                           "usr/lib", "usr/libexec/vlc"])
    if done.returncode != 0:
        sys.exit(f"fetch: unsquashfs failed on {archive}")
    usr = raw / "usr"
    if not (usr / "lib" / "libvlc.so.12").exists():
        sys.exit(f"fetch: usr/lib/libvlc.so.12 missing from {archive.name}")
    lib = out / "lib"
    lib.mkdir(parents=True)
    for f in sorted((usr / "lib").glob("libvlc*.so*")):
        f.replace(lib / f.name)
    (usr / "lib" / "vlc").replace(lib / "vlc")
    # Plugins link libvlc_pulse, libvlc_vdpau and libvlc_xcb_events, which
    # the snap finds on its LD_LIBRARY_PATH: put them on ours.
    for f in sorted((lib / "vlc").glob("libvlc_*.so*")):
        f.replace(lib / f.name)
    # Interfaces: Qt (needs the KDE content snap) and skins. The core drives
    # libvlc itself, and a GTK 4 process must never load the GTK 3 Qt theme.
    shutil.rmtree(lib / "vlc" / "plugins" / "gui")
    (out / "libexec").mkdir()
    (usr / "libexec" / "vlc").replace(out / "libexec" / "vlc")

    bundled = {p.name: p for p in sorted((usr / "lib" / "x86_64-linux-gnu").rglob("*.so*"))}
    host = host_sonames()
    ours = {p.name for p in lib.rglob("*.so*")}
    staged: set[str] = set()
    missing: dict[str, set[str]] = {}
    todo = [p for p in lib.rglob("*.so*") if p.is_file() and not p.is_symlink()]
    while todo:
        elf = todo.pop()
        for name in elf_needed(elf):
            if name in host or name in ours or name in staged:
                continue
            if name not in bundled:
                missing.setdefault(name, set()).add(elf.name)
                continue
            src = bundled[name].resolve()
            shutil.copyfile(src, lib / name)
            staged.add(name)
            todo.append(lib / name)
    (lib / "SNAP-LIBRARIES").write_text("".join(f"{n}\n" for n in sorted(staged)))
    for name, users in sorted(missing.items()):
        print(f"fetch: {name} is neither on this host nor in the snap; these will not load: {', '.join(sorted(users))}")
    print(f"fetch: staged {len(staged)} libraries from the snap that this host lacks (lib/SNAP-LIBRARIES)")
    shutil.rmtree(raw)

    # The snap's plugins.dat lists gui/ too; rebuild it for what is staged.
    env = dict(os.environ, LD_LIBRARY_PATH=str(lib))
    gen = out / "libexec" / "vlc" / "vlc-cache-gen"
    if subprocess.run([str(gen), str(lib / "vlc" / "plugins")], env=env).returncode != 0:
        print("fetch: vlc-cache-gen failed; libvlc will scan its plugins at each start")
        (lib / "vlc" / "plugins" / "plugins.dat").unlink(missing_ok=True)


def header_functions() -> set[str]:
    """libvlc_* functions the pinned headers declare."""
    text = "\n".join(h.read_text(encoding="utf-8") for h in sorted(BINDINGS_HEADERS.glob("*.h")))
    text = re.sub(r"/\*.*?\*/", "", text, flags=re.S)
    return set(re.findall(r"LIBVLC_API\b[^;{]*?\b(libvlc_\w+)\s*\(", text))


def check_exports(lib: Path) -> bool:
    """For a build without headers: every function the pinned headers declare
    is exported, and nothing else named libvlc_* is."""
    out = subprocess.run([need("nm", "binutils"), "-D", "--defined-only", str(lib)],
                         capture_output=True, text=True, check=True).stdout
    exported = {line.split()[-1] for line in out.splitlines() if " T libvlc_" in line}
    declared = header_functions()
    absent, extra = sorted(declared - exported), sorted(exported - declared)
    if absent:
        print(f"fetch: {lib.name} lacks {len(absent)} functions of the pinned headers: " + ", ".join(absent))
    if extra:
        print(f"fetch: {lib.name} exports {len(extra)} functions the pinned headers lack: " + ", ".join(extra))
    if not (absent or extra):
        print(f"fetch: {lib.name} exports exactly the {len(declared)} functions of the pinned headers")
    return not (absent or extra)


def check_headers(staged: Path) -> bool:
    if not BINDINGS_HEADERS.is_dir():
        print(f"fetch: {BINDINGS_HEADERS} does not exist yet")
        return False
    cmp = filecmp.dircmp(staged, BINDINGS_HEADERS)
    diff = cmp.left_only + cmp.right_only + cmp.diff_files
    if diff:
        print("fetch: staged headers differ from core/vlc-sys/include/vlc: " + ", ".join(sorted(diff)))
        print("       regenerate the bindings (see core/vlc-sys/README.md)")
        return False
    # dircmp compares shallowly (size and mtime); compare bytes to be sure.
    _, mismatch, errors = filecmp.cmpfiles(staged, BINDINGS_HEADERS, cmp.common_files, shallow=False)
    if mismatch or errors:
        print("fetch: staged headers differ from core/vlc-sys/include/vlc: " + ", ".join(sorted(mismatch + errors)))
        return False
    return True


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("platform", choices=SUPPORTED)
    ap.add_argument("--from", dest="local", type=Path, help="local copy of the pinned archive")
    ap.add_argument("--check-headers", action="store_true")
    args = ap.parse_args()

    pins = tomllib.loads((ENGINE / "libvlc.toml").read_text(encoding="utf-8"))
    pin = pins[args.platform]
    out = DIST / args.platform
    stamp = out / "PIN"

    if stamp.exists() and stamp.read_text().strip() == pin["sha512"]:
        print(f"fetch: {args.platform} already staged at {out}")
    else:
        archive = obtain(pin, args.local)
        tmp = DIST / f".{args.platform}.tmp"
        shutil.rmtree(tmp, ignore_errors=True)
        tmp.mkdir(parents=True)
        stage = {"win64": stage_win64, "linux-x86_64": stage_linux}.get(args.platform, stage_android)
        stage(archive, pin, tmp)
        (tmp / "PIN").write_text(pin["sha512"] + "\n")
        shutil.rmtree(out, ignore_errors=True)
        tmp.replace(out)
        print(f"fetch: staged {pin['file']} at {out}")

    if args.check_headers:
        if args.platform == "linux-x86_64":
            ok = check_exports(out / "lib" / "libvlc.so.12")
        else:
            ok = check_headers(out / "include" / "vlc")
        if not ok:
            sys.exit(1)


if __name__ == "__main__":
    main()
