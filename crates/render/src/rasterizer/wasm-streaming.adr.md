# 裸 WASM 的 CPU 串流必須避開背景執行緒和診斷時鐘

Date: 2026-12-27
Source: agent

## Need
`StreamingRenderer` 在 `wasm32-unknown-unknown` 必須逐頁完成 CPU 渲染，並維持半透明幾何的記憶體預算。

## Tried
- Rust 1.100.1、Node 24.21.0：原版建立 renderer 就因背景 writer 的 `spawn` 回傳 `Unsupported` 而 trap，即使只要求一個 worker。
- 只改成單 worker 同步接頁：建立成功，第一批頁面在 `Instant::now()` 仍因 `time not implemented on this platform` 而 trap。

## Decision
裸 WASM 使用單 worker 同步接頁，不讀取 OS 診斷時鐘。Node 實測不透明和半透明各完成一張 32×32 PNG，超額仍回傳 `TRANSLUCENT_BUDGET_EXCEEDED`。

## Revisit when
部署改用有執行緒或單調時鐘支援的 WASM target/runtime，並能重跑相同的逐頁實測來確認該能力。
