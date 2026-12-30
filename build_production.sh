#!/usr/bin/env bash
#
# build_production.sh - build Graphelier release binaries and package them for
# macOS, Linux and Windows.
#
#   ./build_production.sh [options] [target ...]
#
# Run `./build_production.sh --help` for targets, options and environment.
# Needs bash 3.2+ (the macOS default works) and a Rust toolchain.

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$ROOT"
export PATH="$HOME/.cargo/bin:$PATH"

BIN=graphlr
APP_NAME=Graphelier

# --- configuration (environment; nothing here is a hidden default of the app) -----------------
DIST_DIR="${DIST_DIR:-$ROOT/dist}"                    # where the archives are written
BUNDLE_ID="${BUNDLE_ID:-io.github.gurupsv.graphelier}"  # CFBundleIdentifier of the macOS app
CODESIGN_IDENTITY="${CODESIGN_IDENTITY:--}"           # macOS signing identity, "-" = ad hoc
INSTALLER_IDENTITY="${INSTALLER_IDENTITY:-}"          # signing identity of the macOS .pkg, empty = unsigned
WINDOWS_ABI="${WINDOWS_ABI:-msvc}"                    # msvc (cargo-xwin off Windows) | gnu (zig, x64 only)
LINUX_GLIBC="${LINUX_GLIBC:-2.17}"                    # oldest glibc a zig-built Linux binary supports
LINUX_BUILDER="${LINUX_BUILDER:-auto}"                # auto | native | zig
RUST_TOOLCHAIN="${RUST_TOOLCHAIN:-}"                  # rustup toolchain to use; default = the active one
TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"

DRY_RUN=0
INSTALL_DEPS=0
RUN_CHECKS=0

usage() {
  cat <<'EOF'
Usage: ./build_production.sh [options] [target ...]

Builds optimised, stripped release binaries and packages them into ./dist
(archives named Graphelier-<version>-<platform>.<zip|tar.gz>, a .pkg installer for macOS, plus SHA256SUMS).

Targets (default: host, the platform this script runs on):
  macos-universal   Graphelier.app (arm64 + x86_64), zip and pkg       needs a Mac
  macos-arm64       Graphelier.app, Apple Silicon only                  needs a Mac
  macos-x64         Graphelier.app, Intel only                          needs a Mac
  linux-x64         graphlr + README, tar.gz        (glibc >= $LINUX_GLIBC when built with zig)
  linux-arm64       graphlr + README, tar.gz
  windows-x64       graphlr.exe + README, zip
  windows-arm64     graphlr.exe + README, zip
  macos | linux | windows   every architecture of that platform
  all               macos + linux + windows
  host              the platform and architecture you are on

How each target is built:
  macOS     cargo on a Mac (both architectures; lipo joins them for universal)
  Linux     cargo on a Linux machine of the same architecture, otherwise cargo-zigbuild (needs zig)
  Windows   cargo on Windows, otherwise cargo-xwin (MSVC target; WINDOWS_ABI=gnu uses zig for x64)

Options:
  --check           run `cargo test` and `cargo clippy --all-targets -D warnings` first
  --install-deps    install missing rust targets, cargo-zigbuild, cargo-xwin and zig
                    (zig through Homebrew or `pip install ziglang`)
  --out DIR         output folder (default ./dist, or $DIST_DIR)
  --dry-run         print what would run, build nothing
  -h, --help        this text

Environment:
  GRAPHELIER_VERSION  release version (a tag such as v0.2.0). Names the archives and is shown as the app
                    version; default: the version in Cargo.toml
  DIST_DIR, CARGO_TARGET_DIR, RUST_TOOLCHAIN
  WINDOWS_ABI       msvc (default) or gnu
  LINUX_BUILDER     auto (default), native or zig;  LINUX_GLIBC  glibc floor for zig (default 2.17)
  CODESIGN_IDENTITY macOS signing identity (default "-" = ad hoc signature, enough to run locally;
                    a Developer ID identity signs with the hardened runtime. Notarisation is not done here)
  INSTALLER_IDENTITY  "Developer ID Installer" identity that signs the .pkg (default: not signed)
  BUNDLE_ID         CFBundleIdentifier of Graphelier.app, also the id of the .pkg

Examples:
  ./build_production.sh                      # this machine's platform
  ./build_production.sh macos                # universal Graphelier.app
  ./build_production.sh --install-deps all   # everything, installing what is missing
  ./build_production.sh linux-x64 windows-x64
EOF
}

