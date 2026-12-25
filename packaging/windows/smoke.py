"""Really try the Windows kit on a Windows computer (made for the GitHub windows-latest runner).

    python packaging/windows/smoke.py --zip dist-kit/Kalq-for-Windows.zip --out smoke-out

It extracts the zip twice (once into a folder whose name has a space and an accented letter,
once for a second, ordinary user), blocks outgoing connections for the Kalq programs and the
browser with Windows Firewall, shows the block works, and then runs: the sales and garden
examples, "Start Kalq.bat" through cmd (as a double click does), the page answering on
127.0.0.1 only, stop, start again, a taken port, pictures from Edge (headless, 1280 px), and
a start as a normal (non-administrator) user.

Every step is written to OUT/smoke.log and OUT/results.json; the script keeps going after a
failed step and exits 1 if any step failed. A step that needs an earlier step that failed is
recorded as "not run", with the reason. OUT/SUMMARY.txt starts with one line that says whether
the block of outgoing connections was proven; if it was not, nothing in the run may be read as
"worked offline". Every path handed to another program is absolute (Edge, cmd and Windows
Firewall all start somewhere else). Pictures are written to OUT/pictures.
Only the helpers at the top run on other systems (tested in test_smoke_helpers.py).
"""
import argparse
import json
import os
from pathlib import Path
import re
import secrets
import socket
import subprocess
import sys
import time
import traceback
import urllib.request
import zipfile

URL_RE = re.compile(r"http://127\.0\.0\.1:(\d+)/\?token=([0-9a-f]+)")
GARDEN = {"Corn": 120, "Beans": 56, "Chard": 45, "Kale": 28, "Peas": 26}
FOLDER = "Kalq k\u00fcche test"  # a space and u-umlaut
USER = "kalqtest"


# ---------------------------------------------------------------- helpers (portable)
def windows_powershell_env(env):
    """The environment without PSModulePath. The workflow runs under PowerShell 7, whose module
    folders Windows PowerShell inherits and cannot load; without the entry it uses its own."""
    return {k: v for k, v in env.items() if k.lower() != "psmodulepath"}


def find_url(text):
    """(port, token) from the line Studio prints, or None."""
    m = URL_RE.search(text)
    return (int(m.group(1)), m.group(2)) if m else None


def listening_addresses(netstat_text, pid):
    """Local addresses of the TCP sockets in LISTENING state that belong to `pid`."""
    found = []
    for line in netstat_text.splitlines():
        parts = line.split()
        if len(parts) >= 5 and parts[0].upper() == "TCP" and parts[3].upper() == "LISTENING" \
                and parts[4] == str(pid):
            found.append(parts[1])
    return found


def only_loopback(addresses):
    return bool(addresses) and all(a.startswith("127.0.0.1:") for a in addresses)


def garden_totals(text):
    """{crop: total} read from any text table that has the crop name and then its number."""
    totals = {}
    for crop in GARDEN:
        m = re.search(r"\b" + crop + r"\b\W+(\d+)\b", text)
        if m:
            totals[crop] = int(m.group(1))
    return totals


# ---------------------------------------------------------------- the run
class NotRun(Exception):
    """A step needs something an earlier step was meant to make."""


