"""Load generated scripts in the native shells and check subcommand and option completion."""
import codecs
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time


def check(exe, tmp):
    env = dict(os.environ, PATH=str(exe.parent) + os.pathsep + os.environ["PATH"])
    for shell in (["powershell"] if os.name == "nt" else ["bash", "fish", "zsh"]):
        script = tmp / {"powershell": "mxm.ps1", "zsh": "_mxm"}.get(shell, shell + ".inc")
        data = subprocess.check_output([exe, "completions", shell])
        assert data.startswith(codecs.BOM_UTF8) == (shell == "powershell"), f"{shell} script encoding"
        script.write_bytes(data)
        if shell == "powershell":
            checks = """
foreach ($pair in @(@('mxm update --ch','--check'), @('mxm backup re','restore'))) {
  if ((TabExpansion2 $pair[0] $pair[0].Length).CompletionMatches.CompletionText -notcontains $pair[1]) {exit 1}
}
$json = (TabExpansion2 'mxm --js' 8).CompletionMatches | Where-Object CompletionText -eq '--json'
if ($json.ToolTip -ne '以 JSON 输出业务结果') {exit 1}
"""
            for load in (". ./mxm.ps1", "mxm completions powershell | Out-String | Invoke-Expression"):
                cmd = (
                    "$ErrorActionPreference='Stop'\n"
                    "[Console]::OutputEncoding=[Text.Encoding]::GetEncoding(1252)\n"
                    + load + checks
                )
                subprocess.run(
                    ["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", cmd],
                    cwd=tmp, env=env, check=True,
                )
        elif shell == "bash":
            cmd = """source bash.inc
check() { COMP_WORDS=(mxm "$1" "$2"); COMP_CWORD=2; _mxm mxm "$2" "$1"; [[ " ${COMPREPLY[*]} " == *" $3 "* ]]; }
check update --ch --check && check backup re restore"""
            subprocess.run([shell, "-c", cmd], cwd=tmp, env=env, check=True)
        elif shell == "fish":
            cmd = """source fish.inc
complete -C 'mxm update --ch' | grep -q -- '^--check'; and complete -C 'mxm backup re' | grep -q '^restore'"""
            subprocess.run([shell, "-c", cmd], cwd=tmp, env=env, check=True)
        else:
            # Use ZLE's actual TAB widget and inspect the resulting interactive buffer.
            import pty
            import select
            master, slave = pty.openpty()
            proc = subprocess.Popen(["zsh", "-dfi"], stdin=slave, stdout=slave, stderr=slave,
                                    cwd=tmp, env=dict(env, TERM="xterm", ZDOTDIR=str(tmp)), start_new_session=True)
            os.close(slave)
            try:
                setup = b'fpath=($PWD $fpath); autoload -Uz compinit; compinit -i -D; capture(){ print -r -- "$BUFFER" > captured; BUFFER=""; zle reset-prompt }; zle -N capture; bindkey "^G" capture; touch ready\n'
                os.write(master, setup)
                for path, text, expected in (("ready", None, None), ("captured", b"mxm update --ch", "mxm update --check"),
                                             ("captured", b"mxm backup re", "mxm backup restore")):
                    out = tmp / path
                    if text:
                        out.unlink(missing_ok=True)
                        os.write(master, text + b"\t\x07")
                    limit = time.monotonic() + 10
                    while not out.exists() and time.monotonic() < limit:
                        if select.select([master], [], [], .05)[0]:
                            os.read(master, 65536)
                    assert out.exists() and (expected is None or out.read_text().strip() == expected), path
            finally:
                proc.terminate()
                os.close(master)
                try:
                    proc.wait(timeout=3)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.wait()
        print("PASS", shell, "mxm backup restore / mxm update --check")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="mxm-completion-") as directory:
        check(Path(sys.argv[1]).resolve(), Path(directory))
