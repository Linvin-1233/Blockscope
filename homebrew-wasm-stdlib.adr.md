# Homebrew Rust 與官方 wasm32 預編譯 std 指紋不相容

Date: 2026-12-27
Source: agent

## Need
在無全域安裝 wasm32 target 的前提下，用既有 rustc/Clippy 跑 worker 的 wasm32-unknown-unknown clippy。

## Tried
- Homebrew rustc/cargo/clippy 1.100.1 (20ddd0171 2026-11-25) + 官方 rust-std 1.100.1 wasm32 預編譯件（自 channel-rust-1.100.1.toml 取得 xz_hash 並驗證一致）放入本機 `--sysroot`：tiny 編譯得 E0514（std compiled by an incompatible version of rustc），儘管兩邊版本與 commit 顯示相同。
- 同機 rustup stable 1.101.0 與 1.95：皆僅裝 native target，未裝 wasm32，無法直接用。

## Decision
改用官方 rust-src 1.100.1（channel toml xz_hash 已驗證）以現有 Homebrew rustc 在專案私有目錄以 `-Z build-std=std` 編譯 std，將 artifacts 裝入本機 sysroot `.agent/sysroots/rust-1.100.1-wasm32`，再以該 `--sysroot` 跑 clippy（exit 0）。證據見 `.agent/evidence/final-round3/wasm-clippy-local-sysroot.md`。

## Revisit when
本機 rustc 不再是 Homebrew 構建、官方預編譯 std 能被現有 rustc 接受，或既有 toolchain 內建 wasm32 target 時，先重驗預編譯路徑再決定沿用本記錄的作法。
