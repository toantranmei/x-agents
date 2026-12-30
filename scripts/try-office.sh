#!/usr/bin/env bash
# Opens one file of each kind with a built Office plugin. Usage: try-office.sh <program>
set -euo pipefail
program=$1
samples="$(dirname "$0")/../plugins/office/samples"
for end in docx pptx; do
  echo "$end"
  "$program" "$end" < "$samples/a.$end" > a.pdf
  [ "$(head -c 5 a.pdf)" = "%PDF-" ]
done
echo xlsx
"$program" xlsx < "$samples/a.xlsx" > a.json
grep -q 1500000 a.json
