#!/bin/sh
# A C compiler for the static Linux (musl) builds of waxwing, whose
# aws-lc-sys and zstd-sys compile C: zig cc (Zig is pinned in mise.toml), for
# the target in ZIG_CC_TARGET, such as x86_64-linux-musl. scripts/waxwing.sh
# sets it, and ZIG, the zig binary, and gives this as cc-rs's CC_<target>.
#
# It drops the --target cc-rs adds in Rust's spelling, which zig can't parse,
# and turns off the UBSan that zig cc enables by default, whose runtime isn't
# linked. scripts/zig-ar.sh is its archiver.
set -eu
: "${ZIG_CC_TARGET:?ZIG_CC_TARGET names the target, such as x86_64-linux-musl}"
for arg do
    shift
    case $arg in --target=*) continue ;; esac
    set -- "$@" "$arg"
done
exec "${ZIG:-zig}" cc -target "$ZIG_CC_TARGET" -fno-sanitize=undefined "$@"