class Run:
    def __init__(self, out):
        self.out = Path(out).resolve()
        self.offline = "NOT PROVEN: the block was not tried"
        self.out.mkdir(parents=True, exist_ok=True)
        (self.out / "pictures").mkdir(exist_ok=True)
        self.log = open(self.out / "smoke.log", "w", encoding="utf-8", buffering=1)
        self.results = []

    def say(self, text=""):
        print(text, flush=True)
        self.log.write(text + "\n")

    def step(self, name, fn):
        self.say(f"\n=== {name}")
        try:
            detail = fn()
            self.results.append({"step": name, "ok": True, "detail": str(detail or "")})
            self.say(f"PASS {name} {detail or ''}")
        except NotRun as why:
            self.results.append({"step": name, "ok": None, "detail": f"not run: {why}"})
            self.say(f"NOT RUN {name}: {why}")
        except Exception as exc:  # keep going: every result is wanted
            self.results.append({"step": name, "ok": False, "detail": f"{type(exc).__name__}: {exc}"})
            self.say(f"FAIL {name}: {type(exc).__name__}: {exc}")
            self.say(traceback.format_exc())

    def info(self, name, text):
        self.say(f"INFO {name}: {text}")
        self.results.append({"step": name, "ok": None, "detail": text})

    def need(self, state, key, step):
        """The value an earlier step stored, or NotRun naming that step."""
        if key not in state:
            raise NotRun(f"'{step}' did not succeed")
        return state[key]

    def finish(self):
        (self.out / "results.json").write_text(json.dumps(self.results, indent=1), encoding="utf-8")
        failed = [r for r in self.results if r["ok"] is False]
        not_run = [r for r in self.results if str(r["detail"]).startswith("not run:")]
        head = "BLOCK OF OUTGOING CONNECTIONS: " + self.offline
        (self.out / "SUMMARY.txt").write_text(
            head + "\n" + f"{len([r for r in self.results if r['ok']])} passed, {len(failed)} failed, "
            f"{len(not_run)} not run\n" + "\n".join("FAILED: " + r["step"] for r in failed) + "\n",
            encoding="utf-8")
        self.say("\n" + head)
        self.say(f"{len([r for r in self.results if r['ok']])} passed, {len(failed)} failed, {len(not_run)} not run")
        for r in failed:
            self.say("  FAILED: " + r["step"])
        for r in not_run:
            self.say("  NOT RUN: " + r["step"])
        self.log.close()
        return 1 if failed or not self.offline.startswith("PROVEN") else 0


def sh(args, **kw):
    kw.setdefault("capture_output", True)
    kw.setdefault("text", True)
    kw.setdefault("encoding", "utf-8")
    kw.setdefault("errors", "replace")
    kw.setdefault("timeout", 180)
    return subprocess.run(args, **kw)


def edge_path():
    for base in (os.environ.get("ProgramFiles(x86)"), os.environ.get("ProgramFiles")):
        if base:
            p = Path(base) / "Microsoft/Edge/Application/msedge.exe"
            if p.is_file():
                return p
    raise RuntimeError("Microsoft Edge not found")


def get(url, timeout=10):
    with urllib.request.urlopen(url, timeout=timeout) as r:
        return r.status, r.read()


def wait_for(path, pattern_fn, seconds=60, proc=None):
    """Wait until `pattern_fn(text of the log)` is true. On a timeout say what is known: whether
    the log file exists at all (a redirect to a folder that is not there makes cmd print an error
    and not run the program), how big it is, and whether the process has ended."""
    path = Path(path)
    end = time.time() + seconds
    text, error = "", None
    while time.time() < end:
        try:
            text = path.read_text(encoding="utf-8", errors="replace")
            error = None
        except OSError as exc:
            text, error = "", exc
        found = pattern_fn(text)
        if found:
            return found
        if proc is not None and proc.poll() is not None and not text:
            break
        time.sleep(0.5)
    known = "the log file does not exist" if error else f"the log file exists, {len(text)} characters"
    if proc is not None:
        code = proc.poll()
        known += "; the process is still running" if code is None else f"; the process ended with code {code}"
    raise TimeoutError(f"nothing useful in {path} after {seconds}s ({known}): {text[-400:]!r}")


def extract(zip_path, dest):
    dest.mkdir(parents=True)
    with zipfile.ZipFile(zip_path) as z:
        z.extractall(dest)
    kit = dest / "Kalq"
    assert (kit / "Start Kalq.bat").is_file(), "zip did not hold Kalq/Start Kalq.bat"
    return kit


def kill_tree(pid):
    sh(["taskkill", "/PID", str(pid), "/T", "/F"])


def studio_pids():
    out = sh(["tasklist", "/FI", "IMAGENAME eq kalq-studio.exe", "/FO", "CSV", "/NH"]).stdout
    return [int(row.split('","')[1]) for row in out.splitlines() if row.startswith('"kalq-studio.exe"')]