# --- helpers -----------------------------------------------------------------------------------
log()  { printf '\n==> %s\n' "$*"; }
warn() { printf 'warning: %s\n' "$*" >&2; }
die()  { printf 'error: %s\n' "$*" >&2; exit 1; }

# Print a command, run it unless this is a dry run.
run() {
  printf '+ %s\n' "$*" >&2
  [ "$DRY_RUN" = 1 ] || "$@"
}

# A missing prerequisite is fatal, except in a dry run where it is only reported.
missing() { # what, how to get it
  if [ "$DRY_RUN" = 1 ]; then warn "$1 is missing ($2)"; else die "$1 is missing: $2"; fi
}

case "$(uname -s)" in
  Darwin) HOST_OS=macos ;;
  Linux) HOST_OS=linux ;;
  MINGW* | MSYS* | CYGWIN*) HOST_OS=windows ;;
  *) die "unsupported host: $(uname -s)" ;;
esac
case "$(uname -m)" in
  arm64 | aarch64) HOST_ARCH=arm64 ;;
  x86_64 | amd64) HOST_ARCH=x64 ;;
  *) die "unsupported host architecture: $(uname -m)" ;;
esac

# Prefer the rustup toolchain: `rustup target add` only affects it, and a Homebrew or
# distro rustc earlier in PATH would otherwise ignore the targets installed below.
HAVE_RUSTUP=0
CARGO=(cargo)
RUSTC=(rustc)
setup_toolchain() {
  command -v cargo >/dev/null 2>&1 || command -v rustup >/dev/null 2>&1 \
    || die "Rust is not installed (https://rustup.rs)"
  if command -v rustup >/dev/null 2>&1; then
    local tc="$RUST_TOOLCHAIN"
    [ -n "$tc" ] || tc="$(rustup show active-toolchain 2>/dev/null | awk 'NR==1 {print $1}')"
    if [ -n "$tc" ] && rustup run "$tc" rustc -V >/dev/null 2>&1; then
      HAVE_RUSTUP=1
      RUST_TOOLCHAIN="$tc"
      export RUSTUP_TOOLCHAIN="$tc"
      # `rustup run` does not always put the toolchain first in PATH (Homebrew's rustup does not),
      # so a system rustc would still be used: put the toolchain's own binaries in front. Not on
      # Windows: its path is "C:\..." and `dirname` cannot split it, and the rustup proxies there are enough.
      if [ "$HOST_OS" != windows ]; then
        local bindir
        bindir="$(dirname "$(rustup which cargo --toolchain "$tc")")"
        export PATH="$bindir:$PATH"
        export RUSTC="$bindir/rustc"
      fi
    fi
  fi
  command -v "${CARGO[0]}" >/dev/null 2>&1 || die "cargo not found"
}

ensure_target() { # triple
  local t="$1" libdir
  if [ "$HAVE_RUSTUP" = 1 ]; then
    run rustup target add --toolchain "$RUST_TOOLCHAIN" "$t"
  elif [ "$DRY_RUN" != 1 ]; then
    libdir="$("${RUSTC[@]}" --print target-libdir --target "$t")"
    [ -d "$libdir" ] || die "the Rust standard library for $t is not installed and rustup is not available"
  fi
}

need_cargo_tool() { # command, crate, version (pinned: a new release is taken on purpose, not by a build)
  command -v "$1" >/dev/null 2>&1 && return 0
  if [ "$INSTALL_DEPS" = 1 ]; then
    run "${CARGO[@]}" install --locked "$2" --version "$3"
  else
    missing "$1" "cargo install --locked $2 --version $3   (or run with --install-deps)"
  fi
}

need_zig() {
  command -v zig >/dev/null 2>&1 && return 0
  if [ "$INSTALL_DEPS" = 1 ]; then
    if command -v brew >/dev/null 2>&1; then
      run brew install zig
    elif command -v python3 >/dev/null 2>&1; then
      run python3 -m pip install --user ziglang==0.17.1
      # pip only provides `python -m ziglang`; cargo-zigbuild looks for it by itself.
    else
      missing zig "install it from https://ziglang.org/download/"
    fi
  else
    missing zig "brew install zig  |  pip install ziglang==0.17.1   (or run with --install-deps)"
  fi
}

