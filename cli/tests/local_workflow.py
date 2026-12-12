"""Exercise the normal command line against disposable offline datasets."""
import concurrent.futures
import json
import os
from pathlib import Path
import shlex
import subprocess
import sys
import tempfile
import uuid
import zipfile


def run_suite(exe, root):
    def run(*args, body=b"", rc=0, env=None):
        p = subprocess.run([exe, "--root", root, *args], input=body, capture_output=True,
                           env=env, timeout=40)
        assert p.returncode == rc, (args, p.returncode, p.stdout, p.stderr)
        return p

    def result(*args, **kwargs):
        return json.loads(run("--json", *args, **kwargs).stdout)

    assert not result("doctor")["initialized"]
    assert b"export" in run("--help").stdout
    assert run("--version").stdout.startswith(b"mxm ")
    assert not (root / "site.djhx.memo.cli").exists()
    run("--sync", "new", rc=2)
    assert not (root / "site.djhx.memo.cli").exists()
    space = result("space", "current")["id"]
    assert result("space", "list")[0]["id"] == space
    assert result("space", "use", "local")["id"] == space
    assert result("doctor")["healthy"]
    run("--space", str(uuid.uuid4()), "new", rc=1)
    note = result("--space", space, "new", body="会议\n- [ ] check".encode())
    nid = note["note_id"]
    assert result("search", "会议", "--all-spaces")["hits"][0]["note_id"] == nid
    assert result("append", nid, "--expected-generation", note["generation"], body=b"\nend")["note_id"] == nid
    result("task", "toggle", nid, "--line", "2")
    assert run("show", nid).stdout == "会议\n- [x] check\nend".encode()
    result("edit", nid, "--expected-generation", "1", body=b"stale", rc=1)
    run("new", rc=1)
    blank = result("new", body=b"temporary")["note_id"]
    result("edit", blank)
    assert run("show", blank).stdout == b""

    # The editor invokes a second mxm before returning to the first process.
    script = root / "editor with spaces.py"
    script.write_text(
        "import os,sys,subprocess,pathlib\n"
        "p=pathlib.Path(sys.argv[1]); p.write_bytes(b'my draft')\n"
        "subprocess.run([os.environ['TEST_EXE'],'--root',os.environ['TEST_ROOT'],'edit',"
        "os.environ['TEST_NOTE']],input=b'other writer',stdout=subprocess.DEVNULL,check=True)\n",
        encoding="utf-8")
    quote = subprocess.list2cmdline if os.name == "nt" else shlex.join
    env = dict(os.environ, VISUAL=quote([sys.executable, str(script)]),
               TEST_EXE=str(exe), TEST_ROOT=str(root), TEST_NOTE=nid)
    conflict = run("--json", "edit", nid, "--editor", env=env, rc=1)
    assert json.loads(conflict.stdout)["error"]["code"] == "LOCAL_GENERATION_CONFLICT"
    draft, = root.rglob("mxm-*.md")
    assert draft.read_bytes() == b"my draft" and str(draft).encode() in conflict.stderr
    assert run("show", nid).stdout == b"other writer"

    missing = str(uuid.uuid4())
    rows = result("delete", nid, missing, blank, rc=1)["results"]
    assert [r["ok"] for r in rows] == [True, False, True]
    assert rows[1]["error"]["code"] == "NOT_FOUND"
    assert nid in {n["id"] for n in result("list", "--deleted")}
    assert result("search", "writer", "--include-deleted")["hits"][0]["deleted"]
    result("restore", nid)
    run("purge", blank, rc=1)
    assert result("purge", blank, "--yes")["results"][0]["purge_state"] == "purged"
    run("edit", blank, body=b"resurrect", rc=1)
    source = root / "带 空格.md"
    source.write_bytes(b"\xef\xbb\xbfMarkdown\r\n")
    imported = result("import", source)["note_id"]
    dest = root / "single file.md"
    result("export", imported, "--output", dest)
    assert dest.read_bytes() == b"Markdown\n"
    run("export", nid, "--output", dest, rc=1)
    assert dest.read_bytes() == b"Markdown\n"
    archive = root / "space.zip"
    result("export", "--output", archive)
    with zipfile.ZipFile(archive) as z:
        assert z.read(f"{imported}.md") == b"Markdown\n"
    # Multiple processes start together, including first use of a fresh root.
    other = root / "second context"
    def create(i):
        return subprocess.run([exe, "--root", other, "--json", "new"], input=str(i).encode(),
                              capture_output=True, timeout=40)
    with concurrent.futures.ThreadPoolExecutor(max_workers=6) as pool:
        attempts = list(pool.map(create, range(8)))
    committed = set()
    for p in attempts:
        row = json.loads(p.stdout)
        if p.returncode == 0:
            committed.add(row["note_id"])
        else:
            assert p.returncode == 1 and row["error"]["code"] == "DATASET_BUSY", row
    found = json.loads(subprocess.check_output([exe, "--root", other, "--json", "list"]))
    assert committed and committed == {r["id"] for r in found}
    assert nid not in committed
    if os.name == "posix":
        # Exercise the real headless XDG resolver without --root.
        names = ["XDG_DATA_HOME", "XDG_CONFIG_HOME", "XDG_STATE_HOME", "XDG_CACHE_HOME"]
        env = dict(os.environ, **{name: str(root / name) for name in names})
        native = json.loads(subprocess.check_output([exe, "status", "--json"], env=env))
        assert native["dataset_id"] != result("status")["dataset_id"]
        for name in names:
            assert (root / name / "site.djhx.memo.cli").is_dir()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="mxm offline ") as folder:
        run_suite(Path(sys.argv[1]).resolve(), Path(folder))