def start_bat(kit, log, extra="--no-open", env_user=None):
    """Start `Start Kalq.bat` through cmd as a double click does; returns the cmd process."""
    env = dict(os.environ, KALQ_EXTRA_ARGS=extra)
    bat = Path(kit).resolve() / "Start Kalq.bat"
    log = Path(log).resolve()  # cmd runs in the kit folder: a relative log path would be made there
    log.parent.mkdir(parents=True, exist_ok=True)
    # cmd /c ""path with space\x.bat"" > log 2>&1  (stdin is empty, so the final pause ends)
    cmdline = f'cmd.exe /c ""{bat}" > "{log}" 2>&1"'
    return subprocess.Popen(cmdline, cwd=str(Path(kit).resolve()), env=env, stdin=subprocess.DEVNULL,
                            creationflags=getattr(subprocess, "CREATE_NEW_PROCESS_GROUP", 0))


def stop_and_confirm(proc, port):
    kill_tree(proc.pid)
    end = time.time() + 15
    while time.time() < end:
        try:
            socket.create_connection(("127.0.0.1", port), timeout=1).close()
        except OSError:
            return "port closed after stop"
        time.sleep(0.5)
    raise AssertionError(f"port {port} still answers 15 s after the stop")


def screenshot(url, target, width=1280, height=900):
    target = Path(target).resolve()  # Edge's own folder is another one: a relative target is lost
    target.parent.mkdir(parents=True, exist_ok=True)
    profile = Path(os.environ.get("RUNNER_TEMP", ".")).resolve() / ("edge-profile-" + secrets.token_hex(4))
    args = [str(edge_path()), "--headless=new", "--disable-gpu", "--hide-scrollbars", "--no-first-run",
            "--no-default-browser-check", f"--user-data-dir={profile}", f"--window-size={width},{height}",
            "--virtual-time-budget=15000", f"--screenshot={target}", url]
    r = sh(args, timeout=120)
    size = Path(target).stat().st_size if Path(target).exists() else 0
    if size < 5000:
        raise AssertionError(f"no usable picture ({size} bytes) for {url}: {r.stdout[-300:]} {r.stderr[-300:]}")
    return f"{target.name}: {size} bytes"