cargo_version() {
  sed -n 's/^version *= *"\(.*\)"/\1/p' Cargo.toml | head -1
}

# The version the archives, the app bundle and the app itself carry. A release tag (GRAPHELIER_VERSION, "v0.2.0" or
# "0.2.0") wins; otherwise Cargo.toml. Only plain MAJOR.MINOR.PATCH with an optional "-suffix" is accepted, because the
# version goes into file names and into Info.plist.
release_version() {
  local v="${GRAPHELIER_VERSION:-}"
  if [ -z "$v" ]; then
    cargo_version
    return
  fi
  v="${v#v}"
  printf '%s\n' "$v" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$' \
    || die "GRAPHELIER_VERSION must look like v1.2.3 or 1.2.3 (got \"$GRAPHELIER_VERSION\")"
  printf '%s\n' "$v"
}

# --- compiling ---------------------------------------------------------------------------------
triple_for() { # platform-arch
  case "$1" in
    macos-arm64) echo aarch64-apple-darwin ;;
    macos-x64) echo x86_64-apple-darwin ;;
    linux-x64) echo x86_64-unknown-linux-gnu ;;
    linux-arm64) echo aarch64-unknown-linux-gnu ;;
    windows-x64) echo "x86_64-pc-windows-$WINDOWS_ABI" ;;
    windows-arm64)
      [ "$WINDOWS_ABI" = msvc ] || die "windows-arm64 is only built for msvc (WINDOWS_ABI=msvc)"
      echo aarch64-pc-windows-msvc ;;
    *) die "unknown target: $1" ;;
  esac
}

compile() { # triple
  local t="$1" mode arch
  arch="${t%%-*}"
  case "$t" in
    *-apple-darwin)
      [ "$HOST_OS" = macos ] || die "macOS binaries can only be built on a Mac (Apple's SDK is needed)"
      mode=cargo ;;
    *-unknown-linux-gnu)
      case "$LINUX_BUILDER" in
        native) mode=cargo ;;
        zig) mode=zig ;;
        auto)
          [ "$HOST_OS" != windows ] || die "build Linux binaries on Linux, macOS or WSL, not on Windows"
          if [ "$HOST_OS" = linux ] && { { [ "$arch" = x86_64 ] && [ "$HOST_ARCH" = x64 ]; } ||
            { [ "$arch" = aarch64 ] && [ "$HOST_ARCH" = arm64 ]; }; }; then
            mode=cargo
          else
            mode=zig
          fi ;;
        *) die "LINUX_BUILDER must be auto, native or zig" ;;
      esac ;;
    *-pc-windows-msvc)
      if [ "$HOST_OS" = windows ]; then mode=cargo; else mode=xwin; fi ;;
    *-pc-windows-gnu)
      if [ "$HOST_OS" = windows ]; then mode=cargo; else mode=zig; fi ;;
    *) die "unsupported target $t" ;;
  esac

  ensure_target "$t"
  log "Building $t ($mode)"
  # Apple targets are stripped by `strip -x` when the app is packaged: cargo's own step needs
  # rust-objcopy, which fails to start on some rustup installs.
  local strip_mode=symbols
  case "$t" in *-apple-darwin) strip_mode=none ;; esac
  export CARGO_PROFILE_RELEASE_STRIP="$strip_mode"
  case "$mode" in
    cargo)
      run "${CARGO[@]}" build --release --locked --target "$t" ;;
    zig)
      need_zig
      need_cargo_tool cargo-zigbuild cargo-zigbuild 0.25.1
      local zt="$t"
      case "$t" in *-linux-gnu) zt="$t.$LINUX_GLIBC" ;; esac
      run "${CARGO[@]}" zigbuild --release --locked --target "$zt" ;;
    xwin)
      need_cargo_tool cargo-xwin cargo-xwin 0.25.0
      run "${CARGO[@]}" xwin build --release --locked --target "$t" ;;
  esac
}

bin_path() { # triple
  case "$1" in
    *-windows-*) echo "$TARGET_DIR/$1/release/$BIN.exe" ;;
    *) echo "$TARGET_DIR/$1/release/$BIN" ;;
  esac
}

# --- packaging ---------------------------------------------------------------------------------
STAGE=""
make_stage() {
  STAGE="$(mktemp -d "${TMPDIR:-/tmp}/graphlr-dist.XXXXXX")"
}
cleanup() { [ -z "$STAGE" ] || rm -rf "$STAGE"; }
trap cleanup EXIT

