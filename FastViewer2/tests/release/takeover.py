# READINESS B6(b), the user's decision of 19 Dec: a beta copy (FastViewer2.exe) that finds the final 2.0.0 updates
# itself into the real FastViewer.exe, takes over from 1.x (1.x kept in "FastViewer 1.x" for Go back) and the beta copy
# goes away: one copy left. Hidden and silent, never reaching GitHub: FastViewer2-system's tests\server.py plays GitHub
# on 127.0.0.1 with FAKE local releases only.
#   py -I tests\release\takeover.py
# The release list: v2.0.0 (a normal release: FastViewer-2.0.0.zip with FastViewer.exe at its root = this build made
# with FV_VERSION=2.0.0, app\target-fake200), v2.0.0-beta.4 (pre-release) and v1.33.0.
# Cases (each in its own scratch folder under tests\results\release\takeover\<case>):
#   with1x   the beta in beta\, a 1.33 copy in old1x\FastViewer.exe (found through --v1-exe, the test stand-in for 1.x's
#            "Open with" registration): 2.0.0 ends as old1x\FastViewer.exe, 1.33 byte for byte in
#            old1x\FastViewer 1.x\FastViewer.exe, the beta's folder gone
#   no1x     no 1.x known: 2.0.0 ends as beta\FastViewer.exe, no FastViewer2.exe left, the zip's texts stay
#   old      with1x with --takeover-old (the control: 2.0.0 lands as beta\FastViewer2.exe) -> must FAIL
import hashlib, json, os, pathlib, shutil, subprocess, sys, time, zipfile

here = pathlib.Path(__file__).parent
tests = here.parent
F = tests.parent
out = tests / "results" / "release" / "takeover"
beta_build = F / "app" / "target" / "release" / "FastViewer2.exe"
final_build = F / "app" / "target-fake200" / "release" / "FastViewer2.exe"
# (the final check, 20 Dec: FV_BETA_EXE = the published beta.4 exe, FV_FINAL_EXE = the real 2.0.0 build, so the
# road beta.4 -> 2.0.0 runs with the two real programs)
import os as _os0
if _os0.environ.get("FV_BETA_EXE"):
    beta_build = pathlib.Path(_os0.environ["FV_BETA_EXE"])
if _os0.environ.get("FV_FINAL_EXE"):
    final_build = pathlib.Path(_os0.environ["FV_FINAL_EXE"])
server = F.parent / "FastViewer2-system" / "tests" / "server.py"
# (20 Dec 2026: the FastViewer.exe beside the project is 1.34.0 now; the released 1.33.0 comes out of its zip.
# FV_V1_EXE = another 1.x to take over from, e.g. that 1.34.0. Copied into the scratch folders, never started.)
import zipfile
if os.environ.get("FV_V1_EXE"):
    v133 = pathlib.Path(os.environ["FV_V1_EXE"])
else:
    _x = F / "tests" / "results" / "release" / "v133-exe"
    _x.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(F.parent / "FastViewer-1.33.0.zip") as _z:
        _z.extract("FastViewer.exe", _x)
    v133 = _x / "FastViewer.exe"

def sha(p):
    return hashlib.sha256(pathlib.Path(p).read_bytes()).hexdigest()

def version_of(exe):
    r = subprocess.run(["powershell", "-NoProfile", "-Command", f"(Get-Item -LiteralPath '{exe}').VersionInfo.ProductVersion"],
                       capture_output=True, text=True, creationflags=subprocess.CREATE_NO_WINDOW)
    return r.stdout.strip()

def running_in(folder):
    r = subprocess.run(["powershell", "-NoProfile", "-Command",
                        f"@(Get-Process FastViewer* -ErrorAction SilentlyContinue | Where-Object {{ $_.Path -like '{folder}\\*' }}).Count"],
                       capture_output=True, text=True, creationflags=subprocess.CREATE_NO_WINDOW)
    return r.stdout.strip() not in ("", "0")

