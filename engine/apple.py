"""Staging and checks for the Apple libvlc pins; fetch.py calls these.

macos-arm64: VideoLAN's nightly macOS SDK tarball, staged as

    lib/      libvlc.dylib, libvlccore.dylib   (install names @rpath/lib*.dylib)
    lib/vlc/  plugins/ (*.dylib and plugins.dat)
    include/  vlc/*.h

ios: VLCKit 4's dev xcframework zip, staged as

    VLCKit.xcframework/  the pin's `slices` only, without dSYMs, with an
                         Info.plist that lists just them
    include/             vlc/*.h, from the framework's Headers/vlc

`check` compares the staged headers with core/vlc-sys/include/vlc (allowing
the pin's `headers_differ`) and the libvlc_* functions each binary exports,
per architecture, with the functions the pinned headers declare (allowing
the pin's `extra_exports`). It reads Mach-O with llvm-nm: $NM, llvm-nm on
PATH, the Rust toolchain's (`rustup component add llvm-tools`), or Xcode's nm.
"""

from __future__ import annotations

import filecmp
import os
import plistlib
import re
import shutil
import stat
import subprocess
import sys
import tarfile
import zipfile
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
BINDINGS_HEADERS = REPO / "core" / "vlc-sys" / "include" / "vlc"
PLATFORMS = ("macos-arm64", "ios")


def stage(platform: str, archive: Path, pin: dict, out: Path) -> None:
    (stage_ios if platform == "ios" else stage_macos)(archive, pin, out)


def stage_macos(archive: Path, pin: dict, out: Path) -> None:
    raw = out / ".raw"
    with tarfile.open(archive) as tar:
        wanted = [m for m in tar.getmembers()
                  if m.name.startswith(("./lib/libvlc", "./lib/vlc/plugins/", "./include/vlc/"))]
        tar.extractall(raw, members=wanted, filter="data")
    lib = out / "lib"
    lib.mkdir(parents=True)
    for name in ("libvlc.dylib", "libvlccore.dylib"):
        src = raw / "lib" / name
        if not src.exists():
            sys.exit(f"fetch: lib/{name} missing from {archive.name}")
        # The real file (libvlc.12.dylib) under the name its install name
        # and the linker use.
        shutil.copyfile(src.resolve(), lib / name)
    plugins = raw / "lib" / "vlc" / "plugins"
    if not any(plugins.rglob("*.dylib")):
        sys.exit(f"fetch: no plugins in lib/vlc/plugins of {archive.name}")
    for f in sorted(plugins.rglob("*")):
        if f.is_file() and not f.is_symlink() and f.suffix in (".dylib", ".dat"):
            dst = lib / "vlc" / "plugins" / f.relative_to(plugins)
            dst.parent.mkdir(parents=True, exist_ok=True)
            f.replace(dst)
    headers = out / "include" / "vlc"
    headers.mkdir(parents=True)
    for h in (raw / "include" / "vlc").glob("*.h"):
        h.replace(headers / h.name)
    if not (headers / "libvlc.h").exists():
        sys.exit(f"fetch: include/vlc/libvlc.h missing from {archive.name}")
    shutil.rmtree(raw)


def stage_ios(archive: Path, pin: dict, out: Path) -> None:
    slices = pin["slices"]
    xcf = out / "VLCKit.xcframework"
    with zipfile.ZipFile(archive) as z:
        for info in z.infolist():
            parts = Path(info.filename).parts
            if len(parts) < 4 or parts[0] != "VLCKit.xcframework" or parts[1] not in slices:
                continue
            if parts[2] != "VLCKit.framework" or info.is_dir():
                continue
            dst = out.joinpath(*parts)
            if ".." in parts:
                sys.exit(f"fetch: unexpected path {info.filename} in {archive.name}")
            dst.parent.mkdir(parents=True, exist_ok=True)
            mode = info.external_attr >> 16
            if stat.S_ISLNK(mode):
                target = z.read(info).decode()
                if target.startswith("/") or ".." in Path(target).parts:
                    sys.exit(f"fetch: {info.filename} links outside the framework")
                dst.symlink_to(target)
                continue
            with z.open(info) as src, dst.open("wb") as f:
                shutil.copyfileobj(src, f, 1 << 20)
            if mode & 0o111:
                dst.chmod(0o755)
        plist = plistlib.loads(z.read("VLCKit.xcframework/Info.plist"))
    libraries = [lib for lib in plist["AvailableLibraries"] if lib["LibraryIdentifier"] in slices]
    found = {lib["LibraryIdentifier"] for lib in libraries}
    for s in slices:
        if s not in found or not (xcf / s / "VLCKit.framework" / "VLCKit").exists():
            sys.exit(f"fetch: slice {s} missing from {archive.name}")
    for lib in libraries:
        lib.pop("DebugSymbolsPath", None)
    plist["AvailableLibraries"] = libraries
    (xcf / "Info.plist").write_bytes(plistlib.dumps(plist))
    headers = out / "include" / "vlc"
    headers.mkdir(parents=True)
    for h in (xcf / slices[0] / "VLCKit.framework" / "Headers" / "vlc").glob("*.h"):
        shutil.copyfile(h, headers / h.name)
    if not (headers / "libvlc.h").exists():
        sys.exit(f"fetch: Headers/vlc/libvlc.h missing from {archive.name}")