copy_docs() { # dir
  cp README.md "$1/"
  [ ! -f LICENSE ] || cp LICENSE "$1/"
}

package_tar() { # platform-arch, binary
  local name="$APP_NAME-$VERSION-$1" out="$DIST_DIR/$APP_NAME-$VERSION-$1.tar.gz"
  mkdir -p "$STAGE/$name"
  install -m 755 "$2" "$STAGE/$name/$BIN"
  copy_docs "$STAGE/$name"
  tar -C "$STAGE" -czf "$out" "$name"
  echo "$out"
}

package_zip() { # platform-arch, binary
  local name="$APP_NAME-$VERSION-$1" out="$DIST_DIR/$APP_NAME-$VERSION-$1.zip" py
  mkdir -p "$STAGE/$name"
  cp "$2" "$STAGE/$name/$BIN.exe"
  copy_docs "$STAGE/$name"
  rm -f "$out"
  if command -v zip >/dev/null 2>&1; then
    (cd "$STAGE" && zip -qrX "$out" "$name")
  else
    # Git Bash on Windows has no zip; Python does (the GitHub Windows runner has it). The archive is written in the
    # staging folder under a relative name, so Python never sees a /c/... path it cannot read.
    # `python3` can be a Microsoft Store stub on Windows that prints nothing and fails, so only a Python that runs counts.
    py=""
    for candidate in python3 python; do
      if command -v "$candidate" >/dev/null 2>&1 && "$candidate" -c 'import shutil' >/dev/null 2>&1; then
        py="$candidate"
        break
      fi
    done
    [ -n "$py" ] || die "zip or Python is required to package Windows builds"
    (cd "$STAGE" && "$py" -c 'import shutil, sys; shutil.make_archive(sys.argv[1], "zip", ".", sys.argv[2])' "$name" "$name")
    mv "$STAGE/$name.zip" "$out"
  fi
  echo "$out"
}

# An installer that puts the app into /Applications. $STAGE/pkgroot holds the app and nothing else.
package_pkg() { # platform-arch
  local out="$DIST_DIR/$APP_NAME-$VERSION-$1.pkg" parts="$STAGE/components.plist" archs sign=()
  case "$1" in
    macos-arm64) archs=arm64 ;;
    macos-x64) archs=x86_64 ;;
    *) archs=arm64,x86_64 ;;
  esac
  pkgbuild --quiet --analyze --root "$STAGE/pkgroot" "$parts" || die "pkgbuild could not read the app"
  # Otherwise the installer updates any other copy of the app it finds on the disk, instead of /Applications.
  plutil -replace 0.BundleIsRelocatable -bool NO "$parts" || die "could not fix the install folder of the package"
  # An installer compares plain numbers: 1.2.3-beta is 1.2.3 to it.
  pkgbuild --quiet --root "$STAGE/pkgroot" --component-plist "$parts" --identifier "$BUNDLE_ID" --version "${VERSION%%-*}" \
    --install-location /Applications "$STAGE/app.pkg" || die "pkgbuild failed"
  cat >"$STAGE/distribution.xml" <<EOF
<?xml version="1.0" encoding="utf-8"?>
<installer-gui-script minSpecVersion="2">
  <title>$APP_NAME $VERSION</title>
  <options customize="never" require-scripts="false" hostArchitectures="$archs"/>
  <domains enable_localSystem="true"/>
  <choices-outline><line choice="app"/></choices-outline>
  <choice id="app" title="$APP_NAME"><pkg-ref id="$BUNDLE_ID"/></choice>
  <pkg-ref id="$BUNDLE_ID">app.pkg</pkg-ref>
</installer-gui-script>
EOF
  [ -z "$INSTALLER_IDENTITY" ] || sign=(--sign "$INSTALLER_IDENTITY" --timestamp)
  rm -f "$out"
  productbuild --quiet --distribution "$STAGE/distribution.xml" --package-path "$STAGE" ${sign[@]+"${sign[@]}"} "$out" \
    || die "productbuild failed"
  echo "$out"
}

