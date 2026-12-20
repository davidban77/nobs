# nobs

Run these six checks from the project folder, each as written, before you call a change done.

1. `cargo build --workspace`
2. `cargo nextest run --workspace`
3. `cargo test --workspace --doc`
4. `cargo clippy --workspace --all-targets -- -D warnings`
5. `cargo fmt --all -- --check`
6. `cargo audit`

For every pull request, GitHub runs the same six checks on Linux x86_64 and builds and checks the two Linux release archives. For every push to `main` and every version tag, it also runs the checks on macOS arm64 and builds and checks the macOS archive: three archives in all. The workflow files are in `.github/workflows/`.

Write no code comments by default.

A paragraph in Markdown is one line, never hard-wrapped.

`reference/` is read-only.

Once per machine, run `rustup target add aarch64-unknown-linux-musl`.

Once per machine, run `rustup component add llvm-tools`.

Build the static Linux arm64 binary with `cargo build --release --target aarch64-unknown-linux-musl -p nobs-cli`. The file lands at `target/aarch64-unknown-linux-musl/release/nobs`.

`.cargo/config.toml` sets the linker `rust-lld` for that target, and `clang` with `tools/llvm-ar` for the C code of the SSH library, because the Mac's own tools cannot make Linux files.

David merges the release pull request; GitHub then makes the tag `v<version>` and the release and adds the files, and a tag pushed by hand still makes a draft release. No session merges the release pull request, pushes a tag or makes a release.
