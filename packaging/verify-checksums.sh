#!/usr/bin/env bash
# Verify a SHA256SUMS-*.txt file against the files it names.
#
# The build tree keeps the original names ("Zeidex Convert_0.3.5_x64-setup.exe") but GitHub
# serves release assets with spaces rewritten to dots, which is what checksums.sh records.
# Copy or rename each artifact to its served name first, then point this script at the
# directory; verifying the build-tree name against a sums line would always miss.
#
# Usage: packaging/verify-checksums.sh SHA256SUMS-windows.txt DIR
set -euo pipefail

if [ "$#" -ne 2 ]; then
  echo "usage: $0 SHA256SUMS-<platform>.txt DIR" >&2
  exit 2
fi

sums=$1
dir=$2

if [ ! -f "$sums" ]; then
  echo "$0: no such checksum file: $sums" >&2
  exit 1
fi
if [ ! -d "$dir" ]; then
  echo "$0: no such directory: $dir" >&2
  exit 1
fi

if command -v sha256sum >/dev/null 2>&1; then
  hash_cmd=(sha256sum)
elif command -v shasum >/dev/null 2>&1; then
  hash_cmd=(shasum -a 256) # macOS
else
  echo "$0: neither sha256sum nor shasum is available" >&2
  exit 1
fi

checked=0
while IFS= read -r line || [ -n "$line" ]; do
  line=${line%$'\r'}
  case "$line" in
    '' | '#'*) continue ;;
  esac
  digest=${line%% *}
  name=${line#*  }
  if [ "$digest" = "$line" ] || [ "$name" = "$line" ]; then
    echo "$0: malformed line in $sums: $line" >&2
    exit 1
  fi
  case "$name" in
    */* | *\\* | '..' | '.' | '')
      echo "$0: unsafe filename in $sums: $name" >&2
      exit 1
      ;;
  esac
  file="$dir/$name"
  if [ ! -f "$file" ]; then
    echo "$0: missing file named by $sums: $file" >&2
    exit 1
  fi
  actual=$("${hash_cmd[@]}" "$file" | cut -d' ' -f1)
  if [ "$actual" != "$digest" ]; then
    echo "$0: checksum mismatch for $name" >&2
    echo "  expected $digest" >&2
    echo "  actual   $actual" >&2
    exit 1
  fi
  echo "ok: $name"
  checked=$((checked + 1))
done <"$sums"

if [ "$checked" -eq 0 ]; then
  echo "$0: $sums lists no files" >&2
  exit 1
fi

echo "verified $checked file(s) against $sums"
