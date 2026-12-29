# The C compiler for Waxwing's musl builds

Decision 15 of the Waxwing plan, 2026-12-29: the user left it to the spike's author, who chose
`zig cc`.

`waxwing` links `aws-lc-sys` and `zstd-sys`, which need a C compiler for each musl target. Zig
is already pinned for libghostty, so `zig cc` builds them, through `scripts/zig-cc.sh`, in the
scripts and in CI. `ridged` stays without C.