assert version_of(v133).startswith("1.3"), version_of(v133)
assert version_of(final_build) == "2.0.0", version_of(final_build)
if out.exists():
    shutil.rmtree(out)
srv = out / "srv"
srv.mkdir(parents=True)
final_zip = srv / "FastViewer-2.0.0.zip"
with zipfile.ZipFile(final_zip, "w", zipfile.ZIP_DEFLATED) as zf:
    zf.write(final_build, "FastViewer.exe")
    zf.writestr("What's new.txt", "2.0.0 test notes\r\n")
beta_zip = srv / "FastViewer2-2.0.0-beta.4.zip"
with zipfile.ZipFile(beta_zip, "w", zipfile.ZIP_DEFLATED) as zf:
    zf.write(beta_build, "FastViewer2.exe")
v1_zip = srv / "FastViewer-1.33.0.zip"
with zipfile.ZipFile(v1_zip, "w") as zf:
    zf.writestr("FastViewer.exe", b"MZ not a real exe")
releases = [
    {"tag": "v2.0.0", "prerelease": False, "draft": False, "body": "2.0.0", "assets": [{"name": final_zip.name, "file": str(final_zip), "digest": True}]},
    {"tag": "v2.0.0-beta.4", "prerelease": True, "draft": False, "body": "beta 4", "assets": [{"name": beta_zip.name, "file": str(beta_zip), "digest": True}]},
    {"tag": "v1.33.0", "prerelease": False, "draft": False, "body": "1.33", "assets": [{"name": v1_zip.name, "file": str(v1_zip), "digest": True}]},
]
(srv / "scenario.json").write_text(json.dumps({"releases": releases, "api": "ok", "page": "ok", "download": "ok"}, indent=1), encoding="utf-8")
portfile = out / "port.txt"
sp = subprocess.Popen(["py", "-I", str(server), "--root", str(srv), "--portfile", str(portfile)], creationflags=subprocess.CREATE_NO_WINDOW)
for _ in range(50):
    if portfile.exists() and portfile.read_text().strip():
        break
    time.sleep(0.1)
port = portfile.read_text().strip()
photo = tests / "photos" / "IMG_1001.jpg"
report, fails = [], 0
want_1x = sha(v133)
CASES = [("with1x", True, []), ("other", True, []), ("no1x", False, []), ("old", True, ["--takeover-old"])]
# (FV_SHOW=1: the windows on the real screen, for the visible batch; FV_ONLY=with1x: one case)
import os as _os
if _os.environ.get("FV_ONLY"):
    CASES = [c for c in CASES if c[0] in _os.environ["FV_ONLY"].split(",")]
if _os.environ.get("FV_SHOW"):
    CASES = [(n, w, m + ["--show"]) for n, w, m in CASES]
