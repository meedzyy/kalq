"""List the DLLs that Windows programs need (dumpbin /dependents) and fail on any that
is not part of Windows itself.

    python scripts/check-windows-dlls.py target/x86_64-pc-windows-msvc/release/kalq.exe ...

Needs `dumpbin` (Visual Studio build tools); pass --dumpbin PATH, or it is looked up through
vswhere. `--from-text FILE` checks saved dumpbin output instead (used by the offline test).
Exit 0: every DLL is a Windows system DLL. Exit 1: a DLL outside Windows (for example the
Visual C++ runtime) is needed, or the list could not be read.
"""
import argparse
import re
import shutil
import subprocess
import sys
from pathlib import Path

# DLLs that ship with Windows 10 and later. The list is deliberately explicit: a new
# name is a reason to stop and look, not to be waved through.
SYSTEM = {
    "kernel32.dll", "kernelbase.dll", "ntdll.dll", "user32.dll", "gdi32.dll", "advapi32.dll",
    "shell32.dll", "shlwapi.dll", "ole32.dll", "oleaut32.dll", "combase.dll", "ws2_32.dll",
    "mswsock.dll", "iphlpapi.dll", "bcrypt.dll", "bcryptprimitives.dll", "ncrypt.dll",
    "crypt32.dll", "secur32.dll", "userenv.dll", "rstrtmgr.dll", "dbghelp.dll", "cfgmgr32.dll",
    "powrprof.dll", "setupapi.dll", "winmm.dll", "imm32.dll", "version.dll", "wldap32.dll",
    "normaliz.dll", "dnsapi.dll", "netapi32.dll", "synchronization.dll", "ucrtbase.dll",
}
# Windows API-set names (forwarders into the files above, part of Windows).
APISET = re.compile(r"^api-ms-win-[a-z0-9-]+-l\d+-\d+-\d+\.dll$")
UCRT_APISET = re.compile(r"^api-ms-win-crt-[a-z0-9-]+-l\d+-\d+-\d+\.dll$")
# Never acceptable: needs a separate Microsoft package ("Visual C++ Redistributable").
REDIST = re.compile(r"^(vcruntime\d+(_\d+)?|msvcp\d+(_\d+)?|msvcr\d+|concrt\d+|vcomp\d+|vcamp\d+)\.dll$")


def parse(text):
    """DLL names from dumpbin /dependents output (lower case, in order, no repeats)."""
    names, active = [], False
    for line in text.splitlines():
        s = line.strip()
        if s.startswith("Image has the following dependencies"):
            active = True
        elif s.startswith("Summary"):
            active = False
        elif active and s.lower().endswith(".dll") and s.lower() not in names:
            names.append(s.lower())
    return names


def classify(name):
    if REDIST.match(name):
        return "FAIL", "needs the Visual C++ runtime package (the C runtime is not static)"
    if name in SYSTEM or APISET.match(name):
        if UCRT_APISET.match(name) or name == "ucrtbase.dll":
            return "NOTE", "Windows' own Universal C Runtime: the C runtime is not fully static"
        return "ok", "part of Windows"
    return "FAIL", "not a known part of Windows"


def find_dumpbin(given):
    if given:
        return given
    found = shutil.which("dumpbin")
    if found:
        return found
    pf = Path(r"C:\Program Files (x86)\Microsoft Visual Studio\Installer\vswhere.exe")
    if pf.exists():
        out = subprocess.run([str(pf), "-latest", "-products", "*", "-requires",
                              "Microsoft.VisualStudio.Component.VC.Tools.x86.x64", "-find",
                              r"VC\Tools\MSVC\**\bin\Hostx64\x64\dumpbin.exe"],
                             capture_output=True, text=True).stdout.split("\n")
        for line in out:
            if line.strip().lower().endswith("dumpbin.exe"):
                return line.strip()
    return None


def check(label, dlls):
    bad = False
    print(f"== {label}")
    if not dlls:
        print("FAIL  no dependencies could be read")
        return True
    for name in dlls:
        verdict, why = classify(name)
        print(f"{verdict:4}  {name}  ({why})")
        bad = bad or verdict == "FAIL"
    return bad


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("programs", nargs="*", type=Path)
    ap.add_argument("--dumpbin")
    ap.add_argument("--from-text", type=Path, help="saved dumpbin output to check instead")
    args = ap.parse_args(argv)
    bad = False
    if args.from_text:
        bad = check(str(args.from_text), parse(args.from_text.read_text(errors="replace")))
    else:
        if not args.programs:
            ap.error("name at least one program")
        dumpbin = find_dumpbin(args.dumpbin)
        if not dumpbin:
            print("FAIL  dumpbin not found")
            return 1
        for program in args.programs:
            run = subprocess.run([dumpbin, "/dependents", str(program)], capture_output=True, text=True)
            print(run.stdout)
            bad = check(str(program), parse(run.stdout)) or run.returncode != 0 or bad
    print("RESULT:", "FAIL: stop, a DLL is not part of Windows" if bad else "all DLLs are part of Windows")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