package_app() { # platform-arch, binary; prints the zip and the pkg
  local app="$STAGE/$APP_NAME.app" out="$DIST_DIR/$APP_NAME-$VERSION-$1.zip"
  mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
  install -m 755 "$2" "$app/Contents/MacOS/$BIN"
  # strip warns that it invalidates the signature; the app is signed again below
  strip -x "$app/Contents/MacOS/$BIN" 2>/dev/null || die "strip failed"
  install -m 644 "$ROOT/assets/icon/AppIcon.icns" "$app/Contents/Resources/AppIcon.icns"
  cat >"$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>$APP_NAME</string>
  <key>CFBundleDisplayName</key><string>$APP_NAME</string>
  <key>CFBundleIdentifier</key><string>$BUNDLE_ID</string>
  <key>CFBundleExecutable</key><string>$BIN</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSPrincipalClass</key><string>NSApplication</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.developer-tools</string>
</dict>
</plist>
EOF
  plutil -lint "$app/Contents/Info.plist" >/dev/null
  # An arm64 binary must carry a signature to start, so sign ad hoc unless told otherwise.
  if [ "$CODESIGN_IDENTITY" = "-" ]; then
    codesign --force --deep --sign - "$app" >/dev/null
  else
    codesign --force --deep --options runtime --timestamp --sign "$CODESIGN_IDENTITY" "$app" >/dev/null
  fi
  codesign --verify --deep --strict "$app" || die "the app's signature is not valid"
  rm -f "$out"
  # No extended attributes: they become ._ files, which break the signature when the archive is opened with `unzip`.
  ditto -c -k --norsrc --noextattr --keepParent "$app" "$out" || die "could not write $out"
  echo "$out"
  mkdir -p "$STAGE/pkgroot"
  mv "$app" "$STAGE/pkgroot/"
  package_pkg "$1"
}

lipo_tool() {
  xcrun --find lipo 2>/dev/null || command -v lipo || die "lipo not found (install the Xcode command line tools)"
}

# --- one target --------------------------------------------------------------------------------
ARTIFACTS=()

build_target() { # platform-arch
  local pa="$1" t t2 bin out
  mkdir -p "$DIST_DIR"
  case "$pa" in
    macos-universal)
      compile "$(triple_for macos-arm64)"
      compile "$(triple_for macos-x64)"
      if [ "$DRY_RUN" = 1 ]; then echo "+ lipo -create ... && package $APP_NAME.app"; return 0; fi
      make_stage
      bin="$STAGE/$BIN-universal"
      "$(lipo_tool)" -create -output "$bin" \
        "$(bin_path aarch64-apple-darwin)" "$(bin_path x86_64-apple-darwin)"
      out="$(package_app "$pa" "$bin")" ;;
    macos-arm64 | macos-x64)
      t="$(triple_for "$pa")"
      compile "$t"
      if [ "$DRY_RUN" = 1 ]; then echo "+ package $APP_NAME.app"; return 0; fi
      make_stage
      out="$(package_app "$pa" "$(bin_path "$t")")" ;;
    linux-*)
      t="$(triple_for "$pa")"
      compile "$t"
      if [ "$DRY_RUN" = 1 ]; then echo "+ package $APP_NAME-$VERSION-$pa.tar.gz"; return 0; fi
      make_stage
      out="$(package_tar "$pa" "$(bin_path "$t")")" ;;
    windows-*)
      t="$(triple_for "$pa")"
      compile "$t"
      if [ "$DRY_RUN" = 1 ]; then echo "+ package $APP_NAME-$VERSION-$pa.zip"; return 0; fi
      make_stage
      out="$(package_zip "$pa" "$(bin_path "$t")")" ;;
    *) die "unknown target: $pa" ;;
  esac
  # macOS gives two files, one per line
  while IFS= read -r t; do
    t2="$(du -h "$t" | awk '{print $1}')"
    log "Wrote $t ($t2)"
    echo "$t" >>"$RESULTS"
  done <<<"$out"
}

write_checksums() {
  [ "$DRY_RUN" = 1 ] && return 0
  [ -s "$RESULTS" ] || return 0
  local sum
  if command -v sha256sum >/dev/null 2>&1; then sum=(sha256sum); else sum=(shasum -a 256); fi
  # One line per archive of this run, merged into any SHA256SUMS of earlier runs.
  local f line
  : >"$DIST_DIR/SHA256SUMS.new"
  if [ -f "$DIST_DIR/SHA256SUMS" ]; then
    while IFS= read -r line; do
      f="${line##* }"
      f="${f#\*}"
      grep -qxF "$DIST_DIR/$f" "$RESULTS" || echo "$line" >>"$DIST_DIR/SHA256SUMS.new"
    done <"$DIST_DIR/SHA256SUMS"
  fi
  while IFS= read -r f; do
    (cd "$DIST_DIR" && "${sum[@]}" "$(basename "$f")") >>"$DIST_DIR/SHA256SUMS.new"
  done <"$RESULTS"
  sort -k2 "$DIST_DIR/SHA256SUMS.new" >"$DIST_DIR/SHA256SUMS"
  rm -f "$DIST_DIR/SHA256SUMS.new"
}