# ---------------------------------------------------------------- the steps
def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--zip", required=True, type=Path)
    ap.add_argument("--out", required=True, type=Path)
    ap.add_argument("--work", type=Path, default=Path(os.environ.get("RUNNER_TEMP", "work-smoke")))
    ap.add_argument("--skip-normal-user", action="store_true")
    args = ap.parse_args()
    if os.name != "nt":
        sys.exit("smoke.py needs Windows")
    run = Run(args.out)
    pics = run.out / "pictures"
    work = args.work.resolve()
    state = {}

    run.step("extract the zip into a folder with a space and a letter like u-umlaut",
             lambda: state.setdefault("kit", extract(args.zip, work / FOLDER)) and str(state["kit"]))
    kit = state.get("kit")
    if kit is None:
        return run.finish()
    prog = kit / "program"
    exes = [prog / n for n in ("kalq.exe", "kalq-mcp.exe", "kalq-studio.exe")]

    # -- the second copy for the normal user is made before the firewall rules, so it is blocked too
    normal_root = Path("C:/kalq-normal")
    if not args.skip_normal_user:
        def second_copy():
            state["kit2"] = extract(args.zip, normal_root / FOLDER)
            return str(state["kit2"])
        run.step("extract a second copy for a normal user", second_copy)

    # -- online control and the block
    probe = run.out / "probe" / "kalq-probe-curl.exe"

    def control():
        probe.parent.mkdir(exist_ok=True)
        sh(["cmd", "/c", "copy", r"C:\Windows\System32\curl.exe", str(probe)])
        r = sh([str(probe), "-sS", "--max-time", "20", "-o", "NUL", "-w", "%{http_code}", "https://example.com/"])
        if r.stdout.strip() != "200":
            raise AssertionError(f"control request failed before the block ({r.stdout!r} {r.stderr[-200:]!r}): "
                                 "the block cannot be shown to work")
        d = sh([str(edge_path()), "--headless=new", "--disable-gpu", "--no-first-run",
                f"--user-data-dir={work / 'edge-control'}", "--virtual-time-budget=8000",
                "--dump-dom", "https://example.com/"], timeout=90)
        if "Example Domain" not in d.stdout:
            raise AssertionError("Edge could not reach example.com before the block")
        state["control"] = True
        return "curl copy and Edge reach the internet before the block"
    run.step("control: the internet is reachable before any block", control)

    def fw_text():
        ps = ("Get-Service MpsSvc | Format-List Name,Status,StartType | Out-String -Width 200; "
              "Get-NetFirewallProfile | Format-Table Name,Enabled,DefaultInboundAction,DefaultOutboundAction "
              "-AutoSize | Out-String -Width 200")
        r = sh(["powershell", "-NoProfile", "-Command", ps])
        return (r.stdout + r.stderr).strip()

    def firewall_on():
        before = fw_text()
        run.say("firewall before:\n" + before)
        (run.out / "firewall-state.txt").write_text("BEFORE\n" + before + "\n", encoding="utf-8")
        sh(["powershell", "-NoProfile", "-Command", "Start-Service MpsSvc -ErrorAction SilentlyContinue"])
        r = sh(["powershell", "-NoProfile", "-Command",
                "Set-NetFirewallProfile -Profile Domain,Private,Public -Enabled True"])
        after = fw_text()
        run.say("firewall after:\n" + after)
        with open(run.out / "firewall-state.txt", "a", encoding="utf-8") as f:
            f.write("\nAFTER (Set-NetFirewallProfile rc=%s %s)\n%s\n" % (r.returncode, r.stderr.strip(), after))
        if r.returncode != 0 or re.search(r"\b(False|Disabled)\b", after.split("Name")[-1]):
            raise AssertionError("the Windows Firewall could not be switched on for all profiles: " + after[-300:])
        state["firewall_on"] = True
        return "Domain, Private and Public profiles are on"
    run.step("firewall: print its state, switch all profiles on (throwaway machine)", firewall_on)

    def block():
        targets = list(exes) + [probe, edge_path()]
        if state.get("kit2"):
            targets += [state["kit2"] / "program" / n for n in ("kalq.exe", "kalq-mcp.exe", "kalq-studio.exe")]
        for i, t in enumerate(targets):
            r = sh(["netsh", "advfirewall", "firewall", "add", "rule", f"name=kalq-test-block-{i}",
                    "dir=out", "action=block", f"program={t}", "enable=yes", "profile=any"])
            if r.returncode != 0:
                raise AssertionError(f"could not add rule for {t}: {r.stdout} {r.stderr}")
        listing = sh(["netsh", "advfirewall", "firewall", "show", "rule", "name=all", "dir=out", "verbose"]).stdout
        (run.out / "firewall-rules.txt").write_text(
            "\n".join(b for b in listing.split("\n\n") if "kalq-test-block" in b), encoding="utf-8")
        state["rules"] = True
        return f"{len(targets)} outgoing block rules added (loopback is not filtered by Windows Firewall)"
    run.step("block outgoing connections for the Kalq programs and Edge", block)

    def prove_block():
        run.need(state, "rules", "block outgoing connections for the Kalq programs and Edge")
        run.need(state, "control", "control: the internet is reachable before any block")
        r = sh([str(probe), "-sS", "--max-time", "15", "-o", "NUL", "-w", "%{http_code}", "https://example.com/"])
        if r.returncode == 0 and r.stdout.strip() == "200":
            run.offline = ("NOT PROVEN: the blocked copy of curl still reached example.com "
                           f"(firewall switched on by this run: {bool(state.get('firewall_on'))})")
            raise AssertionError("the blocked curl copy still reached example.com: the block does not work")
        d = sh([str(edge_path()), "--headless=new", "--disable-gpu", "--no-first-run",
                f"--user-data-dir={work / 'edge-blocked'}", "--virtual-time-budget=8000",
                "--dump-dom", "https://example.com/"], timeout=90)
        if "Example Domain" in d.stdout:
            run.offline = "NOT PROVEN: blocked Edge still reached example.com"
            raise AssertionError("blocked Edge still reached example.com")
        run.offline = (f"PROVEN: before the block curl and Edge reached example.com; after it curl failed "
                       f"(exit {r.returncode}) and Edge showed no page")
        return f"blocked curl copy: exit {r.returncode} {r.stderr.strip()[:120]!r}; blocked Edge: no page"
    run.step("proof: a request that must fail does fail", prove_block)

    # -- command line
    def sales():
        r = sh([str(prog / "kalq.exe"), "--project", str(prog / "example-projects/sales"),
                "eval", "=SUM(Sales[Amount])"])
        if r.returncode != 0 or not re.search(r"\b230\b", r.stdout):
            raise AssertionError(f"sales eval gave rc={r.returncode} {r.stdout!r} {r.stderr!r}")
        return "sales: 230"
    run.step("sales example gives 230", sales)

    def garden():
        r = sh([str(prog / "kalq.exe"), "--project", str(prog / "example-projects/garden"), "query",
                "SELECT Crop, sum(Kilos) AS Total FROM Harvest GROUP BY Crop ORDER BY Total DESC"])
        got = garden_totals(r.stdout)
        if got != GARDEN:
            raise AssertionError(f"garden gave {got} (rc={r.returncode}) from {r.stdout!r} {r.stderr!r}")
        return "garden: " + ", ".join(f"{k} {v}" for k, v in got.items())
    run.step("garden example gives Corn 120, Beans 56, Chard 45, Kale 28, Peas 26", garden)

    # -- start through the .bat
    def first_start():
        log = run.out / "start-1.log"
        proc = start_bat(kit, log)
        state["proc"] = proc
        port, token = wait_for(log, find_url, proc=proc)
        state["port"], state["token"] = port, token
        status, body = get(f"http://127.0.0.1:{port}/")
        if status != 200 or not body:
            raise AssertionError(f"page gave {status}")
        text = log.read_text(encoding="utf-8", errors="replace")
        for words in ("LEAVE THIS WINDOW OPEN", "CLOSE THIS WINDOW"):
            if words not in text:
                raise AssertionError(f"the window does not say {words!r}")
        return f"page answered 200 on port {port}, {len(body)} bytes"
    run.step("Start Kalq.bat through cmd: the page answers 200 and the window says what to do", first_start)

    def loopback():
        run.need(state, "port", "Start Kalq.bat through cmd: the page answers 200 and the window says what to do")
        pids = studio_pids()
        if not pids:
            raise AssertionError("no kalq-studio.exe running")
        net = sh(["netstat", "-ano", "-p", "TCP"]).stdout
        addrs = [a for p in pids for a in listening_addresses(net, p)]
        if not only_loopback(addrs):
            raise AssertionError(f"listening on {addrs}")
        return f"listening only on {addrs}"
    run.step("the port is open on 127.0.0.1 only", loopback)

    def studio_picture():
        run.need(state, "port", "Start Kalq.bat through cmd: the page answers 200 and the window says what to do")
        return screenshot(f"http://127.0.0.1:{state['port']}/?token={state['token']}",
                          pics / "01-studio-first-page.png")
    run.step("picture: Studio first page at 1280 px", studio_picture)
    run.step("picture: the Start here page at 1280 px", lambda: screenshot(
        (kit / "Start here.html").as_uri(), pics / "02-start-here-page.png"))
    def stop_first():
        run.need(state, "port", "Start Kalq.bat through cmd: the page answers 200 and the window says what to do")
        return stop_and_confirm(state["proc"], state["port"])
    run.step("stop it", stop_first)

    def restart():
        log = run.out / "start-2.log"
        proc = start_bat(kit, log)
        port, _ = wait_for(log, find_url, proc=proc)
        status, _ = get(f"http://127.0.0.1:{port}/")
        if status != 200:
            raise AssertionError(f"second start gave {status}")
        return stop_and_confirm(proc, port) + f"; second start answered 200 on port {port}"
    run.step("start it again", restart)

    def taken():
        holder = socket.socket()
        holder.bind(("127.0.0.1", 0))
        holder.listen(1)
        port = holder.getsockname()[1]
        try:
            direct = sh([str(prog / "kalq-studio.exe"), "--project", str(prog / "example-projects/garden"),
                         "--port", str(port), "--no-open"])
            if direct.returncode == 0 or "already in use" not in direct.stderr:
                raise AssertionError(f"direct start: rc={direct.returncode} stderr={direct.stderr!r}")
            log = run.out / "start-taken.log"
            proc = start_bat(kit, log, extra=f"--no-open --port {port}")
            text = wait_for(log, lambda t: t if "Press any key" in t else None, seconds=30, proc=proc)
            proc.wait(timeout=30)
        finally:
            holder.close()
        for words in ("already in use", "Kalq could not start", "another copy"):
            if words not in text:
                raise AssertionError(f"the window lacks {words!r}: {text!r}")
        return "both the program and the .bat say the port is in use, in words"
    run.step("start while the port is taken: a message a person understands", taken)

    # -- chart picture (a chart page written by kalq, opened in Edge: Studio itself cannot be clicked headless)
    def chart():
        html = run.out / "garden-chart.html"
        r = sh([str(prog / "kalq.exe"), "--project", str(prog / "example-projects/garden"), "chart",
                "--spec", str(prog / "example-projects/garden/charts/by_crop.yaml"), "--out", str(html)])
        if r.returncode != 0 or not html.is_file():
            r = sh([str(prog / "kalq.exe"), "--project", str(prog / "example-projects/garden"), "chart", "Harvest",
                    "--mark", "bar", "--x", "Crop", "--y", "Kilos", "--agg", "sum",
                    "--title", "Which vegetable gave the most? (kilos picked)", "--out", str(html)])
        if r.returncode != 0 or not html.is_file():
            raise AssertionError(f"kalq chart failed: {r.stdout!r} {r.stderr!r}")
        return screenshot(html.as_uri(), pics / "03-garden-chart.png")
    run.step("picture: the garden chart at 1280 px", chart)

    # -- My tables: the import of an own CSV was the first fault found on Windows (a path with
    # \\?\ whose ? DuckDB read as a wildcard); it is a real step now, so a still broken import is red.
    def my_tables():
        mine = kit / "My tables"
        csv = mine / "own.csv"
        csv.write_text("Item,Amount\nA,1\nB,2\n", encoding="utf-8")
        r = sh([str(prog / "kalq.exe"), "--project", str(mine), "import", str(csv)])
        if r.returncode != 0:
            raise AssertionError(f"import of an own CSV failed rc={r.returncode} {r.stdout.strip()[:300]!r} {r.stderr.strip()[:400]!r}")
        q = sh([str(prog / "kalq.exe"), "--project", str(mine), "eval", "=SUM(own[Amount])"])
        if q.returncode != 0 or not re.search(r"\b3\b", q.stdout):
            raise AssertionError(f"SUM of the imported table gave rc={q.returncode} {q.stdout.strip()[:100]!r} {q.stderr.strip()[:400]!r}, expected 3")
        return "own.csv imported into My tables and summed to 3"
    run.step("My tables: import an own CSV and sum it", my_tables)

    # -- normal user
    if state.get("kit2"):
        normal_user(run, state["kit2"], normal_root)
    return run.finish()


