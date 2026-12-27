#!/bin/bash
set -eu
here=$(cd "$(dirname "$0")" && pwd)
archive=${AURA_MICROPYTHON_ARCHIVE:-"$1/micropython-1.25.0.tar.gz"}
mkdir -p "$1"
hash=b9fa8ca6725332efbc4b796696c9a794460304c6535bbc5cca809c818befc886
if [ -z "${AURA_MICROPYTHON_ARCHIVE:-}" ] && [ ! -f "$archive" ]; then
    trap 'rm -f "$archive.part"' EXIT
    python3 - "$archive.part" <<'PY'
import sys, urllib.request
urllib.request.urlretrieve("https://codeload.github.com/micropython/micropython/tar.gz/refs/tags/v1.25.0", sys.argv[1])
PY
    echo "$hash  $archive.part" | sha256sum -c -
    mv "$archive.part" "$archive"
fi
echo "$hash  $archive" | sha256sum -c -
archive=$(realpath "$archive")
cd "$1"
tar xzf "$archive" micropython-1.25.0/{py,ports/embed,shared/runtime,extmod,tools,LICENSE}
cp "$here"/{Makefile,mpconfigport.h} .
make MICROPYTHON_TOP=micropython-1.25.0
src=micropython_embed
gcc -Os -DNDEBUG -ffreestanding -fno-builtin -fno-stack-protector -mno-red-zone \
    -m64 -fno-pic -fno-pie -fno-asynchronous-unwind-tables -mgeneral-regs-only \
    -mcmodel=large -I. -I"$src" -I"$src/port" -r -nostdlib -o python.o \
    "$here/runtime.c" "$src"/py/*.c "$src/shared/runtime/gchelper_generic.c"