def binaries(platform: str, pin: dict, out: Path) -> list[Path]:
    if platform == "ios":
        return [out / "VLCKit.xcframework" / s / "VLCKit.framework" / "VLCKit" for s in pin["slices"]]
    return [out / "lib" / "libvlc.dylib"]


def find_nm() -> str:
    if env := os.environ.get("NM"):
        return env
    if found := shutil.which("llvm-nm"):
        return found
    try:
        sysroot = subprocess.run(["rustc", "--print", "sysroot"], capture_output=True, text=True,
                                 cwd=REPO / "core").stdout.strip()
        host = re.search(r"host: (\S+)", subprocess.run(["rustc", "-vV"], capture_output=True, text=True,
                                                        cwd=REPO / "core").stdout)
        if sysroot and host:
            nm = Path(sysroot) / "lib" / "rustlib" / host[1] / "bin" / "llvm-nm"
            if nm.exists():
                return str(nm)
    except OSError:
        pass
    if sys.platform == "darwin" and (found := shutil.which("nm")):
        return found
    sys.exit("fetch: llvm-nm is needed to read Mach-O exports (rustup component add llvm-tools, "
             "or set NM)")


def exports(binary: Path) -> dict[str, set[str]]:
    """The libvlc_* functions `binary` defines, per architecture."""
    out = subprocess.run([find_nm(), "-g", "--defined-only", "--arch=all", str(binary)],
                         capture_output=True, text=True, check=True).stdout
    per_arch: dict[str, set[str]] = {}
    arch = "single"
    for line in out.splitlines():
        if m := re.search(r"\(for architecture (\S+)\):$", line):
            arch = m[1]
            continue
        fields = line.split()
        if len(fields) == 3 and fields[1] == "T" and fields[2].startswith("_libvlc_"):
            per_arch.setdefault(arch, set()).add(fields[2][1:])
    return per_arch


def header_functions(include: Path) -> set[str]:
    text = "\n".join(h.read_text(encoding="utf-8") for h in sorted(include.glob("*.h")))
    return set(re.findall(r"LIBVLC_API\b[^;{]*?\b(libvlc_\w+)\s*\(", text))


def check_headers(staged: Path, allowed: set[str]) -> bool:
    cmp = filecmp.dircmp(staged, BINDINGS_HEADERS)
    missing = cmp.left_only + cmp.right_only
    _, mismatch, errors = filecmp.cmpfiles(staged, BINDINGS_HEADERS, cmp.common_files, shallow=False)
    differ = set(mismatch + errors)
    ok = True
    if missing:
        print("fetch: header files only on one side: " + ", ".join(sorted(missing)))
        ok = False
    if differ - allowed:
        print("fetch: staged headers differ from core/vlc-sys/include/vlc: " + ", ".join(sorted(differ - allowed)))
        ok = False
    if differ & allowed:
        print("fetch: headers that differ, as the pin allows: " + ", ".join(sorted(differ & allowed)))
    return ok


def check(platform: str, pin: dict, out: Path) -> bool:
    ok = check_headers(out / "include" / "vlc", set(pin.get("headers_differ", [])))
    declared = header_functions(BINDINGS_HEADERS)
    allowed = set(pin.get("extra_exports", []))
    for binary in binaries(platform, pin, out):
        name = binary.relative_to(out)
        for arch, exported in sorted(exports(binary).items()):
            absent, extra = sorted(declared - exported), sorted(exported - declared - allowed)
            if absent:
                print(f"fetch: {name} ({arch}) lacks {len(absent)} functions of the pinned headers: "
                      + ", ".join(absent))
            if extra:
                print(f"fetch: {name} ({arch}) exports {len(extra)} functions the pinned headers lack: "
                      + ", ".join(extra))
            if not (absent or extra):
                also = len(exported & allowed)
                print(f"fetch: {name} ({arch}) exports the {len(declared)} functions of the pinned headers"
                      + (f", and {also} the pin allows" if also else ""))
            ok = ok and not (absent or extra)
    return ok