# --- arguments ---------------------------------------------------------------------------------
REQUESTED=()
while [ $# -gt 0 ]; do
  case "$1" in
    -h | --help) usage; exit 0 ;;
    --check) RUN_CHECKS=1 ;;
    --install-deps) INSTALL_DEPS=1 ;;
    --dry-run) DRY_RUN=1 ;;
    --out) [ $# -ge 2 ] || die "--out needs a folder"; DIST_DIR="$2"; shift ;;
    --out=*) DIST_DIR="${1#--out=}" ;;
    -*) die "unknown option: $1 (see --help)" ;;
    *) REQUESTED+=("$1") ;;
  esac
  shift
done
[ ${#REQUESTED[@]} -gt 0 ] || REQUESTED=(host)

TARGETS=()
add_target() {
  local x
  for x in ${TARGETS[@]+"${TARGETS[@]}"}; do [ "$x" != "$1" ] || return 0; done
  TARGETS+=("$1")
}
for r in "${REQUESTED[@]}"; do
  case "$r" in
    all) for x in macos-universal linux-x64 linux-arm64 windows-x64 windows-arm64; do add_target "$x"; done ;;
    host)
      case "$HOST_OS" in
        macos) add_target macos-universal ;;
        *) add_target "$HOST_OS-$HOST_ARCH" ;;
      esac ;;
    macos) add_target macos-universal ;;
    linux) add_target linux-x64; add_target linux-arm64 ;;
    windows) add_target windows-x64; add_target windows-arm64 ;;
    macos-universal | macos-arm64 | macos-x64 | linux-x64 | linux-arm64 | windows-x64 | windows-arm64)
      add_target "$r" ;;
    *) die "unknown target: $r (see --help)" ;;
  esac
done

# --- main --------------------------------------------------------------------------------------
setup_toolchain
VERSION="$(release_version)"
[ -n "$VERSION" ] || die "could not read the version from Cargo.toml"
# The app compiles this in (brand::APP_VERSION), so the binary, its archive and the bundle agree.
export GRAPHELIER_VERSION="$VERSION"
RESULTS="$(mktemp "${TMPDIR:-/tmp}/graphlr-results.XXXXXX")"
trap 'cleanup; rm -f "$RESULTS"' EXIT

# Release binaries are stripped (see compile()); this is done through the environment rather
# than Cargo.toml so `cargo build --release` during development keeps its symbols.

log "$APP_NAME $VERSION  host=$HOST_OS-$HOST_ARCH  targets: ${TARGETS[*]}"
if [ "$HAVE_RUSTUP" = 1 ]; then echo "toolchain: $RUST_TOOLCHAIN ($("${RUSTC[@]}" -V))"; fi
if [ "$DRY_RUN" = 1 ]; then echo "(dry run: nothing is built)"; fi

if [ "$RUN_CHECKS" = 1 ]; then
  log "Checks"
  run "${CARGO[@]}" test --locked
  run "${CARGO[@]}" clippy --all-targets --locked -- -D warnings
fi

FAILED=()
for pa in "${TARGETS[@]}"; do
  # `set -e` must be re-enabled inside the subshell: a failing target is reported at the
  # end and the remaining targets still build.
  set +e
  ( set -e; trap cleanup EXIT; build_target "$pa" )
  rc=$?
  set -e
  [ "$rc" = 0 ] || FAILED+=("$pa")
done

write_checksums

if [ "$DRY_RUN" = 0 ] && [ -s "$RESULTS" ]; then
  log "Artifacts in $DIST_DIR"
  while IFS= read -r f; do printf '  %s\n' "$f"; done <"$RESULTS"
  echo "  checksums: $DIST_DIR/SHA256SUMS"
fi

if [ ${#FAILED[@]} -gt 0 ]; then
  printf '\nfailed: %s\n' "${FAILED[*]}" >&2
  exit 1
fi
