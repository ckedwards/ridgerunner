#!/bin/sh
# Cargo's RUSTC_WRAPPER for Ladybird's Rust crates: runs rustc with lints capped
# at warnings. Ladybird builds its crates with -Dwarnings, a policy for its own
# development; a release built unmodified shouldn't fail on a lint, as
# 2026.51.1 does on constants only its JIT uses, when LibWeb's bindings build
# LibJS without the JIT.
exec "$@" --cap-lints=warn