try:
    for name, with1x, more in CASES:
        d = out / name
        bdir = d / "beta"
        bdir.mkdir(parents=True)
        shutil.copy2(beta_build, bdir / "FastViewer2.exe")
        # the beta's own texts as its zip had them (they name FastViewer at their top: only those are removed)
        (bdir / "What's new.txt").write_text("FastViewer 2.0.0-beta.3 (December 2026)\r\n=====\r\n\r\nbeta notes\r\n", encoding="utf-8-sig")
        (bdir / "Third-party licences.txt").write_text("Third-party licences\r\n\r\nFastViewer is MIT licensed. It contains these libraries\r\n", encoding="utf-8-sig")
        # "other": the beta was unpacked into a folder with someone else's LICENSE.txt (review 19 Dec): it stays
        theirs = "Some other project\r\nCopyright (c) someone else\r\n"
        if name == "other":
            (bdir / "LICENSE.txt").write_bytes(theirs.encode())
        args_1x = []
        if with1x:
            (d / "old1x").mkdir()
            shutil.copy2(v133, d / "old1x" / "FastViewer.exe")
            args_1x = ["--v1-exe", str(d / "old1x" / "FastViewer.exe")]
        (d / "settings.ini").write_text("autoplay=0\r\nvolume=0.8\r\n", encoding="utf-8")
        exe = bdir / "FastViewer2.exe"
        log = d / "update.log"
        args = [str(exe), "--test", "update", "--log", str(log), "--settings", str(d / "settings.ini"), "--out", str(d),
                "--update-port", port, "--update-state", str(d / "update.txt"), "--errors", str(d / "errors.txt"),
                "--no-beta-card"] + args_1x + more + [str(photo)]
        t0 = time.time()
        p = subprocess.Popen(args)
        try:
            p.wait(120)
        except subprocess.TimeoutExpired:
            p.kill()
            report.append(f"{name}: the beta copy TIMED OUT")
        for _ in range(150):
            if not running_in(str(d)):
                break
            time.sleep(0.2)
        time.sleep(1)
        old_log = log.read_text(encoding="utf-8", errors="replace") if log.exists() else ""
        nl = pathlib.Path(str(log) + ".new.txt")
        new_log = nl.read_text(encoding="utf-8", errors="replace") if nl.exists() else ""
        files = sorted(str(f.relative_to(d)) for f in d.rglob("*") if f.is_file() and f.suffix in (".exe", ".txt") and "update" not in f.name and f.name not in ("errors.txt", "port.txt"))
        target = (d / "old1x" / "FastViewer.exe") if with1x else (bdir / "FastViewer.exe")
        ver = version_of(target) if target.exists() else "(none)"
        checks = [("2.0.0 at " + str(target.relative_to(d)), ver == "2.0.0"),
                  ("the new copy started by the update", "running 2.0.0" in new_log and "started by an update: true" in new_log),
                  ("no FastViewer2.exe left", not (bdir / "FastViewer2.exe").exists()),
                  ("no ACTIVE window", "ACTIVE window" not in old_log + new_log),
                  ("no panic", "panic" not in (old_log + new_log).lower())]
        if with1x:
            kept = d / "old1x" / "FastViewer 1.x" / "FastViewer.exe"
            checks.append(("1.33 kept byte for byte in FastViewer 1.x", kept.exists() and sha(kept) == want_1x))
            if name == "other":
                checks.append(("their LICENSE.txt kept, the rest of the beta gone", (bdir / "LICENSE.txt").exists() and (bdir / "LICENSE.txt").read_bytes() == theirs.encode() and sorted(x.name for x in bdir.iterdir()) == ["LICENSE.txt"]))
            else:
                checks.append(("the beta's folder is gone", not bdir.exists()))
            checks.append(("How to go back.txt beside the kept 1.33", (d / "old1x" / "FastViewer 1.x" / "How to go back.txt").exists()))
            checks.append(("no .old left beside 2.0.0", not (d / "old1x" / "FastViewer.exe.old").exists()))
        else:
            checks.append(("the zip's texts stay beside 2.0.0", (bdir / "What's new.txt").exists()))
        ok = all(c for _, c in checks)
        fails += (not ok) if name != "old" else ok   # the control must fail
        verdict = ("ok  " if ok else "FAIL") if name != "old" else ("ok   (control failed as it must)" if not ok else "FAIL (control passed: the test sees nothing)")
        report.append(f"{verdict} {name}: {time.time() - t0:.1f} s; {target.name} {ver}; files {files}")
        for what, c in checks:
            report.append(f"     {'ok    ' if c else 'FAILED'} {what}")
        for l in (old_log.splitlines() + ["---"] + new_log.splitlines()):
            if "update:" in l or "beta" in l or "FAILED" in l or "ACTIVE" in l or l == "---":
                report.append("     | " + l.strip()[:200])
finally:
    sp.kill()
report.insert(0, f"takeover: {len(CASES) - fails} of {len(CASES)} as expected (port {port})")
(out / "result.txt").write_text("\n".join(report) + "\n", encoding="utf-8")
print("\n".join(report))
sys.exit(1 if fails else 0)