def normal_user(run, kit2, root):
    password = "Kq!" + secrets.token_urlsafe(18)
    print(f"::add-mask::{password}")
    state = {}

    def make_user():
        sh(["net", "user", USER, "/delete"])
        r = sh(["net", "user", USER, password, "/add", "/y"])
        if r.returncode != 0:
            raise AssertionError(r.stdout + r.stderr)
        r = sh(["icacls", str(root), "/grant", f"{USER}:(OI)(CI)M", "/T", "/C", "/Q"])
        if r.returncode != 0:
            raise AssertionError(r.stdout + r.stderr)
        admins = sh(["net", "localgroup", "Administrators"]).stdout
        if USER in admins.lower().split():
            raise AssertionError("the test user is an administrator")
        return "local user without administrator rights created"
    run.step("create a normal (non-administrator) user", make_user)

    def start_as_user():
        log = Path(root).resolve() / "start-user.log"
        bat = Path(kit2).resolve() / "Start Kalq.bat"
        # The user's own environment is used, so the extra argument is set inside the command line.
        argument = f'/c "set "KALQ_EXTRA_ARGS=--no-open" && "{bat}" > "{log}" 2>&1"'
        # Without its own module paths (see `windows_powershell_env`) this call had no password and
        # waited for somebody to type one. Now the first error ends it. PowerShell's own output
        # goes to FILES, not pipes, so that a program started for the user cannot hold a pipe open
        # and keep this script waiting for the end of the output.
        svc = sh(["powershell", "-NoProfile", "-Command",
                  "Get-Service seclogon | Format-List Name,Status,StartType | Out-String"])
        run.say("Secondary Logon service: " + svc.stdout.strip().replace("\n", " | "))
        sh(["powershell", "-NoProfile", "-Command", "Start-Service seclogon -ErrorAction SilentlyContinue"])
        ps = (
            "$ErrorActionPreference = 'Stop'; "
            "$pw = ConvertTo-SecureString $env:KALQ_TEST_PW -AsPlainText -Force; "
            f"$c = New-Object System.Management.Automation.PSCredential('{USER}', $pw); "
            f"$p = Start-Process -FilePath 'cmd.exe' -ArgumentList '{argument}' "
            f"-Credential $c -LoadUserProfile -WorkingDirectory '{root}' -WindowStyle Hidden -PassThru; "
            "Write-Output ('PID=' + $p.Id)")
        out_file, err_file = Path(root).resolve() / "ps-out.txt", Path(root).resolve() / "ps-err.txt"
        with open(out_file, "w") as fo, open(err_file, "w") as fe:
            proc = subprocess.Popen(["powershell", "-NoProfile", "-NonInteractive", "-Command", ps],
                                    stdin=subprocess.DEVNULL, stdout=fo, stderr=fe,
                                    env=dict(windows_powershell_env(os.environ), KALQ_TEST_PW=password))
            try:
                proc.wait(timeout=90)
                waited = f"PowerShell ended with code {proc.returncode}"
            except subprocess.TimeoutExpired:
                waited = "PowerShell did not end within 90 s and was stopped"
                kill_tree(proc.pid)
        said = out_file.read_text(encoding="utf-8", errors="replace") + err_file.read_text(
            encoding="utf-8", errors="replace")
        run.say(f"{waited}; its output: {said.strip()[:600]!r}")
        m = re.search(r"PID=(\d+)", said)
        if not m:
            raise AssertionError(f"could not start as the user ({waited}): {said.strip()[:600]!r}")
        state["pid"] = int(m.group(1))
        port, _ = wait_for(log, find_url, seconds=90)
        state["port"] = port
        status, _ = get(f"http://127.0.0.1:{port}/")
        if status != 200:
            raise AssertionError(f"page gave {status}")
        who = sh(["tasklist", "/V", "/FI", "IMAGENAME eq kalq-studio.exe", "/FO", "CSV", "/NH"]).stdout
        if USER not in who.lower():
            raise AssertionError(f"kalq-studio.exe does not run as {USER}: {who!r}")
        return f"as {USER}: page answered 200 on port {port}"
    run.step("start as the normal user: the page answers 200", start_as_user)

    def stop_user():
        run.need(state, "port", "start as the normal user: the page answers 200")
        try:
            return stop_and_confirm(type("P", (), {"pid": state["pid"]})(), state["port"])
        finally:
            try:
                (run.out / "start-user.log").write_bytes((root / "start-user.log").read_bytes())
            except OSError:
                pass
    run.step("stop it (normal user)", stop_user)
    sh(["net", "user", USER, "/delete"])


if __name__ == "__main__":
    sys.exit(main())
