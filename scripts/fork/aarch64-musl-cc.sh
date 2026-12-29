#!/bin/sh
# C compiler for the aarch64 release binary (SQLite is the only C code cargo builds).
#
# Ubuntu's aarch64-linux-gnu-gcc brings glibc headers, whose open64, stat64 and
# similar names do not exist in the musl that Rust links. Zig, which the build
# needs anyway, brings musl's own headers. The cc crate adds a --target that Zig
# cannot parse, so it is replaced.
set -eu

for arg in "$@"; do
  shift
  case "$arg" in
    --target=*) ;;
    *) set -- "$@" "$arg" ;;
  esac
done
exec "${ZIG:-zig}" cc -target aarch64-linux-musl "$@"
