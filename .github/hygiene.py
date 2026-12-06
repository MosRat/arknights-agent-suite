"""Check the public checkout, including files that were force-added to Git."""
from pathlib import Path
import re
import subprocess
import sys

paths = subprocess.check_output(["git", "ls-files", "-z"]).decode().split("\0")
private = re.compile(
    rb"file:/{3}|(?<![A-Za-z0-9])[A-Za-z]:[/\\]|/(?:Users|home)/[\w.-]+/"
    rb"|gh[pousr]_[A-Za-z0-9]{36,}|github_pat_[A-Za-z0-9_]{70,}"
    rb"|-----BEGIN (?:RSA |EC |OPENSSH )?PRIVATE KEY-----"
    rb"|[\w.+-]+@[\w.-]+\.[a-z]{2,}", re.I
)
failed = False
for name in filter(None, paths):
    path = Path(name)
    if (path.parts[0] in {"ref_repos", "target"} or path.name.startswith(".env")
            or path.suffix.lower() in {".png", ".token", ".log", ".jsonl", ".zip"}
            or name.endswith((".tar.gz", ".json.gz"))):
        print(f"Unexpected tracked file: {name}", file=sys.stderr)
        failed = True
    for line_number, line in enumerate(path.read_bytes().splitlines(), 1):
        if private.search(line):
            print(f"Private path or credential pattern in {name}, line {line_number}", file=sys.stderr)
            failed = True
sys.exit(int(failed))
