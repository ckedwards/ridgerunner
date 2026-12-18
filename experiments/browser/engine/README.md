# The engine side: zgx's Ladybird host, copied

Everything in this folder but this README is copied from [zgx](https://github.com/zeronsh/zgx),
`crates/zgx-ladybird-sys/`, at commit `c968d019a086`, under zgx's MIT licence
(`LICENSE-zgx`). Three changes, all in `ladybird/build.py`:

- It keeps its cache in `~/.cache/ridgerunner-ladybird` rather than `~/.cache/zgx-ladybird`.
- It passes `-DCMAKE_DISABLE_FIND_PACKAGE_cpptrace=ON`. Ladybird looks for cpptrace even
  with it off, and a cpptrace installed on the system (Arch's, here) brings a `Findzstd.cmake`
  that defines `zstd::libzstd_shared`, which stops vcpkg's zstd config loading.
- It sets `RUSTUP_TOOLCHAIN` to the Rust Ladybird pins. The build directory isn't under
  Ladybird's source, so rustup otherwise picks whatever Rust is active where the script runs,
  and Ladybird's crates, built with `-Dwarnings`, fail on a newer Rust's new warnings.

- `ladybird/build.py` fetches Ladybird at a pinned release and vcpkg at Ladybird's baseline,
  and builds them unmodified, with the host in place of Ladybird's Qt browser. It leaves out
  what would bring a copyleft licence.
- `host/main.cpp` is the host process: it links Ladybird's LibWebView, starts Ladybird's helper
  processes, and talks to the app over one socket, with the protocol in `host/Protocol.h`.

```
python3 engine/ladybird/build.py --print-install-dir
```
