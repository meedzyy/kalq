"""Try the Windows installer of the Kalq app on a throwaway Windows computer (the GitHub runner).

    python packaging/windows/app_smoke.py --installer-dir app-out --out app-smoke

Blocks the installer and the app from going out, installs without a click, checks that it went
to this user only, starts the app, imports small tables through the app's own server and counts
their rows, takes a picture, starts it again, removes it and checks that the projects stay.
Every step is written to OUT/smoke.log; exit code 1 if one failed.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import secrets
import subprocess
import sys
import time
import urllib.request
import zipfile
from xml.sax.saxutils import escape

sys.path.insert(0, str(Path(__file__).resolve().parent))
import smoke  # noqa: E402

UNINSTALL = r"Software\Microsoft\Windows\CurrentVersion\Uninstall"
PRODUCT = "Kalq"
DATA = "org.kalq.studio"
HOME = Path.home() / "Kalq"


def xlsx(path, rows):
    """A small workbook. A cell is None, a number, a text or ("d", day number) for a real date."""
    lines = []
    for y, row in enumerate(rows, 1):
        cells = []
        for x, c in enumerate(row):
            ref = f"{chr(65 + x)}{y}"
            if c is None:
                continue
            if isinstance(c, tuple):
                cells.append(f'<c r="{ref}" s="1"><v>{c[1]}</v></c>')
            elif isinstance(c, (int, float)):
                cells.append(f'<c r="{ref}"><v>{c}</v></c>')
            else:
                cells.append(f'<c r="{ref}" t="inlineStr"><is><t>{escape(c)}</t></is></c>')
        if cells:
            lines.append(f'<row r="{y}">{"".join(cells)}</row>')
    head = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
    main = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
    pack = "http://schemas.openxmlformats.org/package/2006/"
    docs = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
    kind = "application/vnd.openxmlformats-officedocument.spreadsheetml."
    parts = {
        "[Content_Types].xml": f'<Types xmlns="{pack}content-types">'
        '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
        '<Default Extension="xml" ContentType="application/xml"/>'
        f'<Override PartName="/xl/workbook.xml" ContentType="{kind}sheet.main+xml"/>'
        f'<Override PartName="/xl/worksheets/sheet1.xml" ContentType="{kind}worksheet+xml"/>'
        f'<Override PartName="/xl/styles.xml" ContentType="{kind}styles+xml"/></Types>',
        "_rels/.rels": f'<Relationships xmlns="{pack}relationships"><Relationship Id="rId1" '
        f'Type="{docs}/officeDocument" Target="xl/workbook.xml"/></Relationships>',
        "xl/workbook.xml": f'<workbook xmlns="{main}" xmlns:r="{docs}"><sheets>'
        '<sheet name="S" sheetId="1" r:id="rId1"/></sheets></workbook>',
        "xl/_rels/workbook.xml.rels": f'<Relationships xmlns="{pack}relationships">'
        f'<Relationship Id="rId1" Type="{docs}/worksheet" Target="worksheets/sheet1.xml"/>'
        f'<Relationship Id="rId2" Type="{docs}/styles" Target="styles.xml"/></Relationships>',
        "xl/styles.xml": f'<styleSheet xmlns="{main}"><fonts count="1"><font/></fonts>'
        '<fills count="1"><fill/></fills><borders count="1"><border/></borders>'
        '<cellStyleXfs count="1"><xf/></cellStyleXfs><cellXfs count="2"><xf numFmtId="0"/>'
        '<xf numFmtId="14" applyNumberFormat="1"/></cellXfs></styleSheet>',
        "xl/worksheets/sheet1.xml": f'<worksheet xmlns="{main}"><sheetData>{"".join(lines)}</sheetData></worksheet>',
    }
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as z:
        for name, text in parts.items():
            z.writestr(name, head + text)


# name: (rows with the heading, rows expected, question, answer)
TABLES = {
    "gaps": ([["n", "v"], [1, 1], [2, 2], [None, None], [3, 3], [None, None], [None, None], [4, 4],
              [None, "PASS"]], 8, "SELECT sum(n) FROM gaps", 10),
    "late": ([["n", "note"]] + [[i, None] for i in range(3000)] + [[3000, "late"]], 3001,
             "SELECT count(note) FROM late", 1),
    "textdates": ([["d", "n"], ["03/04/2026", 1], ["13/04/2026", 2], [None, None], ["01/02/2026", 3]], 4,
                  "SELECT CAST(min(d) AS VARCHAR) FROM textdates", "2026-02-01"),
    "mixdates": ([["d", "n"], [("d", 46115), 1], ["13/04/2026", 2]], 2,
                 "SELECT typeof(any_value(d)) FROM mixdates", "VARCHAR"),
    "longid": ([["id"], ["12345678901234567890"], ["12345678901234567891"]], 2,
               "SELECT count(DISTINCT id) FROM longid", 2),
}


def uninstall_entries():
    import winreg

    found = []
    for hive, label in ((winreg.HKEY_CURRENT_USER, "this user"), (winreg.HKEY_LOCAL_MACHINE, "all users")):
        for view in (winreg.KEY_WOW64_64KEY, winreg.KEY_WOW64_32KEY):
            try:
                root = winreg.OpenKey(hive, UNINSTALL, 0, winreg.KEY_READ | view)
            except OSError:
                continue
            for i in range(winreg.QueryInfoKey(root)[0]):
                with winreg.OpenKey(root, winreg.EnumKey(root, i)) as key:
                    values = {}
                    for name in ("DisplayName", "InstallLocation", "UninstallString"):
                        try:
                            values[name] = str(winreg.QueryValueEx(key, name)[0]).strip('"')
                        except OSError:
                            pass
                    if values.get("DisplayName") == PRODUCT and (label, values) not in found:
                        found.append((label, values))
    return found


def call(url, token, path, body, kind="application/json"):
    request = urllib.request.Request(url + path, data=body, method="POST",
                                     headers={"x-kalq-token": token, "Content-Type": kind})
    with urllib.request.urlopen(request, timeout=120) as r:
        answer = json.loads(r.read())
    assert answer.get("ok") and "data" in answer, answer
    return answer["data"]


def upload(url, token, file, table):
    mark = "kalq" + secrets.token_hex(8)
    body = (f'--{mark}\r\nContent-Disposition: form-data; name="name"\r\n\r\n{table}\r\n'
            f'--{mark}\r\nContent-Disposition: form-data; name="file"; filename="{file.name}"\r\n'
            "Content-Type: application/octet-stream\r\n\r\n").encode() + file.read_bytes() + f"\r\n--{mark}--\r\n".encode()
    return call(url, token, "/api/import", body, f"multipart/form-data; boundary={mark}")


def same(got, want):
    try:
        return float(got) == float(want)
    except (TypeError, ValueError):
        return got == want


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--installer-dir", required=True, type=Path)
    ap.add_argument("--out", required=True, type=Path)
    args = ap.parse_args()
    if os.name != "nt":
        sys.exit("app_smoke.py needs Windows")
    run = smoke.Run(args.out)
    out = args.out.resolve()
    local, roaming = Path(os.environ["LOCALAPPDATA"]), Path(os.environ["APPDATA"])
    state = {}

    def block(program):
        r = smoke.sh(["netsh", "advfirewall", "firewall", "add", "rule", f"name=kalq-app-block-{program.name}",
                      "dir=out", "action=block", f"program={program}", "enable=yes", "profile=any"])
        assert r.returncode == 0, r.stdout + r.stderr

    def install():
        found = sorted(args.installer_dir.resolve().glob("*-setup.exe"))
        assert len(found) == 1, f"one installer expected: {found}"
        r = smoke.sh(["powershell", "-NoProfile", "-Command",
                      "Set-NetFirewallProfile -Profile Domain,Private,Public -Enabled True"])
        assert r.returncode == 0, "the firewall could not be switched on: " + r.stderr
        block(found[0])
        assert not uninstall_entries(), "Kalq is already installed"
        # A copy damaged on its way (512 bytes in the middle) must stop before it installs anything.
        # It may show its message and wait for a click: that counts as stopped, and it is ended here.
        bad = out / "damaged-setup.exe"
        data = bytearray(found[0].read_bytes())
        middle = len(data) // 2
        data[middle:middle + 512] = bytes(b ^ 0x5A for b in data[middle:middle + 512])
        bad.write_bytes(data)
        block(bad)
        try:
            code = smoke.sh([str(bad), "/S"], timeout=60).returncode
        except subprocess.TimeoutExpired:
            code = "waits with its message"
        assert code != 0, "a damaged installer ran through"
        assert not uninstall_entries() and not list((local / "Kalq").glob("*.exe")), "installed from a damaged copy"
        bad.unlink()
        # An earlier Kalq that opens in the browser: the installer must stop and change nothing.
        browser = local / "Programs" / "Kalq" / "Start Kalq.bat"
        browser.parent.mkdir(parents=True)
        browser.write_bytes(b"trap")
        r = smoke.sh([str(found[0]), "/S"], timeout=300)
        assert r.returncode == 3, f"beside the browser version: code {r.returncode}, not 3"
        assert not uninstall_entries() and not list((local / "Kalq").glob("*.exe")), "installed beside the browser version"
        assert browser.read_bytes() == b"trap"
        browser.unlink()
        browser.parent.rmdir()
        r = smoke.sh([str(found[0]), "/S"], timeout=300)
        assert r.returncode == 0, f"code {r.returncode}"
        return f"{found[0].name}, {found[0].stat().st_size} bytes, silent; a damaged copy stops ({code}); stops beside the browser version; a firewall rule stops this one program from going out"

    run.step("install", install)

    def where():
        entries = uninstall_entries()
        assert len(entries) == 1 and entries[0][0] == "this user", f"{entries}"
        state["entry"] = entries[0][1]
        state["dir"] = Path(entries[0][1]["InstallLocation"])
        assert state["dir"].is_relative_to(local), state["dir"]
        exes = [p for p in state["dir"].glob("*.exe") if "uninstall" not in p.name.lower()]
        assert len(exes) == 1, f"{exes}"
        state["exe"] = exes[0]
        links = [str(p.relative_to(roaming)) for p in (roaming / "Microsoft/Windows/Start Menu").rglob("*.lnk")
                 if PRODUCT.lower() in p.name.lower()]
        assert links, "no entry in the Start menu"
        return f"{exes[0]}; Start menu: {links}; in the list of apps for this user only"

    run.step("installed for this user only, with a Start menu entry", where)

    def start(name):
        log = out / f"{name}.log"
        with open(log, "wb") as f:
            proc = subprocess.Popen([str(state["exe"])], stdout=f, stderr=subprocess.STDOUT)
        state["proc"] = proc
        port, token = smoke.wait_for(log, smoke.find_url, 90, proc)
        state["url"], state["token"] = f"http://127.0.0.1:{port}", token
        time.sleep(8)
        assert proc.poll() is None, f"the app ended with code {proc.returncode}"
        return f"answers on 127.0.0.1:{port}"

    def first():
        block(state["exe"])
        return start("first-start")

    run.step("start", first)

    def tables(first=True):
        said = []
        bad = []
        for name, (rows, count, question, answer) in TABLES.items():
            told = None
            if first:
                file = out / f"{name}.xlsx"
                xlsx(file, rows)
                told = upload(state["url"], state["token"], file, name)
            really = call(state["url"], state["token"], "/api/query",
                          json.dumps({"sql": f"SELECT count(*) FROM {name}"}).encode())["rows"][0][0]
            got = call(state["url"], state["token"], "/api/query", json.dumps({"sql": question}).encode())["rows"][0][0]
            line = f"{name}: told {told.get('row_count') if told else "(not imported again)"}, really {really}, file {count}; answer {got}, expected {answer}"
            said.append(line)
            if (told and told.get("row_count") != count) or not same(really, count) or not same(got, answer):
                bad.append(line)
        run.say("\n".join(said))
        assert not bad, "; ".join(bad)
        return f"{len(said)} workbooks right"

    run.step("read workbooks with gaps, late text, dates and long numbers", tables)

    def picture():
        target = out / "app.png"
        script = ("Add-Type -AssemblyName System.Windows.Forms,System.Drawing; "
                  "$b=[System.Windows.Forms.SystemInformation]::VirtualScreen; "
                  "$i=New-Object System.Drawing.Bitmap $b.Width,$b.Height; "
                  "$g=[System.Drawing.Graphics]::FromImage($i); $g.CopyFromScreen($b.X,$b.Y,0,0,$i.Size); "
                  f"$i.Save('{target}')")
        r = smoke.sh(["powershell", "-NoProfile", "-Command", script])
        assert target.exists() and target.stat().st_size > 5000, r.stdout + r.stderr
        title = smoke.sh(["powershell", "-NoProfile", "-Command",
                          f"(Get-Process -Id {state['proc'].pid}).MainWindowTitle"]).stdout.strip()
        assert title == PRODUCT, f"window title {title!r}"
        return f"window {title!r}, {target.name}"

    run.step("a window of its own", picture)

    def again():
        # A second start while the first runs must end by itself and leave the first alone.
        second = subprocess.Popen([str(state["exe"])], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        code = second.wait(timeout=60)
        assert code == 0, f"the second start ended with code {code}"
        assert state["proc"].poll() is None, "the second start took the first one down"
        tables(first=False)
        smoke.kill_tree(state["proc"].pid)
        time.sleep(2)
        said = start("second-start")
        tables(first=False)
        smoke.kill_tree(state["proc"].pid)
        time.sleep(2)
        return said + ", every table still gives the same answers; two at once are not possible"

    run.step("start again", again)

    def remove():
        def files():
            return {str(p.relative_to(HOME)): hashlib.sha256(p.read_bytes()).hexdigest()
                    for p in HOME.rglob("*") if p.is_file()}
        before = files()
        assert any(n.endswith("project.yaml") for n in before), f"no project in {HOME}"
        # What the tick box in the uninstaller would delete holds no project.
        for folder in (roaming / DATA, local / DATA):
            assert not list(folder.rglob("project.yaml")), f"a project lies in {folder}"
        r = smoke.sh([state["entry"]["UninstallString"], "/S"], timeout=300)
        end = time.time() + 60
        while time.time() < end and (uninstall_entries() or state["exe"].exists()):
            time.sleep(1)
        assert not uninstall_entries() and not state["exe"].exists(), f"still there, code {r.returncode}"
        assert files() == before, "the removal changed the projects"
        for log in out.glob("*-start.log"):
            log.unlink()  # they hold the address of the session
        return f"gone from the list of apps; {len(before)} files in {HOME} unchanged"

    run.step("remove, projects stay", remove)
    run.offline = "firewall rules set for the installer and the app; the block itself is proven in smoke.py only"
    run.finish()  # its own exit code asks for the proof of the block, which only smoke.py makes
    return 1 if any(r["ok"] is False for r in run.results) else 0


if __name__ == "__main__":
    sys.exit(main())
