#!/bin/sh
# The archiver for the builds scripts/zig-cc.sh compiles: zig ar.
exec "${ZIG:-zig}" ar "$@"
