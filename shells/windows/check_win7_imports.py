"""Fail if a Windows exe imports what Windows 7 SP1 does not have.

    python check_win7_imports.py target/x86_64-win7-windows-msvc/release/conic.exe

Reads the PE import table (no dumpbin needed) and checks two things:

- every DLL is one Windows 7 ships, or libvlc.dll. API sets (api-ms-win-*)
  and combase.dll are refused: Windows 7 lacks combase.dll and most API
  sets. So is the Visual C++ runtime, since the shell links it statically.
- no function is one of the Windows 8+ APIs below. The list is not
  complete: a Windows 7 run is still the real test. Newer APIs the shell
  wants are loaded with GetProcAddress (src/win.rs), which this allows.
"""

import struct
import sys

WIN7_DLLS = {
    "advapi32.dll", "bcrypt.dll", "comctl32.dll", "comdlg32.dll", "d2d1.dll",
    "d3d11.dll", "dwrite.dll", "dxgi.dll", "gdi32.dll", "imm32.dll",
    "kernel32.dll", "ntdll.dll", "ole32.dll", "oleaut32.dll", "shell32.dll",
    "shlwapi.dll", "user32.dll", "userenv.dll", "uxtheme.dll", "version.dll",
    "windowscodecs.dll", "winmm.dll", "ws2_32.dll",
    # The engine, shipped beside the exe.
    "libvlc.dll",
}

WIN8_PLUS = {
    "AdjustWindowRectExForDpi", "AreDpiAwarenessContextsEqual",
    "CompareObjectHandles", "CreateDXGIFactory2", "CreateFile2",
    "CreateFileMappingFromApp", "D2D1CreateDevice", "DeleteSynchronizationBarrier",
    "DiscardVirtualMemory", "EnableMouseInPointer", "EnableNonClientDpiScaling",
    "EnterSynchronizationBarrier", "GetAwarenessFromDpiAwarenessContext",
    "GetCurrentPackageFullName", "GetCurrentPackageId", "GetDpiForMonitor",
    "GetDpiForSystem", "GetDpiForWindow", "GetFirmwareType",
    "GetOverlappedResultEx", "GetPointerType", "GetProcessMitigationPolicy",
    "GetSystemCpuSetInformation", "GetSystemMetricsForDpi",
    "GetSystemTimePreciseAsFileTime", "GetThreadDescription",
    "GetWindowDpiAwarenessContext", "InitializeSynchronizationBarrier",
    "IsValidDpiAwarenessContext", "MapViewOfFileFromApp", "OfferVirtualMemory",
    "PrefetchVirtualMemory", "QueryUnbiasedInterruptTimePrecise",
    "ReclaimVirtualMemory", "RoGetActivationFactory", "RoInitialize",
    "SetCoalescableTimer", "SetProcessDpiAwarenessContext",
    "SetProcessMitigationPolicy", "SetThreadDescription",
    "SetThreadDpiAwarenessContext", "SetThreadInformation",
    "SystemParametersInfoForDpi", "VirtualAllocFromApp", "WaitOnAddress",
    "WakeByAddressAll", "WakeByAddressSingle", "WindowsCreateString",
}


def imports(path):
    """{dll name: [function names, or '#ordinal']} of a PE32+ file."""
    data = open(path, "rb").read()
    pe = struct.unpack_from("<I", data, 0x3C)[0]
    if data[pe:pe + 4] != b"PE\0\0":
        raise ValueError(f"{path}: not a PE file")
    sections_count = struct.unpack_from("<H", data, pe + 6)[0]
    optional_size = struct.unpack_from("<H", data, pe + 20)[0]
    optional = pe + 24
    if struct.unpack_from("<H", data, optional)[0] != 0x20B:
        raise ValueError(f"{path}: not a 64-bit (PE32+) file")
    import_rva = struct.unpack_from("<I", data, optional + 112 + 8)[0]

    sections = []
    for i in range(sections_count):
        at = optional + optional_size + 40 * i
        vsize, va, raw_size, raw = struct.unpack_from("<IIII", data, at + 8)
        sections.append((va, max(vsize, raw_size), raw))

    def offset(rva):
        for va, size, raw in sections:
            if va <= rva < va + size:
                return rva - va + raw
        raise ValueError(f"RVA {rva:#x} is in no section")

    def c_string(rva):
        at = offset(rva)
        return data[at:data.index(b"\0", at)].decode("ascii")

    result = {}
    at = offset(import_rva) if import_rva else None
    while at is not None:
        lookup, _, _, name_rva, first_thunk = struct.unpack_from("<IIIII", data, at)
        if name_rva == 0:
            break
        names = []
        thunk = offset(lookup or first_thunk)
        while True:
            entry = struct.unpack_from("<Q", data, thunk)[0]
            if entry == 0:
                break
            if entry & (1 << 63):
                names.append(f"#{entry & 0xFFFF}")
            else:
                names.append(c_string((entry & 0x7FFFFFFF) + 2))
            thunk += 8
        result.setdefault(c_string(name_rva), []).extend(names)
        at += 20
    return result


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    problems = []
    found = imports(sys.argv[1])
    for dll, names in sorted(found.items()):
        if dll.lower() not in WIN7_DLLS:
            problems.append(f"{dll}: not on Windows 7 (imports {', '.join(names[:5])})")
        for name in names:
            if name in WIN8_PLUS:
                problems.append(f"{dll}!{name}: Windows 8 or later; load it with GetProcAddress")
    for p in problems:
        print(f"error: {p}")
    if problems:
        sys.exit(1)
    count = sum(len(n) for n in found.values())
    print(f"ok: {count} functions from {len(found)} DLLs, all on Windows 7")


if __name__ == "__main__":
    main()
