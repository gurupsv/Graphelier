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

## Versions

The version in the archive names and the app's version (Settings > General, `grelay --version`) come from
`GRAPHELIER_VERSION` when it is set, otherwise from `Cargo.toml`. A tag such as `v1.2.3` or `1.2.3` is accepted; anything
else stops the build. The app reads the version when it is compiled, so a build without the variable reports the
`Cargo.toml` version, as `cargo build` does.

```bash
GRAPHELIER_VERSION=v1.2.3 ./build_production.sh macos-arm64
```

## Releases from a tag

`.github/workflows/release.yml` runs when a tag `v*` is pushed. It builds `macos-arm64` on a Mac runner (Apple silicon) and
`windows-x64` on a Windows runner, each with `build_production.sh` and `GRAPHELIER_VERSION` set to the tag. Then it creates
the GitHub release for the tag (once) and uploads the two zip files and a `SHA256SUMS` file, replacing files of the same name.

The workflow does not run the tests: run `./build_production.sh --check` (or `cargo test` and clippy) before you tag.
Cargo.toml is not changed by a release, so bump its `version` yourself when the release is a new version of the code.

**Not done yet:** the macOS app is ad-hoc signed and not notarised, and the Windows program is not code-signed. Downloaded
copies get Gatekeeper and SmartScreen warnings until a Developer ID and notarisation (or a Windows certificate) are added
as repository secrets. **The Windows job has not run yet**: its first run is the test of the Windows packaging.

## Platform notes

**macOS** targets need a Mac. The default signature is ad-hoc; `CODESIGN_IDENTITY` signs with a Developer ID and the hardened
runtime. Notarisation is not part of the script.

**Linux** targets are built with `cargo` on a Linux machine of the same architecture, otherwise with `cargo-zigbuild` (needs
`zig`; glibc 2.17 or newer, which `LINUX_GLIBC` changes). At run time Linux needs the usual desktop libraries: X11 or Wayland,
OpenGL and `libxkbcommon`.

**Windows** targets are built with `cargo` on Windows, otherwise with `cargo-xwin` (MSVC; the first run downloads Microsoft's
CRT and SDK). `WINDOWS_ABI=gnu` uses zig for `windows-x64` instead. Without `zip`, the archive is written with Python. **Windows builds have not been run yet** (the release workflow is their first test).
