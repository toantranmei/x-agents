"""Move the Unreleased notes in CHANGELOG.md to a new version. Usage: new-release.py 0.2.0 ["one more note"]

With nothing under Unreleased, the notes come from the `feat` and `fix` commits since the last tag.
"""
import datetime, re, subprocess, sys

version, extra = sys.argv[1], (sys.argv[2:] or [""])[0].strip()
path, git = "CHANGELOG.md", lambda *a: subprocess.run(["git", *a], capture_output=True, text=True).stdout.strip()
text = open(path, encoding="utf-8").read()
if f"## [{version}]" in text:
    sys.exit(0)
top = re.search(r"^## \[Unreleased\]\n(.*?)(?=^## \[|^\[[^\]]+\]: )", text, re.M | re.S)
notes = top.group(1).strip()
last = git("describe", "--tags", "--abbrev=0")
if not notes:
    subjects = git("log", "--no-merges", "--format=%s", f"{last}..HEAD" if last else "HEAD").splitlines()
    for kind, title in (("feat", "Added"), ("fix", "Fixed")):
        found = [re.match(rf"{kind}(\([^)]*\))?!?: (.+)", s) for s in subjects]
        lines = [f"- {m.group(2)[0].upper()}{m.group(2)[1:]}." for m in found if m]
        if lines:
            notes += f"\n\n### {title}\n\n" + "\n".join(lines)
if extra:
    notes = f"- {extra}\n\n{notes.strip()}"
notes = notes.strip() or "- Small fixes and maintenance."
text = text.replace(top.group(0), f"## [Unreleased]\n\n## [{version}] - {datetime.date.today()}\n\n{notes}\n\n", 1)
link = re.search(r"^\[Unreleased\]: (.*/compare/)(\S+)\.\.\.HEAD$", text, re.M)
if link:
    base, before = link.groups()
    text = text.replace(link.group(0), f"[Unreleased]: {base}v{version}...HEAD\n[{version}]: {base}{before}...v{version}", 1)
open(path, "w", encoding="utf-8").write(text)
