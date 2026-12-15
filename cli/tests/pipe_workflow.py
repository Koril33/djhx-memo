"""Cross-platform process contracts. The only files used are synthetic and temporary."""
import codecs
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import uuid


def exercise(exe, root):
    def run(*args, data=b"", rc=0):
        result = subprocess.run([exe, "--root", root, "--json", *args], input=data,
                                capture_output=True, timeout=20)
        assert result.returncode == rc, (args[0], result.returncode, result.stderr.decode(errors="replace")[:100])
        if rc == 2:
            assert result.stderr and not result.stdout
            return result.stderr.decode(errors="replace")
        return json.loads(result.stdout)

    for shell in ["powershell", "bash", "zsh", "fish"]:
        flag = b"-l keep-stdin-bom" if shell == "fish" else b"--keep-stdin-bom"
        assert flag in subprocess.check_output([exe, "completions", shell]), shell
        assert "该命令不接受" in run("completions", shell, "--sync", rc=2)
    for args in (["status", "--sync"], ["--sync", "sync"], ["login", "qa", "--sync"],
                 ["image", "usage", "--sync"], ["conflict", "list", "--sync"]):
        assert "该命令不接受" in run(*args, rc=2)
    for args in (["new", "--editor"], ["status"], ["login", "user"], ["backup", "info"]):
        run("--keep-stdin-bom", *args, rc=2)
    run("--space", "local", "search", "text", "--all-spaces", rc=2)
    assert "本机空间没有同步目标" in run("new", "--sync", data=b"must not save", rc=2)
    assert not root.exists()
    unknown = run("--space", str(uuid.uuid4()), "new", "--sync", rc=1)
    assert "error" in unknown
    assert run("list") == []
    bom = codecs.BOM_UTF8
    for data in [bom, bom+b" \r\n", bom[:1], bom[:2], bom+b"\xff"]:
        assert run("new", data=data, rc=1)["error"]["code"]
    for data, keep, expected in [(bom+b"one", False, "one"), (bom+bom+b"two", False, "\ufefftwo"),
                                 (bom+b"three", True, "\ufeffthree"), (b"x"+bom, False, "x\ufeff")]:
        args = ["--keep-stdin-bom"] if keep else []
        note = run("new", *args, data=data)["note_id"]
        assert run("show", note)["content"] == expected
        run("append", note, data=bom+b" tail")
        assert run("show", note)["content"] == expected+" tail"
        run("edit", note, data=bom)
        assert run("show", note)["content"] == ""
    assert run("search", "nomatch", "--all-spaces")["initializing_profile_ids"] == []
    assert "本机空间没有同步目标" in run("new", "--sync", rc=2)
    assert run("status")["sync"]["state"] == "local"
    print("PASS pipe prefix, scope, empty roots, completions and sync usage")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="mxm-pipe-") as tmp:
        exercise(Path(sys.argv[1]).resolve(), Path(tmp) / "isolated")
