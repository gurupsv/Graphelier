# Building release binaries

`build_production.sh` builds optimised, stripped binaries and packages them into `dist/`
(`Graphelier-<version>-<platform>.zip` or `.tar.gz`, a `.pkg` installer for macOS, and a `SHA256SUMS` file).

```bash
./build_production.sh
```

| Command | What it builds |
| --- | --- |
| `./build_production.sh` | This machine's platform |
| `./build_production.sh macos` | `Graphelier.app`, universal (arm64 + x86_64), ad-hoc signed, as a zip and as a `.pkg` installer |
| `./build_production.sh linux windows` | linux-x64, linux-arm64, windows-x64, windows-arm64 |
| `./build_production.sh --install-deps all` | Everything, installing missing build tools first |
| `./build_production.sh --help` | Lists targets, options and environment variables |

`--check` runs `cargo test` and clippy first. `--dry-run` prints the commands. `--install-deps` installs the missing Rust
targets, `cargo-zigbuild`, `cargo-xwin` and `zig` (Homebrew or `pip install ziglang`).

A target that fails is reported at the end while the others still build; the exit status is then 1.

## Versions

The version in the archive names and the app's version (Settings > General, `graphlr --version`) come from
`GRAPHELIER_VERSION` when it is set, otherwise from `Cargo.toml`. A tag such as `v1.2.3` or `1.2.3` is accepted; anything
else stops the build. The app reads the version when it is compiled, so a build without the variable reports the
`Cargo.toml` version, as `cargo build` does.

```bash
GRAPHELIER_VERSION=v1.2.3 ./build_production.sh macos-arm64
```

## Releases from a tag

`.github/workflows/release.yml` runs when a tag `v*` is pushed. It builds `macos-arm64` on a Mac runner (Apple silicon) and
`windows-x64` on a Windows runner, each with `build_production.sh` and `GRAPHELIER_VERSION` set to the tag. Then it creates
the GitHub release for the tag (once) and uploads the two zip files, the macOS `.pkg` and a `SHA256SUMS` file, replacing files of the same name.

The release is published only when the tests pass too (`.github/workflows/tests.yml`: clippy, `cargo test` and the two LangGraph
checks, on Linux and macOS). They also run on every push to `main` and every pull request. The Windows program is built but not
tested. To find a problem before you tag, wait for the run of `main`, or run `./build_production.sh --check`.
The app's update check reads this release: keep the file names, and do not mark a release as *pre-release* unless it is a beta, which
is not offered as an update.

Cargo.toml is not changed by a release, so bump its `version` yourself when the release is a new version of the code.

**Not done yet:** the macOS app is ad-hoc signed, its installer is not signed, neither is notarised, and the Windows program is not code-signed. Downloaded
copies get Gatekeeper and SmartScreen warnings until a Developer ID and notarisation (or a Windows certificate) are added
as repository secrets. The Windows job builds and packages the program, but **nobody has started that program yet**.

The Mac runner is named by version (`macos-26`). GitHub retires old versions, and the job then stops at once with "The
configuration … is not supported": change `runner` in `release.yml` to one listed at
[actions/runner-images](https://github.com/actions/runner-images).

## Platform notes

**macOS** targets need a Mac. The default signature is ad-hoc; `CODESIGN_IDENTITY` signs with a Developer ID and the hardened
runtime. Notarisation is not part of the script.

The `.pkg` puts `Graphelier.app` into `/Applications` and asks for an administrator password. It replaces an older version
there, leaves a newer one alone, and never touches a copy elsewhere on the disk. `INSTALLER_IDENTITY` signs it with a
*Developer ID Installer* certificate, which is a different one from the app's; without it the installer is not signed.

**Linux** targets are built with `cargo` on a Linux machine of the same architecture, otherwise with `cargo-zigbuild` (needs
`zig`; glibc 2.17 or newer, which `LINUX_GLIBC` changes). At run time Linux needs the usual desktop libraries: X11 or Wayland,
OpenGL and `libxkbcommon`.

**Windows** targets are built with `cargo` on Windows, otherwise with `cargo-xwin` (MSVC; the first run downloads Microsoft's
CRT and SDK). `WINDOWS_ABI=gnu` uses zig for `windows-x64` instead. Without `zip`, the archive is written with Python. **The Windows program has not been tried on a real computer.**
