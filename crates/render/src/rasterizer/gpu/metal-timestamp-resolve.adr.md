# 在讀取時排序 Metal 的幀計時查詢

Date: 2026-12-27
Source: agent

## Need
在 Apple Metal 保留互動幀延遲讀取及 residency 即時讀取，兩者都需取得同一幀正確排序的 GPU 區間。

## Tried
- Apple M5／wgpu 31.0.1：先提交 resolve 後等待，可讀到零或上一幀的 ticks；同 encoder 的 residency 試驗也失敗 20/20。
- 先等最後一個 marker：residency 0/20；互動測試仍失敗 10/20，兩段重疊，因 translucent 的 vertex-start 可早於 opaque 的 fragment-end。
- 互動的兩個 translucent marker 改用 fragment-end 後，先等待再 resolve 的試驗為 0/20。

## Decision
共用 `FrameTimer` 在 Metal 延到讀取時才等待最後一個 marker 的提交並 resolve，只等相關提交；互動 translucent 邊界與 opaque 的終點採同一階段取樣。

## Revisit when
wgpu 或 Metal 變更，且在目標平台可重現不經該等待也能取得新鮮樣本，或有不重疊的原生幀時間戳可取代分段 marker。
