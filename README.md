# Fedra

Fedra is a lightweight, fast, and accessible Mastodon client for Windows, macOS, and Linux. It is designed to be completely usable with screen readers and keyboard navigation, providing a seamless social media experience without the bloat.

## Documentation

For a comprehensive user guide, including a full list of features and hotkeys, please see the [User Manual](doc/readme.md).

## Building

To build, you'll need cargo, as well as CMake and Ninja for building wxDragon. In addition, you also need LLVM, from LLVM.org.

On Linux, you need the development packages for GTK 3, WebKitGTK 4.1, and ALSA too. On Ubuntu 24.04 or Debian 13:

```sh
sudo apt install build-essential clang cmake ninja-build pkg-config libgtk-3-dev libwebkit2gtk-4.1-dev libasound2-dev \
  libpng-dev libjpeg-dev libtiff-dev libexpat1-dev libgl1-mesa-dev libglu1-mesa-dev libxkbcommon-dev libwayland-dev \
  libxtst-dev libsm-dev libice-dev
```

```batch
cargo build --release
```

This will generate the executable at `target/release/fedra.exe`, or `target/release/fedra` on macOS and Linux.

### Toolchains

- Stable Rust `1.88.0` is the minimum supported version. CI builds, tests, and lints on the latest stable.
- Nightly Rust is only required for formatting with `cargo +nightly fmt`.
- Clippy runs with `clippy::all`, `clippy::pedantic`, and `clippy::nursery` enabled, and CI treats every one as an error.

### Installer

`cargo release` builds the Windows installer with Inno Setup. If Inno Setup isn't installed, the build downloads it to a per-user cache.

On Linux, `cargo release` builds a `.tar.gz` and an AppImage, downloading `appimagetool` in the same way.

## Before Committing

Run the formatter before you commit changes:

```batch
cargo +nightly fmt
```

Set up the repository pre-commit hooks from the repo root:

```batch
cargo install prek
prek install
```

Run the same checks that CI expects:

```batch
cargo +nightly fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## License

This project is licensed under the [MIT License](LICENSE).
