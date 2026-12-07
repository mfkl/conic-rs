#!/usr/bin/env python3
"""Fetch, verify and stage the pinned prebuilt libvlc 4.

    python engine/fetch.py win64                 download (or reuse the cache) and stage
    python engine/fetch.py win64 --from FILE     use a local copy of the pinned archive
    python engine/fetch.py win64 --check-headers also fail if the staged headers differ
                                                 from core/vlc-sys/include/vlc
    python engine/fetch.py android-x86_64        the same for an Android ABI
    python engine/fetch.py macos-arm64           the macOS SDK; also ios
                                                 (VLCKit's xcframework): see apple.py, whose
                                                 --check-headers also checks the exports

Pins live in engine/libvlc.toml. Archives are cached by SHA-512 in
$CONIC_LIBVLC_CACHE (default: %LOCALAPPDATA%/conic-rs/libvlc or
~/.cache/conic-rs/libvlc). Output goes to engine/dist/<platform>/:

    bin/      libvlc.dll, libvlccore.dll, plugins/   (what a process loads)
    lib/      libvlc.lib                            (what the linker reads)
    include/  vlc/*.h                               (the public libvlc headers)

Android ABIs stage lib/libvlc.so (plugins built in), lib/libc++_shared.so when
the build links the shared C++ runtime, and include/vlc/*.h.

Needs Python 3.11+ (standard library only) and, for win64, 7-Zip: only the
nightly's .7z carries the SDK.
"""

from __future__ import annotations

import argparse
import filecmp
import hashlib
import os
import shutil
import subprocess
import sys
import tarfile
import tomllib
import urllib.request
from pathlib import Path

import apple

ENGINE = Path(__file__).resolve().parent
REPO = ENGINE.parent
DIST = ENGINE / "dist"
BINDINGS_HEADERS = REPO / "core" / "vlc-sys" / "include" / "vlc"
SUPPORTED = ("win64", "android-arm64-v8a", "android-x86_64", *apple.PLATFORMS)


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
        if args.platform in apple.PLATFORMS:
            apple.stage(args.platform, archive, pin, tmp)
        else:
            (stage_win64 if args.platform == "win64" else stage_android)(archive, pin, tmp)
        (tmp / "PIN").write_text(pin["sha512"] + "\n")
        shutil.rmtree(out, ignore_errors=True)
        tmp.replace(out)
        print(f"fetch: staged {pin['file']} at {out}")

    if args.check_headers and args.platform in apple.PLATFORMS:
        if not apple.check(args.platform, pin, out):
            sys.exit(1)
    elif args.check_headers and not check_headers(out / "include" / "vlc"):
        sys.exit(1)


if __name__ == "__main__":
    main()
