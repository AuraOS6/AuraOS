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
tar xzf "$archive" micropython-1.25.0/{py,ports/embed,shared/runtime,extmod,tools,lib/libm_dbl,LICENSE}
cp "$here"/{Makefile,mpconfigport.h} .
make MICROPYTHON_TOP=micropython-1.25.0
src=micropython_embed
# 仅解释器和数学库使用 x86-64 基线 SSE2，终端其余部分仍按原选项编译。
math=micropython-1.25.0/lib/libm_dbl
gcc -include "$here/libm_compat.h" -Os -DNDEBUG -ffreestanding -fno-builtin -fno-stack-protector -mno-red-zone \
    -m64 -fno-pic -fno-pie -fno-asynchronous-unwind-tables -msse2 -mfpmath=sse -mno-avx -fno-math-errno \
    -mcmodel=large -I. -I"$src" -I"$src/port" -r -nostdlib -o python.o \
    "$math"/{__cos,__expo2,__rem_pio2,__rem_pio2_large,__sin,__tan,acos,acosh,asin,asinh,atan,atan2,atanh,ceil,cos,cosh,exp,expm1,floor,fmod,frexp,ldexp,log,log10,log1p,modf,nearbyint,pow,rint,round,scalbn,sin,sinh,sqrt,tan,tanh,trunc}.c \
    "$here/runtime.c" "$src"/py/*.c "$src/shared/runtime/gchelper_generic.c"

# Aura 的加载器允许内核符号延迟绑定，不能让宿主机 libc 掩盖缺失的数学函数。
nm -u python.o | awk '{print $NF}' | sort -u > required.txt
nm --defined-only -g ../{ulib,term_kernel_stub,Aura终端tty}.o | awk 'NF == 3 {print $3}' | sort -u > provided.txt
missing=$(comm -23 required.txt provided.txt)
if [ -n "$missing" ]; then
    echo "MicroPython 未提供的符号: $missing" >&2
    exit 1
fi
