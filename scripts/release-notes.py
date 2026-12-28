"""Print the notes for one version from CHANGELOG.md. `--short` keeps only the bullet points, for the app itself.

Usage: release-notes.py 0.2.0 [--short]
"""
import re, sys

version = sys.argv[1]
text = open("CHANGELOG.md", encoding="utf-8").read()
found = re.search(rf"^## \[{re.escape(version)}\][^\n]*\n(.*?)(?=^## \[|^\[[^\]]+\]: |\Z)", text, re.M | re.S)
if not found or not found.group(1).strip():
    sys.exit(f"CHANGELOG.md has no notes for {version}")
notes = found.group(1).strip()
if "--short" in sys.argv:
    notes = "\n".join(line for line in notes.splitlines() if line.startswith("- "))
print(notes)
