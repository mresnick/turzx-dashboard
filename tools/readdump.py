"""List the thread stacks in a turzx-dashboard hang snapshot (bin\hang-*.dmp).

When the watchdog finds the main loop stuck, it saves a minidump before restarting. This names
the functions on each thread's stack: the dashboard's own (from the exe's symbol table) and
Windows DLL exports. A rough stack scan, not a debugger, but enough to see where it hung.

Usage:  pip install minidump pefile
        python tools/readdump.py bin\hang-YYYYMMDD-HHMMSS.dmp bin\turzx-dashboard.exe
The exe must be the same build that wrote the snapshot (read it before updating).
"""
import bisect, os, struct, sys
import pefile
from minidump.minidumpfile import MinidumpFile

dump_path, exe_path = sys.argv[1], sys.argv[2]
md = MinidumpFile.parse(dump_path)
reader = md.get_reader()
modules = sorted(md.modules.modules, key=lambda m: m.baseaddress)

_sym_cache = {}

def symbols_for(mod):
    """Sorted [(rva, name)] for a module: COFF symbols for our exe, exports for others."""
    if mod.name in _sym_cache:
        return _sym_cache[mod.name]
    syms = []
    path = exe_path if os.path.basename(mod.name).lower() == os.path.basename(exe_path).lower() else mod.name
    try:
        pe = pefile.PE(path, fast_load=True)
        fh = pe.FILE_HEADER
        if path == exe_path and fh.PointerToSymbolTable:
            data = bytes(pe.__data__)
            off, n = fh.PointerToSymbolTable, fh.NumberOfSymbols
            strtab = off + n * 18
            sec_rva = [s.VirtualAddress for s in pe.sections]
            i = 0
            while i < n:
                rec = data[off + i * 18: off + i * 18 + 18]
                name_raw, value, secnum, typ, cls, aux = struct.unpack("<8sIhHBB", rec)
                if name_raw[:4] == b"\0\0\0\0":
                    so = strtab + struct.unpack("<I", name_raw[4:])[0]
                    name = data[so: data.index(b"\0", so)].decode(errors="replace")
                else:
                    name = name_raw.rstrip(b"\0").decode(errors="replace")
                if secnum > 0 and (typ >> 4) == 2:  # functions
                    syms.append((sec_rva[secnum - 1] + value, name))
                i += 1 + aux
        else:
            pe.parse_data_directories(directories=[pefile.DIRECTORY_ENTRY["IMAGE_DIRECTORY_ENTRY_EXPORT"]])
            for e in getattr(pe, "DIRECTORY_ENTRY_EXPORT", None).symbols if hasattr(pe, "DIRECTORY_ENTRY_EXPORT") else []:
                if e.name:
                    syms.append((e.address, e.name.decode()))
    except Exception:
        pass
    syms.sort()
    _sym_cache[mod.name] = syms
    return syms

def describe(addr):
    starts = [m.baseaddress for m in modules]
    i = bisect.bisect_right(starts, addr) - 1
    if i < 0:
        return None
    m = modules[i]
    if addr >= m.baseaddress + m.size:
        return None
    rva = addr - m.baseaddress
    syms = symbols_for(m)
    j = bisect.bisect_right(syms, (rva, "￿")) - 1
    base = os.path.basename(m.name)
    if j >= 0:
        return f"{base}!{syms[j][1]}+0x{rva - syms[j][0]:x}"
    return f"{base}+0x{rva:x}"

def demangle(s):
    # Rust v0/legacy names are long; keep the readable path part.
    if "_ZN" in s:
        core = s[s.index("_ZN") + 3:]
        parts, k = [], 0
        while k < len(core) and core[k].isdigit():
            j = k
            while core[j].isdigit():
                j += 1
            ln = int(core[k:j]); parts.append(core[j:j + ln]); k = j + ln
        parts = [p for p in parts if not (p.startswith("h") and len(p) == 17)]
        return s[: s.index("_ZN")] + "::".join(parts) + s[s.index("+0x"):] if "+0x" in s else "::".join(parts)
    return s

for t in md.threads.threads:
    ctx = t.ContextObject
    rip, rsp = ctx.Rip, ctx.Rsp
    frames = [describe(rip) or hex(rip)]
    try:
        stack = reader.read(rsp, min(0x4000, t.Stack.MemoryLocation.DataSize - (rsp - t.Stack.StartOfMemoryRange)))
    except Exception:
        stack = b""
    for k in range(0, len(stack) - 7, 8):
        v = struct.unpack_from("<Q", stack, k)[0]
        d = describe(v)
        if d and "+0x0" not in d[-4:]:
            frames.append(d)
    print(f"--- thread {t.ThreadId}")
    seen = 0
    for f in frames[:14]:
        print("   ", demangle(f))
