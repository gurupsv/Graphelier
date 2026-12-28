# Building release binaries

`build_production.sh` builds optimised, stripped binaries and packages them into `dist/`
(`grelay-<version>-<platform>.zip` or `.tar.gz`, and a `SHA256SUMS` file).

```bash
./build_production.sh
```

| Command | What it builds |
| --- | --- |
| `./build_production.sh` | This machine's platform |
| `./build_production.sh macos` | `Graphelier.app`, universal (arm64 + x86_64), ad-hoc signed, zipped |
| `./build_production.sh linux windows` | linux-x64, linux-arm64, windows-x64, windows-arm64 |
| `./build_production.sh --install-deps all` | Everything, installing missing build tools first |
| `./build_production.sh --help` | Lists targets, options and environment variables |

`--check` runs `cargo test` and clippy first. `--dry-run` prints the commands. `--install-deps` installs the missing Rust
targets, `cargo-zigbuild`, `cargo-xwin` and `zig` (Homebrew or `pip install ziglang`).

A target that fails is reported at the end while the others still build; the exit status is then 1.

## Platform notes

**macOS** targets need a Mac. The default signature is ad-hoc; `CODESIGN_IDENTITY` signs with a Developer ID and the hardened
runtime. Notarisation is not part of the script.

**Linux** targets are built with `cargo` on a Linux machine of the same architecture, otherwise with `cargo-zigbuild` (needs
`zig`; glibc 2.17 or newer, which `LINUX_GLIBC` changes). At run time Linux needs the usual desktop libraries: X11 or Wayland,
OpenGL and `libxkbcommon`.

**Windows** targets are built with `cargo` on Windows, otherwise with `cargo-xwin` (MSVC; the first run downloads Microsoft's
CRT and SDK). `WINDOWS_ABI=gnu` uses zig for `windows-x64` instead. **Windows builds have not been tested.**
