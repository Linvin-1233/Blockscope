## Transparent block surfaces

- [x] B1: legacy hanging signs now discard transparent samples and use the chain sprite on both sides.
- [x] B2: inspected attached, crossed and wall chains over stone and all three circled sign states.
- [x] B3: streaming, retained mesh and GPU matched on the front view. The dense crop went from 980 holes to zero; `just check` passed.

## Local 32K stills

- [x] Add 16K, keep the existing save path through 8K and stage larger PNGs without hard links.
- [x] B1: accept 30720x17280 and up to 32768 per side locally; reject larger sizes and unsafe full frames before drawing.
- [x] B2: bound pixel, PNG and spatial buffers; publish complete views only.
- [x] B3: compare existing PNG bytes and resource use; check extreme coordinates against CPU bands.
- [x] Document measured limits in both languages. Final checks: `cargo xtask check` and the wasm32 Worker build.

## Still image backends

- [x] Apply spawner pitch after display orientation and shade each viewer face once even when its projection folds.
- [x] Reproduce missing rails, split cubes, abrupt glass rotation and incorrect constrained angles.
- [x] Rotate each block, text and item display around its entity with Minecraft's billboard angles.
- [x] Compare streamed, full mesh and viewer coverage with fixed poses; compare 4K PNGs and exports with main.
- [x] Remove experimental CPU ray output and retain shared traversal and raster tests.
  Earlier entries about the retired backend describe historical builds only.
- [x] Match 547 PNGs against `be046fed` and compare paired runtime and peak RSS across 143 scene/size combinations.

## Continuous CPU rendering

- [x] Measure consecutive textured PNG jobs and process/thread combinations.
- [x] Reject inflated archive reuse (about 1% faster) and measure pool creation.
  Keeping the configured CPU pool alive reduced thread starts from 87.1 to
  2.7 per 1024 image. Explicit overrides live only for the request.
- [x] Drop RGBA reuse and decoded asset caching below the 3% threshold.
  All 120 scene/size medians improved with pool reuse. PNGs and reports
  matched across three orders. After a large scene the next 1024 image
  still had higher p95 latency. RSS rose by less than 1 MiB over the last
  1,000 of 6,000 requests with either cache budget.

## Built-in catalog startup

- [x] Merge #75 and measure catalog parsing, validation and model use.
- [x] Compare lazy built-in models with the fully validated JSON catalog.
  Only 19 of 60 schematics selected model families. Loading the selected
  files on demand saved 8.09% in the 12-scene trial.
- [x] Compare with #75: all 120 medians improved and 998 PNGs matched.
  Against the previous optimizations, large input time and peak RSS fell
  0.78% and 2.10%. Warm native Worker requests varied by case; the largest
  confirmed increase was 0.079 ms. Discard the larger jar buffer (+0.16%).
- [x] Run the workspace check and build the wasm32 worker.

## Small CPU stills

- [x] Measure 12 scenes at 1024 and 4K, including launch and teardown.
- [x] Overlap catalog and archive initialization: 12 scenes, 5 pairs per size,
  geometric mean wall time down 8.48% at 1024 and 4.69% at 4K against #74.
- [x] Preserve byte rounding around all half steps. Across 12 scenes at both
  sizes, widening the final addition saved 4.06% over 7 pairs.
- [x] Stop after the downsampling trial saved only 1.29%; keep existing code.
- [x] Compare against main: 998 PNGs and diagnostics matched. All 120 corpus
  medians improved. Large inputs were 1.91% faster, but geometric mean peak
  RSS increased 0.12% over 15 pairs, missing the memory goal.
- [x] Run the workspace check and build the wasm32 worker.

## Repeated DEFLATE runs

- [x] Isolate standalone parser layout sensitivity and precompute CRC powers.
  First 2 MiB parse overhead fell from 0.419 ms to 0.007 ms on the 9900X.
- [x] Check both binaries, repeated members, fallbacks, wasm32 and differential inputs.
  Peak observed stress ratio: 1.085 with seven-byte buffers. Changing link order
  reversed the 000001 difference in both binaries.

- [x] Check bounded replay, refill errors, checksums and ASCII skips with
  differential inputs and 20 minutes of mutations.
- [x] Compare 4K outputs and paired timings against the parser baseline and A/A.
- [x] Isolate replay, skipped string and code layout costs on 帝国级歼星舰.
  Short ASCII skips brought parse time from 742.5 to 696.5 ms vs main.
- [x] Repeat 15 A/B and A/A pairs on ten inputs, the differential sweep and
  the workspace gate. S1 Heavy and Palace rose by 0.51% and 0.48% respectively.

- [x] Measure match distances, copy and checksum costs, and NBT consumption on
  books, HopperDisk and the Palace. Compare two prototypes on the 9900X.
- [x] Check short periods, noise and ordinary inputs. Keep the existing reader:
  the experimental decoder exceeded the slowdown limits on 000001 and Prism.

## Independent model and neighborhood surfaces

- [x] Measure the cost of removing region wall submission: 3.047 s at 4K 2×.
- [x] B1: Preserve model gaps across material changes and region boundaries.
  Two adjacent regions with different materials previously tested 250,122 faces.
- [x] B2: Match main and mesh replay for all 404 small scenes.
- [x] B3: Compare 15 alternating pairs per case on the 9900X. Wet 4K 2×
  took 874 ms. All 15 real-scene comparisons stayed within tolerance.
  Three of 42 layouts missed strict parity by 0.05–0.20 ms.
- [x] Check the workspace and build the wasm32 worker.
- [x] Compare `42fb89ff` with `756d3f30`: all 186 PNGs matched, geometric
  mean time fell 3.54% and peak RSS fell 0.58%. None of 13 outliers still
  exceeded both 3% and 1 ms over 15 alternating pairs.
- [x] Measure 16 to 16,384 shapes in 786,432 cells at 4K 2×. Dry models
  took 1.71–5.88% longer; submerged models took 59.47–70.25% less time.
- [x] Merge upstream/main through #73 and run `cargo xtask check`.

## Waterlogged models

- [x] Separate fixed faces from exposed water in mixed packets. Add touching,
  separated, overlapping, hollow and mixed regions to the local comparison.
- [x] B1: Keep gaps between submerged posts cheap to traverse. The work test
  requires fewer faces than output pixels with and without one stone edit
  (282,195 faces before the change, without the edit).
- [x] B2: Preserve water surfaces, AO and draw order against main and mesh replay.
  All 404 small-scene PNGs matched both references byte for byte.
- [x] B3: Check the previous regressions with 15 interleaved pairs and main
  controls. Each stayed within 2% or 1 ms. Wet/dry alternation improved 41%,
  glass with a display 35%. On 9900X wet 4K 2× took 370 ms and dry 333 ms.
  All 186 real-scene PNGs matched. Geometric mean time fell 4.16% and peak
  RSS fell 0.75%. Four additional regressions persisted over 15 pairs:
  TuffViewer DDA Hell at 1024 and 4K, stress-20MB and glass-checker at 1024.
- [x] Compare eight link orders: Hell's load penalty reversed; stress and
  glass stayed slower. Inline fluid coverage and specialize drawing by layer.
  Over 15 pairs, Hell changed by −0.09%/+0.58%, stress by +1.69% (slower
  in all pairs) and glass by −0.33%. Wet 4K 2× took 371 ms vs 21.49 s.
  All 404 small scenes still matched both references. `cargo xtask check` passed.

## Block entity positions

- [x] Skip block entities without valid positions in v1 and modern files, keep
  valid entries, and report one count per region and one total on the CLI.

## Local 8K stills

- [x] B1: `--size 8k` writes a 7680×4320 PNG.
- [x] B2: Accept 8192 per side at 4×, reject 8193 even with `--force-limits`.
- [x] B3: Keep preview, service and animation limits and full-buffer budgets.
- [x] B4: Compare large renders across paths and existing PNGs, time and RSS against main.
  All 13 large pairs matched by pixel and 54 existing PNGs matched by byte.
  Overall timing stayed within main-to-main variation. The highest observed
  RSS was 328 KiB above main, so strict peak parity remains unconfirmed.

## Packed block parsing

- [x] Profile both decode passes, validation and statistics on the 9900X and M5.
- [x] Measure bounded decoding and packed index scans against the original parser.
  Keep the existing allocation checks and replay order. Process four IDs
  together and distribute aligned batches across the existing scan workers.
- [x] Compare malformed inputs, rendered output, timings and peak RSS.
  Palace parsing fell 41.5% at UHD on the 9900X. PNGs matched across
  96 files; two small cases exceeded the wall time tolerance and four
  exceeded the RSS tolerance. Both randomized comparisons matched.
- [x] Decode wider IDs in pairs and check widths 1–32. With one CPU,
  parsing 16,777,216 sparse 17-bit IDs fell from 64.1 to 43.1 ms vs PR #70.

## CPU stills: depth and palette boundaries

- [x] Skip empty models before rasterization and keep packet candidates local at capacity.
  Palace visits fell from 555,788,954 to 326,178,546 cells. An empty
  phase budget leaves the original packet walk available.
- [x] Keep quantized packet spans inside scene bounds.
- [x] Preserve local gaps regardless of palette order and verify work and pixels.
  All 251 corner edits had identical work in three palette orders. Decoded
  RGBA matched across the review cases, 200 new seeds and 71 UHD inputs.

## CPU stills on large terrain

- [x] Measure cell visits, decode time and retained storage.
  Of 3.28 billion probes, 2.83 billion found no drawable faces and 273 million
  missed all regions. Packed states occupied 3.11 GB after two decode passes.
- [x] Reduce redundant work while preserving exact samples and repeated regions.
- [x] Compare 4K output, time and RSS on real scenes and run final checks.
  Palace cell visits fell to 556 million. CPU rendering took 34% of baseline
  on the 9900X and 37% on M5. Decoded images matched across all 96 UHD views
  and the 60-file corpus. Some small cases had higher measured RSS.

## Direct PNG output

- [x] Share local client selection with the viewer.
- [x] Render by file, protect implicit paths and migrate CLI callers.
- [x] Update bilingual examples and verify output and performance.
- [x] Number implicit PNGs safely, including concurrent and multi-view output.
- [x] Explain mismatches with game versions and verify the release CLI.
- [x] Allow 4096-square local images on bounded CPU paths and document --ss.
- [x] Show measured image summaries and provide path-only output.
- [x] Propagate page limits to chest neighbors and explain local safety limits.
- [x] Verify the release CLI, workspace checks and five paired S1 Heavy runs.

## Viewer loading (#67)

- [x] Preserve block state collision order and check other resource collectors.
- [x] Compare CPU UHD pixels, time and peak memory and run final checks.
  S4 Heavy, S5 Heavy and 000001 matched main and the previous revision pixel
  for pixel. Median time and peak RSS stayed within 1% of the previous revision.

## Viewer loading (#66)

- [x] Compare the six loading changes with main's archive and stream preparation.
- [x] Measure resource reuse, sign layout, voxel visits and earlier device startup.
  Keep the Windows allocator from main to avoid extra peak working set.
- [x] Compare UHD pixels, latency and memory with main and run final checks.
  All pixels matched. DX12 S1 peak working set rose 6.8%. The Metal 000001
  opening regression did not recur after local builds finished. Native window
  rotation presented 90 frames; manual mouse input and resize remain unverified.

## Viewer review fixes

- [x] Keep foreground glass unchanged when an opaque display hides a large face.
- [x] Check visible glass order against CPU after rotation.
- [x] Measure zoomed control171 against main and both revisions, then check frame splits.
  Main split every frame on Windows. Both larger-window trials slowed S4, so retain
  the existing replay window and report the remaining gap to 02272a6.
- [x] Compare the final viewer on all three backends and run the workspace checks.
  The 14 cases and 200 seeded scenes matched 44472f6. Vulkan control171 opening
  and DX12 S1 Heavy frame time exceeded the timing tolerance.

## Viewer material passes

- [x] Compare block-only shader inputs, dispatches and uploads across all three revisions.
- [x] Isolate residual Vulkan costs with interleaved single-change runs.
- [x] Restore the measured fast path and check the feasibility limits.
  The oversized-face restart cost persisted even on grids without such faces.
- [x] Verify that the shader cache separates oversized faces, ordinary faces and display glass.
- [x] Restore visit accounting on block grids so zooming into a wall does not split the frame.
- [x] Compare 81 Metal cases and 200 seeded scenes with the glass reference.
- [x] Compare three interleaved launches and all views across 81 cases on each backend.
  All views matched the glass reference. Timing and process memory have exceptions.
- [x] Complete the dedicated memory comparison. All sampled GPU peaks stayed within 1.1×.
- [x] Check speculative compilation on Metal and DX12. Detaching the alternate pipeline
  did not consistently recover the opening time, so keep the current warmup.
- [x] Measure one continuation prototype. Discarded: all three backends missed the
  000001, S2 and S3 frame limits despite matching all three views.

- [x] Initial A gate: specialize by material and compare 4K frames.
  Metal S1 took 5.695 ms against a 5.653 ms limit, within the 0.1 ms tolerance.
  Vulkan 000001, S1 and S2 exceeded the adjusted limits. All first frames
  matched `02272a6` on both backends. The subsequent restart change is recorded above.

- [x] Measure opaque shading and deferred transparency on seven 4K cases.
  All 14 first frames matched `02272a6`. Discarded the replay prototype:
  000001 took 21.28 ms on Vulkan and 18.70 ms on Metal. S4 also exceeded
  both limits. The second stage repeated the opaque traversal on deferred rays.

## Viewer glass and depth

- [x] B1: separated, overlapping large glass displays follow sample depth.
- [x] B2: an opaque display beside a glass stack leaves the last byte unchanged.
- [x] B3: a coincident opaque display leaves the submitted block visible.
- [x] B4: coincident large glass displays blend over glass blocks in submission order.
- [x] Measure pipeline warmup and frame time across the review cases.
- [x] Verify the glass depth test against a coincident opaque display and a water boundary.

## CPU still integration

- [x] Rebase the unified traversal on #62 and #63.
- [x] Reuse scene preparation, occupancy and ordered PNG output.
- [x] Share CPU animation preparation and retain ordered projected page slices.
- [x] Measure four-sample edge evaluation on S1–S3 and retain scalar evaluation.
- [x] Compare decoded pixels, time and memory with main.

## Windows 4K CPU 匯出

- [x] Windows 11／i9-14900HX 的 4K SS2 CPU 匯出：S3 預設走 Rows 落盤；S1 不落盤。
- [x] Rows 分桶與射線格網各做八組交錯對照，PNG 逐 byte、統計一致；端到端未達保留門檻，兩項皆撤回。數據見 `.agent/evidence/windows/`。
- [x] `bd94b48` 的 S1 4K SS2 CPU `serve` 暖機後，PNG 階段占端到端約 48–52%。
- [x] `serve`／`supervise` 共用 `render` 的 PNG 編碼。S1 八組交錯對照，端到端中位數 522.4 → 264.5 ms，PNG 259.5 → 46.8 ms；峰值工作集 518.0 → 536.6 MiB。解碼像素不變，新版 PNG 與 `render` 逐 byte 一致。證據見 `.agent/evidence/windows-serve/`。

## 查看器效能

- [x] 修正重叠面测试的环境光输入，保留深度断言。
- [x] 按实际空间划分模板实例和普通几何，验证远距、倍增和混合场景。
- [x] 接入 #64 的准备流程，沿用统一索引在重叠边缘的结果。
- [x] 对照合并后的主分支，复核三后端画面、帧时和峰值内存。
- [x] 分段量測開啟時間，縮短實體準備與索引建立。
- [x] 減少多層玻璃走訪工作，保持混合結果。
- [x] 減少實體走訪工作，驗證增量成本與三後端畫面。
- [ ] 4K 离屏拖动：S5 三后端达到 90 FPS，S3、S4 尚未达到。

## 查看器缩放

- [x] 普通视角不增加空格计费，重复绘制超限视角不重试整帧。
- [x] 后台上传细节并编译管线，窗口绑定现有画面目标。
- [x] 多区域索引已确定放不下时跳过完整编码。
- [x] 保留放得下的完整方块索引，概览取色遵循原有页面顺序。
- [x] 纯方块超出单帧工作量时分段绘制，加载细节共用画面资源。
- [x] B1 含实体场景只建一份射线索引，调整窗口不重建。
- [x] B2 细长投影全景保持可见，放大后显示原始方块和水面。
- [x] B3 加载的细节分段后仍超限时恢复概览，改变视角后能重新加载。
- [x] B4 平移后滚轮仍能放大到纹理细节，Home 复位，I 切开方块。
- [x] B5 从指定角度开始旋转，按实际呈现帧数退出。

## General CPU stills

- [x] B1 Check work under single block, placement, material and scale changes.
- [x] B2 Keep work linear for deep glass and preserve exact far layers.
- [x] B3 Bound phase storage across equivalent states.
- [x] B4 Match page coverage at extreme zoom.
- [x] Measure slice traversal and reverse glass before changing the spatial index.
- [x] Limit axial runs by column and stream deep glass in reverse order.
- [x] Compare decoded pixels on new random inputs and the small schematic corpus.

## CPU still review

- [x] B1 Keep foreground sheets across display instancing.
- [x] B2 Ignore fully transparent faces when choosing the glass sort key.
- [x] B3 Preserve even the farthest contributing low-alpha layer.
- [x] B4 Respect catalog suppression and prepared geometry limits.
- [x] B5 Count winning non-air blocks before reporting completion.
- [x] Compare supported camera angles and 47 small drawings, including a separate FlyingDutchman check.
- [x] Compare performance curves, decoded images and corpus; run workspace, GPU and wasm checks.
- [ ] Keep the low-alpha doubling curve within 1.5 through 16,384 layers.
- [x] Measure render, bench, serve and animate batches at 2, 8 and 33 frames.
- [x] Reuse view-independent placement and model data within the scene cache budget.
- [x] Compare eight views or iterations and two animation frames on S1, S4 and S5 Heavy.

## CPU entity stills

- [x] B1 Respect opaque depth across terrain, fluids and supplemental geometry.
- [x] B2 Preserve submission order at equal depths.
- [x] B3 Blend translucent displays and glass in the original order.
- [x] B4 Preserve text coverage, including billboards.
- [x] Compare complete renders, diagnostics, time and peak memory against main.
- [x] Document sampled pages and the proposed camera-independent block counts.
- [ ] Keep adjacent workload ratios within 1.5 for dense rotated displays and signs.

## CPU block stills

- [x] Compare seeded mixed blocks against the page renderer, including fluid surfaces.
- [x] Bound glass storage per sample and enable eligible CPU streams.
- [x] Compare pixels, time and memory on the benchmark hosts.

## Pull prototype

- [x] Measure exact packet traversal against main on Heavy, ordinary and extreme builds.

## 舊版投影

- [x] B1 超出已知版本時採用最近的實體設定，保留 fallback 診斷。
- [x] B2 實體材質依材質包可用的新舊路徑載入。
- [x] B3 改名方塊雙向匹配材質包。
- [x] B4 僅渲染時轉換舊煉藥鍋狀態。
- [x] 核對選區座標、像素及耗時。

## 牆的模型與材質

- [x] 22 種牆各有含水、無水兩個不含柱或牆身的狀態。保留空模型後，000001 和 gtmc_dense 的缺失模型及貼圖均歸零，S1–S5 的 4K SS2 PNG 不變。

## Still PNG

- [x] B1 render 加 greedy 保留原圖與三角形。
- [x] B2 bench 按 render 串流建模，保留 JSON。
- [x] B3 4K 像素、大小、峰值與速度比對；兩台 1080p 複測及 i7 與 Tuff 的 4K 對照。

## 方塊預設狀態

- [x] 確認未提供 axis 的深板岩和石英柱無法匹配模型。
- [x] 渲染時依區域版本補足缺少的屬性；已核對深板岩、石英柱頂面及完整投影 PNG。
- [x] 精簡載入保留重複層並合併預設狀態計數；000001 和 gtmc_dense 的 4K SS2 PNG 與 75d67a0 逐 byte 相同。

## 查看器发布前审查

- [x] 合并分页回放与默认方块属性；将砖墙和深板岩瓦墙的备用纹理限定在查看器中。

- [x] B1 重合流体与不透明展示实体在两条管线中颜色一致。
- [x] B2 按载入完成时的可绘尺寸分配显存。
- [x] B3 后台异常退出并报告错误，关闭窗口不等待载入。
- [x] B4 重复字符串回退时列表容量不超过已计账的元素数。

## 查看器交互

- [x] 合并 #55 的 mipmap 和 NBT 计账修正。
- [ ] B1 Metal FIFO 改为三个显示缓冲，保留每帧状态检查。需要在接电、内存压力为 1 时确认窗口帧间隔。
- [x] B2 先显示 Loading，后台准备场景。小窗口按最小尺寸载入，首帧通过检查后显示模式。
- [ ] B3 RTX 3060 的 S3、S4、S5 提升至 8.70、33.32、34.96 FPS，stress-max 10.43 FPS。七例首帧不变，工作量超限仍报错。尚未达到复杂场景目标。

## 拖动审查

- [x] B1 深层透明续走并限制工作量；B2 调整尺寸遵守显存预算。
- [x] B3 贴图超限报错；B4 外伸模型完整取景；B5 5K 窗口缩放。
- [x] B6 隐藏模型；B7 保留 NBT 公开枚举和重复书页哈希；B8 极小离屏输出报错。
- [x] 合并 #55，保留完整解析的共享书页和查看器的精简读取。按格网和实际模型选择计数管线；768、4096 层低透明度玻璃都返回射线预算错误。
- [x] RTX 3060 4K 离屏旋转：000001、synthetic-entities、blockscope-stress-max 分别为 119.57、388.62、10.05 FPS，首帧 PNG 与 9412d38 相同。
- [ ] M5 同三例平均 85.53、181.77、34.22 FPS，首帧 PNG 与 9412d38 相同。000001 仍低于 90 FPS，首帧平均 0.982 秒。

## 4K 互動

- [x] 檢視器精簡讀取、共用展示實體模型，依資料版本選材質。兩台 4K 離屏旋轉均無缺頁；HopperDisk 26560 顯示 Overview 32³。小鸟游星野以正面開啟，M5／RTX 3060 僅 8.88／5.74 FPS。
- [x] `--force-limits` 下重複書頁共用記憶體，保留逐頁雜湊；12345 和 HopperDisk 26560 的 inspect、stats、validate 均完成。
- [x] 深層透明：雙向 BVH、最近 16 層續取、每射線及全幀工作量限制和完成標記。M5／RTX 3060 兩個 stress 檔均可持續拖動；各兩視角與 CPU Exact 覆蓋差 0，仍有色差。
- [ ] 兩個 stress 檔均未達 4K 90 FPS。一般場景在兩台的單次測速有低於基準的項目，尚未確認不退步。

- [x] 導覽把實體、方塊實體及文字建成 BVH，與方塊共用深度與透明排序；M5 固定組 512×384 覆蓋相同。4K 大量掉落物用固定點交界修復邊緣，稀疏格跳躍改以交界時間選格，避免來回走訪。
- [ ] 特殊龍材質通道明示不支援；部分場景首幀仍超過 1 秒。
- [x] 審查 P1/P2：透明層按鍵分批重走並保留背景，單格總覽符合 WGSL 最小綁定，極小視窗暫停。固定驗收另含紅石與染色、混合流體、終界門、動態方塊實體、Glowing 診斷與遮擋。

- [x] 審查 P0：長射線四個視角與 CPU 覆蓋相同。檢視器與 `drag_bench` 保留 NBT，用完整場景準備實體與方塊，用 GPU 網格或明示整景 CPU Exact 回退。五個 synthetic 案例各三個視角覆蓋、RGBA 差均為零。

- [x] M5 Metal `000001` 4K SS1，慢拖／快拖／跳轉各三趟，`da737c5` 71.35／75.99／66.26 FPS。Apple Silicon 改用 4×16 compute，走訪結束再排序最多 16 層後 76.92／81.89／71.66 FPS，1,152 幀零缺頁，另三趟終點圖與原版相同。f16 改變像素，不採用。
- [x] M5 空格走訪與面求交分開，保守排除旋轉殘差與跨格候選。4K 三趟平均 98.51／103.90／92.76 FPS，另回讀 384 個移動視角的雜湊與 `489f4a9` 相同，終點靜止無變化。RTX 3060 的 Vulkan、DX12 都加快。
- [ ] M5 4K 合併 p95 11.053／10.811／17.799 ms，跳轉仍超過 11.1 ms，慢拖第二趟也超過。三條路線各三趟均達標的最高實測 16:9 尺寸為 2784×1566。
- [x] `docs/zh/viewer-dxc.md` 記錄 DXC 版本、檔案大小、授權疑點及 FXC 回退實測。未將微軟二進位加入專案。

- [x] `viewer` 範例可用滑鼠旋轉、平移、縮放，Home 重設，標題列顯示 FIFO 呈現 FPS 與 p95。M5 實際視窗連續呈現 96 幀，Windows 已建置並驗證離屏模式。

- [x] 首幀可直接使用模型光線，靜止時保留相同路徑。已量水、透明、洋紅、AO、跨格與流體高度，CPU Exact 差異仍在。
- [x] 8³ 稀疏索引、軸向空區距離、單狀態區域共用邊界形狀。M5 HopperDisk 完整索引 25.35 MiB，gtmc_dense 超出預算時自動使用 2³ 材質總覽。
- [x] 000001 4K SS1：RTX 3060 Vulkan 慢拖、快拖及跳轉各三趟 120.08／126.07／120.25 FPS，p95 8.832／8.824／10.981 ms。1,152 幀零缺頁，移動與停止同視角像素相同。
- [x] `a257b5a` RTX 3060 Vulkan：一般權限子程序排除 `dzn_icd*` 後，首幀 0.758–0.872 秒，慢拖／快拖／跳轉 138.39／147.33／132.66 FPS，合併 p95 7.793／7.523／11.074 ms，1,152 幀零缺頁。跳轉第二趟 p95 11.208 ms。
- [x] `a257b5a` RTX 3060 DX12 + DXC：首幀 0.793–0.902 秒，慢拖／快拖／跳轉 137.07／144.40／135.91 FPS，最差單趟 p95 10.211 ms，1,152 幀零缺頁。四個大場景均開啟完整模型；32 MiB 測試使用 2³ 總覽。
- [ ] Vulkan 對 CPU Exact 三個終點仍差 6,607／5,298／7,684 像素。透明對非透明差 0，仍有內部幾何邊界、預乘 alpha 量化、近共面深度排序差異。

- [x] 000001 可關閉的全場景方塊預覽，停止後回完整網格。RTX 3060 截圖趟慢拖 973、快拖 922、跳轉 944 FPS，零缺頁。色盤方塊有明顯色差。
- [x] 改用共享模型與材質圖集。4K SS1 三趟慢拖、快拖、跳轉平均 103.81、107.54、103.01 FPS，p95 最多 13.072 ms，零缺頁。拖動省略 AO 與透明混合，放開後完整重繪需 118–198 ms。

## PR 55 review

- [x] B1 NBT 清單、陣列成長不超過計帳容量，截斷輸入仍分段配置。
- [x] B2 mipmap 配置前檢查額度，重用不重複計帳。
- [x] B3 serve 計入快取後才產生的貼圖。
- [x] 比對兩台機器的 12 執行緒分段耗時、峰值與 PNG，完成檢查和回覆。

## Final scenes review

- [x] B1 透明大型取樣不改變一般玻璃順序。
- [x] B2 SS3 縮小展示面在記憶體與溢寫使用相同材質層級。
- [x] B3 Quad 與 EntityQuad 保留原有結構字面值與完整解構。
- [x] B4 實體索引不保留不可見書頁。
- [x] B5 重複層壓縮不受欄位順序影響。
- [x] B6 負尺寸與 v1 回退的實體位置和完整解析一致。
- [x] B7 出圖保留中繼資料與待處理刻驗證。
- [x] B8 gzip 超過解壓額度回報 NBT_LIMIT_EXCEEDED。
- [x] 更新雙語限制，核對五張 4K PNG、完整檢查與 PR 草稿。

## CPU 半透明共邊

- [x] B1 一般與縮放面共邊、對角線各混合一次，鄰面不漏蓋。
- [x] B2 保留不透明面的覆蓋規則。
- [x] B3 完整網格、串流、溢寫與 deep 一致，保留提前停止證明。

## 正交投影遮擋

- [x] B1 混合狀態共用逐取樣遮罩，鏤空邊界與半透明面不能誤擋。
- [x] B2 僅解析可能命中的方塊與鄰域，保留提交順序與決定性。
- [x] B3 9900X 4K SS2 的 11 份 PNG 與參考逐 byte 一致，Tuff 與兩份 HopperDisk 另以 8 緒確認 JSON、啟用決定及建模統計；`cargo xtask check` 通過。
## 縮放展示實體

- [x] B1 小面依螢幕範圍分桶，保持混合順序。
- [x] B2 依 UV 各軸縮小倍率選擇含 alpha 的 mipmap，次像素薄片共用末級。
- [x] B3 共邊與對角線取樣只覆蓋一次，後續已套用到一般建築的半透明面。

## CPU 玻璃方塊

- [x] 分解四個場景：Prism 與 overdraw 以解算為主，dda 與 Tuff 以建模、投影與光柵或溢寫前篩選為主。
- [x] B1 一般玻璃依深度鍵及提交序反向取樣，僅在四通道位元組確定時略過尾端。
- [x] B2 小面僅剔除無法命中取樣中心或確定受遮擋者，保留閉邊。
- [x] B3 八份 4K SS2 參考 PNG 逐 byte 一致，四份主案例另以 8 緒確認；`cargo xtask check` 通過。
## 大量實體

- [x] B1 重複的實體保留位置與順序，依實際配置計費，原始數量仍受限。
- [x] B2 顯示實體套用 16 元素矩陣。
- [x] B3 串流重播保留既有 4K 與合成案例的 PNG，驗證兩個視角。
## Huge projection

- [x] B1 Keep the default region limit and accept 4097 small regions with `--force-limits`.
- [x] B2 Bound retained packed data before allocation; preserve random reads, counts and hashes.
- [x] B3 Render visible pages with their neighbours and compare five 4K SS2 references.

## 串流讀取投影

- [x] B1 讀完整串 gzip，驗證最後成員的校驗碼。
- [x] B2 略過不可見資料時，配置量不隨解壓量增加。
- [x] B3 略過區段仍檢查截斷、長度與深度。
- [x] B4 驗證 12345、4K SS2 與合成案例；三份大型投影及五份合成案例的 PNG 與 f843141 逐位元組相同。

## CPU stills integration

- [x] 解除深層透明三角形數量限制；每面只溢寫一次，分區解算，單列超額時分批合併取樣。

- [x] 大型半透明面命中處依取樣深度排序；保留一般玻璃原有順序與深層合成的位元組判定。

- [x] 每個視角寫完即關閉 PNG；由監督程序按次清理暫存目錄，保留整批成功後才發布的行為。

- [x] 整合可見性判斷與深層半透明解算；固定暫存額度，統一單檔溢寫與錯誤回報時點。

## CPU owner selection

- [x] 統一原生批次與透明暫存額度，同步建立溢寫檔，平行分類空區。
- [x] 用調色盤頻次及壓縮資料的相鄰變化限制走訪，保留 000007 與 HopperDisk 篩選；四份實檔 PNG 一致。
- [ ] 24 緒兩趟平均：000001、gtmc_dense、HopperDisk 相對 e103c02 分別多 4.4、5.2、11.4 ms。

## Owner cost

- [x] 依不可剔除面下界限制網格與稀疏走訪；未篩選遇到額度或暫存錯誤時重建一次，剔除頁計入進度。
- [x] 分離區域不扣覆寫額度；保留封閉內腔外殼及一般入口邊界、外伸鄰域與稀疏逐面篩選。

## 大型 NBT 與亞像素模型

- [x] 量測載入階段的 RSS 與狀態陣列所有權；分塊解壓並在轉換陣列時釋放已讀區塊。
- [x] 量測稀疏頁面並以亞像素位置篩選重複模型面，驗證跨字與頁邊界。

## Ray direct

- [x] 將建模額度與走訪的效能估算分開；快取、56/57 worker 與 4K SS2 使用未篩選時超額的封閉棋盤。

- [x] 量測兩個場景第一格命中、保守候選與剩餘建模工作。000001、gtmc_dense 分別只有 7,258、5,926 個第一格候選（16×16 邊界估計），轉測非完整模型。
- [x] 每軸取一個不可剔除的不透明矩形，縮減命中格後方的建模候選。四視角及玻璃、水、外伸合成例縮圖前深度和顏色逐位元相同，1、10 worker 的完整 JSON 與 PNG 相同。
- [x] 5c04d4e 對照 19699c1，M5、9900X 各十對均較快，峰值 RSS 下降。
- [x] 以分層取樣的模型面及鄰格估算取代百萬格門檻，按投影外框逐列裁切。
- [x] 量測相鄰光線、共用標記、空區跳躍。兩機八場景對照永不篩選，PNG 逐 byte 相同。12345 兩版略過方塊實體 NBT，戰艦兩版僅在測試建置提高陣列上限。000001 中位 M5 1.72 秒、9900X 1.74 秒。

## 000001 4K SS2 CPU 串流

- [x] 驗證原生 16×16 最近鄰貼圖預轉，限制展開的像素資料在 4 MiB 以內。
- [x] 量測組裝輸出時的 tile、輸出與配置器保留記憶體。
- [x] 延後配置未繪製的透明 tile，核對輸出與 1、10、24 worker 效能。
- [x] 取樣群組對齊時逐 tile 量化與縮圖，跨界時保留全幀縮圖。
- [x] 按批次首次觸及的 tile 順序重用投影索引列表，保持各 tile 的提交順序。
- [x] 密集 tile 改用直接索引，確認全畫面覆蓋時不保留映射表。
- [x] 按輸入面數的一半預留不透明投影表，超過時正常擴充。
- [x] 超出逐 worker 位圖預算時共用標記，驗證 257³ 與一億格密集場景。
- [x] 以畫面分塊和稀疏區域索引處理任意跨度，避免配置整個稀疏外框。
- [x] 依 16³ 頁的投影區間跳過戰艦周圍空區，覆蓋多區域、極長條與 1024³ 案例。
- [x] Exact 串流的平面保留單一世界座標，非平面另存四個頂點深度。
- [x] 比較 9900X 與 i7-13700F 的出圖關鍵路徑及半透明暫存成本。
- [x] 可用記憶體至少 4 GiB 時，原生 CLI 全幀串流保留至多 524,288 個半透明三角形。
- [x] 逐項交錯量測，核對 PNG、JSON、峰值記憶體及不同 worker 數。
- [x] 量測 gtmc_dense 的載入、建模分批、配置器、透明暫存與 P/E 核。
- [x] 保留預設限制，強制模式驗證帝國級殲星艦及 HopperDisk；50 GiB 程序限制內完成 HopperDisk 4K SS2。
- [x] 整合大型場景篩選、配額重播、貼圖與投影最佳化，核對五案輸出；半透明溢寫改用 8×8 圖塊分桶。

- [x] 計算最終取樣貢獻與已遮蔽幾何的統計成本。
- [x] 在原生 Exact 串流前按取樣標記可見方塊，保留鄰格與實際配置限制。
- [x] 單 worker 也標記全部取樣，128 MiB 預算只限制同時標記的工作數。
- [x] 重現並測試鏤空葉片剔除相鄰立方體入口面的情況。

## 0.6.1 补丁发布

- [x] 保留已公开的 `v0.6.0` 标签；按用户选择改发 `v0.6.1`。
- [x] 黄金 manifest 使用固定测试版本输入，完整 JSON 断言保留；CLI 另断言实际包版本，避免每次发布重录黄金文件。
- [x] 同步补丁版本、内部依赖、锁文件、安装示例及中英文发布说明。
- [x] 黄金与 CLI 集成测试 33 项通过；工作区格式、CLI/xtask 全目标 Clippy（`gpu,diagnostics`，拒绝警告）、发布元数据预检和 `verify-tag v0.6.1` 通过。

### 默认图像流式网格与协议 v6

- [x] 材質快照與即時查詢共用狀態鍵，合併模型與材質資訊。9900X `000001` 4K SS2 對 `3da5e12` 等效版，10／24 執行緒各 10 對全勝，配對中位快 3.38%／3.45%，峰值 RSS 少 65.68／62.05 MiB；40 趟 PNG 和完整 JSON 逐 byte 一致。
- [x] 取景按模型最大外伸量略過區域內部，保留頁內浮點運算及邊界發射判定。對 `2a01b63`，10／24 執行緒配對中位快 1.71%／1.51%；旋轉模型跨負座標邊界、後置空氣覆蓋與量化案例通過。
- [x] 多 worker CPU 串流按 tile 列平行組裝 RGBA，單 worker 與裸 WASM 保留逐 tile 複製。對 `14a3438`，10／24 執行緒配對中位快 2.60%／2.80%，40 趟 PNG 和完整 JSON 一致。

- [x] CLI 光栅、服务 PNG 与 Worker 复用场景准备，按页重放方块、实体、文字和方块实体；保留完整取景、显式 `off`、坐标和状态 ID 语义。
- [x] 更新 v6 握手和中英文迁移说明；隔离请求资源，渲染或编码失败时清理 PNG 暂存。
- [x] 验证多页组批与大页独占：原生 150,000、裸 WASM 32,768 是组批门槛，大页仍受剩余网格配额约束，补充几何每批最多 4,096 个四边形；保留输出暂存、透明面临时存储与 GPU 内存预算。
- [x] 採用原生多 worker CPU 每次 draw 最多 600,000 面；建模門檻仍為 150,000。單場景 4K SS2 對原設定兩批配對中位均快 0.20 秒（9 勝 1 負），峰值 RSS 分別多 28.89、58.08 MiB，PNG 和完整 JSON 逐 byte 一致。
- [x] 修复跨页取景的替换坐标，保留区域端点溢位检查；同步中英文 Worker 流式渲染与 WASM 建页说明。
- [x] 恢复单线程半透明写入器对首次溢写错误的保留，验证后续写入和收尾均返回同一错误。

- [x] P1 密集贪心网格：以紧凑源面引用替代按 256 倍配额保留的待合并面，并在存储前检查输出下界。64 个小立方体、四边形配额 8,192 时，实测峰值 RSS 从 138,672–139,228 KiB 降到 4,220–4,280 KiB；256 MiB `RLIMIT_AS` 下，216 个小立方体从进程中止变为退出码 2；1,572,864 个可合并输入面仍输出 55,296 面。
- [x] PR #52 追回 main（`10081ae`，相对 GitHub 头 `7b21411` 新增 9 个提交）：密集页已准入的行跨空闲 worker 共享、每次 CPU draw 保持完整 mesh batch、遮挡覆盖加速、重 tile 按像素行分工、待提交 CPU 投影与已准入建模重叠。跨批重复投影的修正把每 draw 的投机未命中限制为一次；批次合并后舍弃已准备的切片，只在 flush 时对合并后的 draw 投影一次，避免对增长前缀反复投影。
- [x] 最终 A/B 十轮（正逆各五轮；M=main、F=原 #52、R=`10081ae`、O=旧版）：合计 wall 中位 M 2.665 秒、F 3.550 秒、R 2.655 秒、O 1.745 秒。R 相对 F 配对中位快 0.900 秒（9/0/1）、按中位缩短 25.2%，相对 M 配对中位快 0.020 秒、已与 main 持平；R 的 PNG 与完整 JSON 在正式趟中与 main 逐 byte 一致。R 峰值 RSS 中位 605.76 MiB，较 M 少 11.3%、较 F 多约 7.9 MiB；sys 中位 1.460 秒，仍高于 M 的 0.530 秒。旧版 1.745 秒未达到，且其 PNG/计数口径不同于 M/F/R，不能当作同输出目标直接对比。
- [x] 未采用：建模时提前剔除已遮蔽面的 E，其配对方向在两批间相反；R 上再加 glass early-depth filter 的 G，相对 R 配对中位慢 0.035 秒（2/1/7）。两者均不进入本分支。
- [x] Linux gates（`10081ae`）：`cargo xtask check`、`cargo build --workspace`、带 `gpu,diagnostics` 的全目标 Clippy 通过；与 PR #50、#51 的合成合并均干净且远程 `cargo check`（`gpu,diagnostics`、全目标）通过，保留与其他 PR 的整合。额外 diagnostics 的主轴平手测试在 Linux 的差异为既有差异，本分支 diff 未触及该 visibility 代码。
- [x] 跨 tile 精确计数（`ed5d3f1`）：仅当 tile size 为 2 的幂时，跨 bin 以 guard 精确计入已证深度的隐藏四边形，近 tie 与非 2 的幂沿用原路径/单 bin。最终十轮（正逆各五轮、同前参数）：main 2.865 秒、`24baed2` 2.885 秒、跨 tile 版 2.780 秒，配对中位快 0.105 秒（10/10）、对 main 快 0.080 秒（9/10），RSS 中位 595.33 MiB 且 PNG/JSON 与 main 逐 byte 一致。旧版 1.925 秒口径不同（像素差 1,556、`pixelsTested` 计数不同）仍未达；B bounds 与 G 格点快取不采用。Linux gates（`ed5d3f1`）的 xtask、build 与带 `gpu,diagnostics` 的全目标 Clippy 通过。

## 0.6.0 发布准备

- [x] 核对上一发布 `v0.5.2`、GitHub Release 说明提取和 crates.io 发布依赖顺序。
- [x] 将工作区、内部路径依赖版本与锁文件同步为 `0.6.0`；补入发布列表缺失的 `blockscope-parallel`。
- [x] 整理中英文 `0.6.0` 发布说明，包含实体支持、实验性 DDA、自动后端选择和 3D GPU 库会话。
- [x] 将 Full Changelog 改为 `v0.5.2...v0.6.0` 提交比较链接，同步安装和协议文档。
- [x] 验证 15 个工作区包和 55 条内部依赖声明；锁文件仅改工作区版本，未更新外部依赖。发布脚本的实际元数据预检通过，缺少发布依赖和旧版本约束两种错误均被拒绝。
- [x] 中英文 `0.6.0` 版本节与 Full Changelog 链接提取通过；`cargo fmt --all --check`、CLI/xtask 全目标 Clippy（`gpu,diagnostics`，拒绝警告）和 `cargo xtask verify-tag v0.6.0` 通过，旧标签版本被拒绝。本轮未执行全量测试或跨平台打包。

本轮仅准备文件，不创建标签、不推送、不发布；保留其他已有未提交修改。

- [x] 修复 `crates/cli/src/runtime/bounds.rs` 测试辅助函数的 `needless_range_loop`：改用 `into_iter().enumerate()`，保留坐标顺序和边界计算，不屏蔽 lint。

## 剩余超长文件拆分

只拆分文件与模块，保留公开 API、诊断输出、原测试断言、条件编译和忽略条件。
所有入口与新增模块均须不超过 800 行；不处理本文既有冲突。

- [x] `crates/render/tests/gpu.rs`：按渲染、交互、驻留和遮挡回归拆分。
- [x] `crates/cli/examples/cost_attribution.rs`：分离配置、报告数据、执行与输出。
- [x] `crates/entity-mesh/tests/animal_equipment.rs`：按装备与历史模型回归拆分。
- [x] `crates/cli/tests/cli.rs`：分离检查、网格、渲染、材质与输入验证测试。
- [x] `crates/entity/tests/humanoid_saved_state.rs`：按人形状态与模型回归拆分。
- [x] `crates/entity-mesh/tests/dropped_items.rs`：分离掉落物回归，保留原 hover 子模块。
- [x] `crates/entity/tests/animal_equipment.rs`：按装备解析与历史版本回归拆分。
- [x] `crates/video/src/encoder.rs`：将编码器测试移入 `encoder/tests.rs`。
- [x] `crates/render/src/visibility/pyramid.rs`：将金字塔测试移入 `pyramid/tests.rs`。
- [x] `crates/render/src/visibility/coverage.rs`：将覆盖测试移入 `coverage/tests.rs`。
- [x] `crates/render/src/visibility/attribution.rs`：将归因测试移入 `attribution/tests.rs`。
- [x] `crates/material/src/source.rs`：将资源读取与预算测试移入 `source/tests.rs`。
- [x] 验证 `crates/` 与 `xtask/` 的 660 个 Rust 文件均不超过 800 行（最大 797 行）；工作区格式、相关库全目标 Clippy、CLI 的 cli 集成测试和 cost_attribution 示例 Clippy，以及 CLI 全目标 cargo check 均通过，覆盖 diagnostics 与 gpu,diagnostics。CLI 全目标 Clippy 另被未改动的 `crates/cli/src/runtime/bounds.rs:268` 中既有 needless_range_loop 阻塞，本次未修改该处。

## 代码规范与功能目录整理

保持现有行为、公开 API、协议和资源内容；只调整文件归属、模块声明和相对引用。
保留本文既有冲突与其他任务，不混入历史冲突处理。

- [x] 检查 rustfmt、Clippy、800 行约定及平级目录中的模块归属。
- [x] 将实体状态子模块、物品特殊模型和方块实体实现及测试移入各自功能目录。
- [x] 将 GPU 后端、遮挡剔除、分页驻留、诊断探针和 WGSL 着色器分别归档；将 compact、cull、state_table 的测试拆到所属目录。
- [x] 将 xtask 的模型审计、实体同步和物品覆盖测试归入所属目录，并拆分过长的审计模块。
- [x] 检查迁移后的格式与受影响 crate 的全部目标编译、Clippy：工作区 rustfmt、entity/item/entity-mesh/render/xtask 全目标 Clippy，以及 render 的 gpu,diagnostics 配置均通过，警告视为错误；fixture-audit 由 xtask 依赖启用。

## 已有任务

- [x] 按用途修订 docs/ 全部 70 篇中英文文章：统一结构、术语和历史实验表述，修正已核实的资源路径与预算说明，保留接口、测量数据及限制条件。
- [x] 将 PR #50 的三版本筛选、选择性整合与 GPU 复核移至[开发评估记录](pr50-integration-review-notes.md)，公开技术文档不再收录该工作过程。
- [x] 整理 [2026-12-28 渲染优化技术记录](../docs/zh/performance-2026-12-28.md)及英文版：记录 B0/V1 与 R1–R9，区分基线、采用与撤回方案、历史与同期对照，并列出验证证据和复现限制。
- [x] PR #50：排查 CPU 整合后 GPU 帧时增幅；确认端到端计时、短预热与功耗/共享负载干扰，20 次小场景控制未建立稳定 10.5% 回退，完整证据保留于 out/pr50-gpu-diagnose-20261228-213906/。
- [x] PR #50：提取引用 palette 与 CPU 跨批深度优化，保留本地 GPU、协议 v5、缓存默认值、PNG 和逻辑像素统计；完成定向回归及整合前后配对实测。
- [x] PR #50：完成远程 main、PR 与本地快照的同机性能对照，核对 PNG 差异、热缓存和 GPU 缺页。
- [x] 排查硬件型号、固定设备和参考机参数。未发现其他按具体 CPU/GPU 型号选路的分支。默认 `auto` 仍用 12 线程参考机的系数；Linux 显存估算取各卡最大值，VAAPI 固定用 `/dev/dri/renderD128`。见[后端选择](../docs/zh/backend-selection.md)和[部署](../docs/zh/deployment.md)。
- [x] 重写中英文技术文档，分开现行实现、测量方法与历史实验。补充[服务延迟](../docs/zh/performance-preview.md)和[交互帧耗时](../docs/zh/performance-interactive.md)的测法，注明显存与分页阈值的来源。
- [x] 取消 `--auto-policy cost` 的 CPU 型号判断。将贡献者的薄板耗时估算单列为 `dda.reference`，不参与本机后端建议。见[选择策略记录](scene-aware-render-selection-results.md)。
- [x] 恢复中英文 README 的项目介绍，区分发布包协议 v4 与源码协议 v5，修正 CPU 并行度、显存探测和流式渲染说明。
- [x] 精简中英文入门和命令说明，补充多视角文件名、采样上限和容器路径示例。
- [x] 更新中英文文档入口和安装示例，区分发布包与源码版，按使用场景整理中文命令和排错说明。
- [x] PR 48 review: overwritten signs geometry, framing and budgets
- [x] PR 48 review: custom trader llama without added decor
- [x] PR 48 review: custom bee/armadillo rotations
- [x] PR 48 review: DDA dragon eyes per-sample order
- [x] PR 48 review: empty moving piston audit
- [x] PR 48 review: exact missing font sign paths
- [x] PR 48 review: occluded portals backend selection

# Outstanding Tasks

**Status:** Active

- [x] PR 48 review: overlap final cell owner
- [x] PR 48 review: moving piston DDA supplement/replace
- [x] PR 48 review: custom furnace minecart preload
- [x] PR 48 review: custom catalog pig/arrow
- [x] PR 48 review: audit consumed/unchecked keys match before redaction
- [x] Remove the rejected selector specification and its review task.
- [x] Validate existing auto on six scene types and twelve configurations,
      with 192 successful renders. Reproduce GPU misselection in all three
      two-thread configurations. Record timings, image differences and bounded
      rule recommendations in [the results](existing-auto-validation-results.md).

- [x] Replay `000001` with `--backend auto --auto-policy cost` using the
      same textured release settings. The policy skipped DDA estimates
      (`uncalibrated-assets`) and ran streamed CPU in 17.48 s. The PNG
      matched the explicit CPU output byte for byte.

- [x] Measure `000001` at 9565785 with 26.2 textures, 1024², SS2 and 12 threads.
      Single release run per backend, DDA 455.20 s / 600.12 MiB versus CPU
      exact streaming 19.08 s / 589.86 MiB. 2,889 pixels differ in RGB
      (maximum channel delta 70), with identical alpha and coverage.

- [x] Preserve exact sample coverage of reversible transparent quads in table,
      tiled spill and banded CPU rendering. Check compact storage, translated
      scenes and the fast path.

Only unfinished work is listed here. Completed task details live in
`CHANGELOG.md` and git history.

## GOAL：加快 4K 图片导出和大场景 3D 交互

- [ ] 在保持画质、精确深度、透明混合顺序和现有内存预算的前提下，缩短
      `000001` 的 4K CPU 导出时间并减少偶发长等待，同时降低 720p 分页
      3D 旋转时每帧上传的几何字节数和完整帧 P50、P95 耗时。

两条路径独立验证，先在同一台机器上用当前 release 版本重建基线。

| 路径 | 优先验证 | 验收指标 |
| --- | --- | --- |
| `cpu-image` | 4096×4096、SS1、12 线程、26.2 纹理、显式 CPU 流式渲染。拆分透明桶预读、释放与临时文件清理耗时，统计深度和透明度各自拒绝的样本，再评估保守遮挡剔除。 | 端到端中位耗时下降，透明合成长等待的频率和时长下降。PNG 字节和渲染统计与基线一致。 |
| `gpu-residency` | 用 `residency_profile` 在 1280×720、SS1 下回放固定相机轨迹。按紧凑记录、完整记录和缓存晋升拆分上传量，测量跨帧重复上传，再评估无损压缩与页面复用。 | 每帧上传量中位数和完整帧 P50、P95 均下降，计入解包与 GPU 等待。全程零缺页，多视角图像与各自基线一致，全驻留对照 `vss` 无可测退化。 |

冷启动单图的 [Auto 提前选择 CPU](existing-auto-validation-results.md) 单独对照。
交互式 LOD 涉及画质取舍，留待单独评审。

同配置交替重复测量，每次只改一个变量。报告样本数、波动范围、峰值内存与显存，
记录保留和撤回的实验。仅保留端到端收益超过波动、通过回归测试和人工视觉验收的改动。
参考 [CPU 历史实验](../docs/zh/performance.md) 和 [分页完整帧基准](../docs/residency-framerate-results.md)。

### [详细计划与验证命令](../performence-optimazition.md)

- [x] B0 冻结 CPU、Auto、GPU 基线，通过检查点 B。
      本地证据：`out/perf-b0-d152bb4-20261227-222132/ledger.md`。
- [ ] C1–C2 定位透明合成耗时，验证有界改动并记录检查点 C 的结论。
      C1 已保留详细计时；最终四个 4K 样本均未达到 8 秒慢样本阈值。
      临时清理 0.224–0.249 秒，未支持 C2 改写；长等待验收仍未完成。
      证据：`out/perf-c1-20261227-231259/ledger.md`。
- [x] C3–C4 统计拒绝原因，在有收益空间时验证保守深度剔除，通过检查点 D。
      2,484,112,230 次测试已精确对账。8×8 乐观上限仅 5,786 /
      1,403,170,917 次普通不透明采样，故不实施真实剔除并撤回探针。
      证据：`out/perf-c3-20261228-000925/ledger.md`、
      `out/perf-c4-20261228-003621/ledger.md`。
- [x] A1–A2 分别评估适配器探测与页采样，检查点 A 核对原有预检行为。
      A1 保留：原始五对中位改善 14.958%，同代码强制探测对照为
      13.550%，均 5/5 同向。A2 保留 32 页预检，页限额与错误时序不能省略。
      证据：`out/perf-a1-20261228-001617/ledger.md`、`a2-ledger.md`。
- [x] G1–G2 核对逐帧传输并筛选可逆布局，完成检查点 G。
      逐帧分类与旧统计完全对账，`vss` 全驻留零上传。80B 共享偏移虽可
      逐位还原，但解包仅 6.66 GiB/s；其他布局覆盖不足，未进入 G3。
      证据：`out/perf-g1-20261227-233535/ledger.md`、
      `out/perf-g2-20261227-234512/ledger.md`。
- [ ] G3–G4 独立验证传输格式和页面复用，检查点 H 复核完整帧与画面。
      G3 因 G2 无净收益候选而未实施。G4 重载次数与字节均增加、帧耗变差，
      已撤回；GPU 上传与完整帧验收目标仍未完成。
      证据：`out/perf-g4-20261227-235916/ledger.md`。
- [ ] V1 联合复测、回归检查、人工视觉验收并记录保留和撤回的实验。
      联合复测（各三对）、四个真实视角逐字节比较与本地检查、全量构建、
      全目标 Clippy、带 `gpu,diagnostics` 的 213 个测试套件
      （1879 通过 / 0 失败 / 27 忽略）均已完成；`cost_attribution_baseline`
      在未改动的基线提交上以相同数值失败，属预存问题。`fmt`/`xtask check`
      仅因 `gpu/mod.rs` 预存空行失败。证据：`out/perf-v1-20261228-004642/ledger.md`。
      CPU 4K、长等待和 GPU 指标均未达标，联合 GOAL 保持未完成。

### 共享光栅与分页渲染复测

- [x] 冻结上次 V1 的两个 release 程序；使用同一份纹理和输入做配对比较。
- [x] CPU：保留半像素中心与闭边判定，收紧可靠的扫描范围，短跨距直接判边。未保留收益不稳定的整行深度预判。
- [x] 3D：复用当帧的深度分块，按实际几何子包围盒保守判断是否必须上传。保留透明绘制顺序、预算和已有缺页语义。
- [x] 回归：用逐像素闭边判定检查不同绕序、裁剪、窄三角形与近共线边；覆盖深度行填充、尾块、斜视遮挡和镂空。
- [x] 本地证据 `out/perf-raster-20261228-015417/`：32 对小场景 PNG 和 3 份真实场景 PNG 与各自参考逐字节一致。相关测试通过 355 项，仓库原有 10 项忽略；改动文件 rustfmt 和渲染库（含 GPU、测试）Clippy 通过。
- 5 轮交错配对中位数：混合材质 1152² CPU 导出，2 线程 843.87 → 756.53 ms，12 线程 450.11 → 438.99 ms。分页 3D 独立配对（`paired-gpu.txt`）：帧 P50 25.99 → 21.71 ms，P95 27.15 → 23.98 ms，上传 P50 69,476,144 → 61,283,972 B，缺页为零。
- 真实 `000001`：V1 三轮中位数与本次单轮对比，4096² CPU 23.57 → 20.08 s，统计 JSON 不变。720p 60 帧分页上传 P50 1,016,262,196 → 921,499,564 B，缺页为零。帧 P50 本次 195.90 ms，历史 V1 为 257.05 ms，另两次 B0 带截图参考为 211.65 和 219.79 ms。`vss` 全驻留仍零上传、零缺页；显存峰值 1254.81 MiB，高于 V1 B 的 998.76 MiB，历史 V1 A 也出现过同一高值。不据单轮结果外推帧率、显存或尾延迟。

### 共享光栅与分页渲染第二轮

- [x] 以上一次 CPU 和 GPU release 可执行文件为基线，核对二进制、输入和截图。
- [x] CPU 保留向外偏置的行端点估计与平面深度下界，等深样本仍逐点测试。单向扫描使近到远的密集图块慢约 27%，逐边修正使远到近慢约 10%，仅收紧外包框也没有稳定收益，均撤回。
- [x] 3D 仅重算前一批绘制可能改写的深度分块。额外细分包围盒和 4×4 深度块只减少约 0.7% 的上传，未改善完整帧，均撤回。保留 8×8 分块和原有页面选择顺序。
- [x] `out/perf-next-20261228-024246/`：68 对小场景/裁剪样本和 3 对完整场景 PNG 的 SHA-256 均相同；CPU 统计、深度拒绝计数与分页上传对账一致，零缺页。定向测试 384 项通过、11 项原有忽略，另用裁剪样本执行可选剔除诊断；改动文件 rustfmt 和渲染库 Clippy 通过。
- 上一轮 release 对照，5 轮交错配对中位数：混合材质 1152² 双线程 800.88 → 705.05 ms，12 线程 460.25 → 423.51 ms；12 线程默认溢写 608.36 → 620.84 ms，未见收益。720p 分页帧 P50 24.51 → 21.47 ms，P95 26.58 → 24.90 ms，后者仅 3/5 同向。
- `000001` 中心 80³ 裁剪（起点 65,65,65），5 对：1536² 默认溢写 2527 → 2389 ms；720p、64 MiB 请求、24 帧 P50 31.87 → 28.94 ms，P95 35.64 → 31.78 ms，上传 P50 均为 116,550,056 B。
- 完整 `000001` 两轮各一次：4K 20.08 → 19.56 s，工作集 937 → 939 MiB。60 帧分页 P50 195.90 → 228.89 ms，P95 258.18 → 274.06 ms，显存峰值 1511 → 1464 MiB，上传 P50 仍为 921,499,564 B。全驻留 `vss` 仍零上传。大场景本次帧耗较高，不将配对小样本的改善外推为完整场景提速。

### 第三轮：相对上一轮缩短 30%–40% 端到端耗时

- [x] 冻结上轮 release 和完整场景输出。维持采样、排序、显存预算与精确深度，PNG SHA-256 不变。
- [x] 图片：逐视角预筛模型背面、复用顶点与 AO 模板、投影时分桶。仅在可证遮挡时跳过着色、透明写盘与排序，累计原覆盖数，保留深度相等与临界边回退。
- [x] 3D：从原传输窗口内划出共享属性表，顶点着色器直接读取，维持分页选取与次序。表满、属性不适配或窗口过小时保留完整记录。
- [x] `out/perf-arch-20261228-033848/`：36 对小场景与裁剪 PNG、3 对完整 PNG 均逐字节及 SHA-256 一致。CPU 统计 JSON 与分层拒绝计数相同，6 帧上传诊断逐项对账。定向测试 587 通过、11 项原有忽略，改动文件 rustfmt 和 mesh、render、CLI 定向 Clippy 通过。
- 上一轮 release 对照，5 轮交错配对中位数：混合材质 1152² 默认溢写 584.49 → 373.52 ms（-36.09%），双线程内存模式 724.86 → 594.03 ms（-18.05%）；真实 80³ 裁剪 1536² 导出 2419.44 → 2054.23 ms（-15.09%）。同一裁剪 720p、64 MiB 请求、24 帧分页 P50 30.284 → 17.816 ms，P95 32.613 → 19.558 ms，上传 P50 116,550,056 → 46,486,016 B。
- 完整 `000001` 每版各一次，4096²、12 线程 CPU 19.563 → 12.107 s（-38.11%），工作集峰值 938.93 → 876.75 MiB，采样测试 2,484,112,230 次、写入 176,119,167 次。720p 60 帧分页 P50 228.888 → 107.670 ms（-52.96%），P95 274.061 → 121.352 ms，上传 P50 921,499,564 → 468,131,272 B；主机几何 8,869,212,584 → 4,660,341,816 B，显存峰值均为 1464 MiB，缺页为零。含初始化的进程耗时 59.956 → 49.890 s（-16.79%）。
- 全驻留 `vss` 120 帧 P50 12.639 → 11.495 ms（-9.05%），P95 16.536 → 14.655 ms，均零上传、零缺页，显存峰值约 999 MiB。完整大场景 CPU 导出与分页帧耗达到目标，不将该幅度外推到启动、全驻留或小场景。

### 第四轮：全驻留 3D 帧耗

- [x] 冻结第三轮 release，沿用 `vss` 720p、120 帧完整轨迹与逐帧 GPU 等待。基线 P50/P95 为 11.495/14.655 ms，目标再减少 30%–40%；维持 4894 页、零缺页、零几何上传和 PNG SHA-256。
- [x] 区分提交、几何传输和完成等待。原有不透明命令包仍逐页切换管线和原点，透明层仍逐帧重建命令。
- [x] 保留页面、面组、三角形和透明累积次序。全驻留时按可见页面集合与朝向复用绘制计划；硬件支持且剩余预算足够时批量间接绘制，共用两三角形的对角顶点。缺页、预算不足或不支持时继续使用原有绘制路径。
- [x] 单独试验合并两层提交、纹理取样去模、字典分量标量读取和角点位查表。完整帧改善不稳定或变慢，均撤回。
- [x] 转向、轴向、两倍缩放、背景切换、缓存替换、透明层与预算不足回归通过。`out/perf-resident-20261228-121211/`：26 对 PNG（15 种不同输出）逐字节及 SHA-256 一致。36 帧多角度全驻留诊断零几何上传；6 帧低预算分页诊断逐项相同，均零缺页。GPU 定向测试 230 通过、10 项原有忽略，改动文件 rustfmt 与渲染库（含 GPU、测试）Clippy 通过。
- `vss` 1280×720，120 帧逐帧等待 GPU，第三轮与本次各一次：P50 11.495 → 4.025 ms（-64.98%），P95 14.655 → 5.366 ms（-63.38%）。末帧 1,747,028 个四边形，4894/4894 页，PNG SHA-256 `b0c56b76eddab49d0d8ed9b3856dfe22456c46bd1dde566a2898c79a9ffbcdd9`。含初始化和截图 7.458 → 6.206 s，工作集峰值 597.02 → 599.30 MiB。显存计数器 998.76 → 100.31 MiB，后者低于缓冲区分配规模，不据此判断显存收益。
- 24 帧交错独立进程：`vss` 5 对，P50 中位数 12.140 → 3.904 ms（范围 12.035–12.634 / 3.847–3.922），P95 14.699 → 4.734 ms，5 对均改善。两倍缩放 3 对，P50 16.536 → 7.900 ms，P95 21.031 → 9.219 ms。
- `000001` 80³ 中心裁剪各 3 对：125 页全驻留 P50 8.436 → 6.035 ms（-28.46%），P95 9.290 → 6.634 ms（-28.59%），未达 30%。64 MiB 分页 P50 17.734 → 17.722 ms，P95 19.674 → 20.583 ms（+4.62%），上传 P50 均为 46,486,016 B。不把全驻留收益外推到分页场景。

### 第五轮：完整 `000001` 加载与交互

- [x] 冻结第四轮程序。沿用完整 211³、2,744 页、相同材质与预算、720p、60 帧逐帧等待的口径，并对照历史完整 PNG。历史帧耗 P50/P95 107.670/121.352 ms，其中不透明补绘 P50 85.779 ms。
- [x] 112³ 缩比第 4 帧流式上传 100,641,192 B，上一帧已有相同范围；主缓存调页与当帧实际显示分开处理，不能重排等深或透明片元。
- [x] 仅用主缓存剩余额度保存上一帧使用的面组，按本帧判定的顺序绘制。共用对角顶点，并在支持的设备上合并同页相邻绘制。扩容前优先释放这部分空间，无法分配时保留逐批上传。
- [x] 全量加载并行构建与编码，按页号串行分配字典 ID。112³ 小样本的准备时间从约 4.6 s 降到 1.5–1.8 s；仅并行网格构建约 3.2 s。短时间片保持串行，后台队列的已编码数据仍遵守原上限。
- [x] 用命中与未命中的总需求给扩容后的缓存定容，避免从 78.6 MB 错缩至 4.3 MB。跨两帧保留面组虽减少镜头折返时的传输，完整帧改善不稳定，已撤回。
- [x] `out/perf-full-20261228-133722/`：上轮冻结版与新版各跑一次未裁剪 `000001`，1280×720、60 帧，每帧等 GPU 完成。全量几何准备 39.513 → 24.734 s（-37.40%），含初始化和截图 57.179 → 39.336 s（-31.21%），帧耗 P50 132.219 → 84.320 ms（-36.23%），P95 158.559 → 167.124 ms（+5.40%，慢帧退步）。上轮本次实测慢于第三轮历史记录，不把跨轮差值算进收益。
- 每帧几何上传 P50 468,131,272 → 64,153,980 B（-86.30%），P95 513,117,788 → 322,804,056 B。RAM 几何均 4,660,341,816 B，有效显存预算 1,446,627,453 B；末帧均为 225/2,744 页常驻、17,823,469 四边形，完整轨迹零缺页。进程工作集峰值 5629.61 → 5802.98 MiB，显存采样均约 1336 MiB，最后一轮轮询均未命中，不据此判断显存峰值变化。
- 112³、144 MiB 请求、24 帧交错 5 对，P50 中位数 28.484 → 17.700 ms（范围 27.586–30.560 / 16.998–17.988），P95 32.297 → 20.425 ms，均 5/5 同向。112³、256 MiB 换页 P50 -29.88%，80³、64 MiB 分页 P50 -16.64%，各 3 对。80³ 全驻留 24 帧 P50 6.044 → 6.396 ms；延长至 120 帧 3 对 P50 6.129 → 6.232 ms，P95 6.907 → 7.108 ms，无稳态收益。`vss` 4,894 页仍零上传。
- 32 对 PNG（18 种输出）逐字节和 SHA-256 一致，包括缩放、不同俯仰、透明、换页和无整页驻留；完整末帧与历史记录同为 `1b04b116a9666eecd0eafbba0f133a8d0f3880192d93270be56810b3cd20085d`。逐帧传输分类对账、GPU 定向测试 233 项、渲染库 GPU Clippy（含测试）及改动文件 rustfmt 通过，10 项原有忽略。

### 第六轮：完整 `000001` 慢帧

- [x] 冻结第五轮 release，沿用未裁剪、逐帧 GPU 等待和 60 帧轨迹。历史 P95 167.124 ms，按耗时减少 30%–40% 对应 100.274–116.987 ms；用同机复测对照，不能删掉折返帧或变更画质。
- [x] 179³ 同样保留 3 格尾页，91° → 45° 的补绘上传 135.40 MB、主缓存上传 47.25 MB；第二次折返为 137.74 / 42.48 MB。小幅旋转时约 2–8 MB 补绘。热帧的主要成本是深度等待读回，折返帧还有明显的传输与排队成本。
- [x] 保留原着色器，在既有流式窗口里为满表后的页面分配第二个 16 位字典区。按原次序绑定相邻同区绘制；完全编码且全部可索引时，按 24 B 布局分配后备显存，保留 92 B 逻辑计费与换页次序。跨区小场景 65,536 → 117,973 行，RAM 839,717,812 → 547,995,092 B，PNG 一致。
- [x] RAM 补绘时驻留部分也使用当帧的索引多绘制。按实际物理峰值决定扩容是否要清空面组，空间不足才回收闲置范围；深度读回完成后不再重复等待已完成的上传。163³ 第一次折返上传 110.03 → 64.18 MB，下一帧 41.96 → 4.76 MB，主缓存调页不变。尝试在顶点内编码表号、合并相邻上传，均未见稳定的额外收益，已撤回。
- [x] `out/perf-tail-20261228-141714/`：上轮冻结版与新版各跑一次未裁剪 `000001`，帧耗 P95 186.186 → 125.233 ms（-32.74%），P50 89.869 → 78.732 ms（-12.39%）。同期对照达标；与上轮历史 167.124 ms 相比下降 25.07%，距其 30% 目标还差 8.246 ms。共享 GPU 负载波动，不能保证所有轨迹都有同样降幅。
- 上传 P95 322,804,056 → 180,529,720 B，RAM 几何 4,660,341,816 → 3,592,171,568 B，进程工作集峰值 5681.58 → 4420.37 MiB。显存采样最高 1,508,184,064 → 1,450,901,504 B，两版退出时最后轮询均未命中，不当作精确峰值。准备 24.750 → 26.295 s（+6.24%），进程 40.331 → 38.356 s。预算均为 1,446,627,453 B，225/2,744 页常驻，末帧 17,823,469 四边形，完整轨迹零缺页。
- 缩比每组交错 3 对。147³（640 MiB）P95 中位数 57.857 → 41.243 ms，3/3 改善；163³（800 MiB）71.787 → 65.797 ms，2/3 改善；80³ 全驻留 7.799 → 8.061 ms，未改善。`vss` 4,894 页 36 帧多角度仍零上传。
- 28 对 PNG（22 种输出）逐字节及 SHA-256 相同，完整末帧仍为 `1b04b116a9666eecd0eafbba0f133a8d0f3880192d93270be56810b3cd20085d`。GPU 单元 158、集成 78 项通过，10 项原有忽略。改动文件 rustfmt、渲染库 GPU Clippy（含测试，拒绝警告）和 release 分析程序构建通过。

### 第七轮：完整 `000001` P95 低于 80 ms

- [x] 冻结第六轮 release：未裁剪 211³、2,744 页、固定 60 帧轨迹、720p SS1、每帧等 GPU。历史 P95 125.233 ms，其中不透明补绘 P95 97.289 ms。保持预算、原始贴图、透明顺序与历史 PNG。
- [x] 147³ 的可见性采样中一帧的 99,568 个采样四边形只有 58,873 个所在单元通过遮挡测试；此抽样只定位成本，不能作跳过几何的依据。179³ 折返时补绘 76.64 MB，整页调入 47.25 MB。
- [x] 保留按需补齐朝向、已在显存的范围直接复制、共用传输窗口的深度归约与相邻批次绘制。163³ 扩容不再连续重传两帧（各约 195 MB）。撤回二次递归、细粒度记录包围盒和单独裁剪玻璃；最后一项会改变提交计数。
- [x] 奇数宽高、边缘深度、缓存转驻留后翻面、多次复用均通过。GPU 单元 159 项、集成 78 项通过，原有忽略 10 项。改动文件 rustfmt 和渲染库 GPU Clippy（含测试，拒绝警告）通过。
- [x] 36 对额外截图（21 种不同图像）逐字节一致。未裁剪 `000001` 的 60 帧验收相对上轮历史记录：P95 125.233 → 69.016 ms（-44.89%），P50 78.732 → 58.639 ms，上传 P95 180,529,720 → 21,927,640 B。末帧 225 页驻留、0 缺页、17,823,469 个四边形，PNG 与历史文件逐字节相同，SHA-256 `1b04b116a9666eecd0eafbba0f133a8d0f3880192d93270be56810b3cd20085d`。
- [x] 记录代价：完整场景进程峰值工作集增加 4.88%，80³ 全显存驻留对照的三轮 P95 中位数从 7.723 增至 8.750 ms。口径与对照见 [渲染性能实测](../docs/residency-framerate-results.md)。

### 第八轮：完整 `000001` P95 目标 20 ms

- [x] 冻结上轮 release、输入、原贴图和末帧 PNG；沿用未裁剪 211³、720p SS1、原 60 帧轨迹、两次折返、等 GPU 完成。历史 P95 69.016 ms，不能靠降低细节、提前返回或跳过折返来提速。
- [x] 179³ 缩比第 7 帧不透明补绘约 709 万个四边形，深度回读含 GPU 等待 17.37 ms。147³ 分段计时中补绘的 GPU 绘制时间中位数为 9.099 ms；单独减少回读不足以达到目标。
- [x] 密集总览使用实际光栅化的不透明遮挡面，先按页再按四边形过滤，保持同深度提交和透明顺序；批量读取深度，转向时仅用空闲空间预取。
- [x] `out/perf-20-20261228-162424/`：32 对回归图和原场景末帧逐字节与 SHA-256 一致，23 种不同输出。覆盖边缘遮挡、透明、轴向、转向、多字典和预算不足。GPU 定向测试 241 项通过，10 项原有忽略；改动文件 rustfmt、渲染库 Clippy 和 WGSL 验证通过。
- 未裁剪 `000001`，720p SS1、60 帧逐帧等待 GPU，对比上轮历史结果：P50 58.639 → 17.870 ms（-69.53%），P95 69.016 → 55.526 ms（-19.55%），**未达到 20 ms**。2744 页全量准备，225 页 GPU 驻留，零缺页。末帧 PNG `1b04b116a9666eecd0eafbba0f133a8d0f3880192d93270be56810b3cd20085d`。
- 慢帧仍需降低传输量：不透明补绘 P95 54.445 → 33.142 ms，但几何上传 P95 21,927,640 → 49,025,680 B，缓存上传 P95 3.749 → 22.798 ms。各阶段分位数不可相加。

### 第九轮：全量几何的显存布局

- [x] 冻结上轮 release、输入与末帧到 `out/vram-20261228-184050/` 的基线清单；历史 P95 55.526 ms。179³ 的 89° → 91° 切换帧曾上传 94,339,680 B。
- [x] 设计：批量准备完成时试装不可变双字记录与共享属性表。逻辑页仍按原容量、分组和深度顺序提交，不重复分配增长的物理页；超限回到原路径。
- [x] 全量记录按 8 B/四边形常驻，按原序展开可见记录。179³ / 1024 MiB 不带跟踪的 60 帧 P95 13.887 ms；独立跟踪 60 帧几何上传均为 0 B，含两次 89° → 91° → 45°。
- [x] 26 组末帧逐字节和 SHA-256 匹配，包括透明、双表、4 MiB 暂存和 179³ / 640 MiB 不足以常驻的回退。定向 rustfmt、Clippy 通过；GPU 单测 166 通过、10 忽略，六组集成测试 78 通过。
- [x] 首个候选在完整场景回退：P95 28.004 ms，末帧匹配，但几何上传 P95 仍为 49,025,680 B。112³ 合成模型压力样本在 121,301 和 126,650 行坐标表时复现，容量充足却因连续探测耗尽而放弃整表。
- [x] 精确溢出表接住两组样本的 29 / 67 个冲突，几何上传 P95 从 7,074,536 / 7,076,264 B 降到 0；坐标表真正耗尽或预算不足时仍回退。最终版定向 rustfmt、Clippy 通过；GPU 单测 167 通过、10 忽略，六组集成测试 78 通过，另 20 组 PNG 逐字节及 SHA-256 匹配。
- [x] 完整 `000001` 原轨迹 60 帧、原显存预算、逐帧等待 GPU：P50 17.870 → 15.420 ms，P95 55.526 → 18.533 ms（降低 66.62%），几何上传 P95 49,025,680 → 0 B，缺页 0。准备时间 26.924 → 37.049 s。
- [x] `out/vram-20261228-184050/full/gpuDenseShot-C-0.png` 与上轮末帧逐字节一致，SHA-256 `1b04b116a9666eecd0eafbba0f133a8d0f3880192d93270be56810b3cd20085d`；不是逐帧哈希。

### 000001 本地实时预览

- [x] 本地 `out/blockscope-view.exe` 默认打开 `000001`，也可传入 `.litematic` 和客户端 JAR。独立查看器使用 `PageResidencySession` 和 `GpuPresenter`，不向工作区引入 GUI 依赖。
- [x] 独立查看器 release 构建、格式、Clippy 和相机测试通过。原生窗口实测拖动、滚轮、暂停、复位和退出。完整几何准备 2,744 页后实际显示 1280×720，首帧缺页 0，几何上传 0 B。

## Mintlify documentation i18n

- [x] Inventory the existing English and Simplified Chinese documentation.
- [x] Complete technical-page translations and localized navigation.
- [x] Keep landing pages and user-guide links in the selected language.
- [x] Validate Mintlify pages, internal links, and browser language switching.

## Open pull request review (2026-12-12)

- [x] Identify open non-Dependabot PRs and their shared renderer base.
- [x] Review shared code and the independent changes in #40 through #43.
- [x] Reproduce the shared DDA coverage and index accounting errors, and the
      #41/#42 synthetic entity comparison failure in isolated snapshots.
- [x] Verify targeted suites and mutation checks on all four heads. Request
      changes before merging any branch that includes the shared DDA code.
- [x] Submit and verify change requests for
      [#40](https://github.com/Linvin-1233/Blockscope/pull/40#pullrequestreview-6312834536),
      [#41](https://github.com/Linvin-1233/Blockscope/pull/41#pullrequestreview-6312837301),
      [#42](https://github.com/Linvin-1233/Blockscope/pull/42#pullrequestreview-6312839952)
      and [#43](https://github.com/Linvin-1233/Blockscope/pull/43#pullrequestreview-6312842407).

Review follow-up

- [x] Merge #45 into main on 2026-12-13 with merge commit 79079ced.
      GitHub automatically marks #40 through #44 merged and closed because
      their commits are included. Post and verify a coverage explanation on
      each of those five PRs. Verify all six PRs are closed and merged.

- [x] Recheck all six open non-Dependabot PRs on 2026-12-13 against direct
      GitHub Git refs and API metadata. Their heads are unchanged from the
      previous review and all six CI runs pass. #43 remains at 8428988.

- [x] Review integrated PR #45 at 1ccea5e, its supplemental culling and merge integration.
      No blocking findings. Workspace tests pass (1,094 passed, 16 ignored),
      GPU/Wasm Clippy and formatting pass. All 16 synthetic comparisons match.
      Inverting supplemental culling fails its regression test, and restoring
      the source passes. This head includes the reviewed heads of #40 through #44.

- [x] Re-review #44 at 1e5fd21, including the near-parallel and CPU depth changes.
      Relevant suites pass (488 tests), GPU and Wasm Clippy pass, and all 440
      expanded coverage cases pass. Disabling the new fix reproduces the
      32-pixel failure. Twelve supported diagnostic comparisons have no pixel
      differences. The revised golden changes 76 RGB pixels with unchanged alpha.

- [x] Re-review updated #40 through #43 and the extracted shared renderer #44.
      Relevant render/CLI/mesh tests pass on all five commits after clearing
      shared build artifacts between snapshots. Sixteen synthetic comparisons
      pass on #42. The expanded near-parallel coverage probe still fails.

- [x] Preserve grazing rays in `Ray::interval`. At 65 × 65, 1× sampling and
      default angles, one stone cube loses 28 opaque pixels.
- [x] Keep the overhang span buffer charged until it is dropped.
- [x] For #41 and #42, align `dda_compare`, CLI help and documentation with
      entity support and report whether supplemental quads were generated.
- [x] Preserve near-parallel boundary rays in #44 at 1e5fd21 and #40 through #42.
      A stone cuboid at the origin with size [3, 2, 1], 65 x 64 output,
      supersample 1, padding 16, yaw 90 and elevation 0 loses 32 opaque pixels.
      At (40, 16), CPU and the independent reference give [70, 70, 70, 255],
      while DDA gives [0, 0, 0, 0]. See target/review-followup/axis.log.
- [ ] Synchronize #43 (still at 8428988) with the latest shared renderer fixes.
      All five latest CI runs now pass. A simulated merge of #44 at 1e5fd21
      with #43 conflicts in crates/entity-mesh/src/sign.rs and sign/tests.rs.
- [x] Publish the remaining near-parallel coverage finding and regression test
      on [#44](https://github.com/Linvin-1233/Blockscope/pull/44#issuecomment-7653250174)
      and link it from follow-up comments on #40 through #43.

## Litematica parser SIMD investigation

Spec: `tasks/parser-simd-spec.md`
Plan: `tasks/parser-simd-plan.md`

Completed 2026-12-08. No explicit SIMD remains: both AVX2 candidates were
rejected by the full-parser criterion. The measured scalar NBT bulk conversion
was kept. See `docs/performance.md` for the measurement ledger.

- [x] Record unchanged-code full `parse_bytes + into_scene` baseline.
- [x] Evaluate NBT IntArray/LongArray AVX2 conversion independently; reject
      explicit SIMD after a stable full-parser slowdown. Keep the measured
      scalar fixed-size-chunk bulk conversion instead.
- [x] Evaluate packed-index SIMD validation independently; revert the kernel
      and added query API because full-parser improvement did not exceed noise.
      Preserve original scalar validation and first-error diagnostics.
- [x] Verify focused/workspace tests, strict Clippy, formatting, and AArch64
      compilation; record kept and rejected measurements in `docs/performance.md`.

## Entity rendering

Completion scope: entities **and** block entities, confirmed 2026-12-26.
The capability map, entity-family specs and three completion specifications
below are approved. Existing completion and visual gates are unchanged.

- [x] Inspect the existing entity implementation, approved scope and local assets.
- [x] Draft [block-entity geometry](block-entity-models-spec.md),
      [block-entity details](block-entity-details-spec.md) and
      [final integration](entity-integration-spec.md) specifications.
- [x] Review and approve the three completion specifications, including draw
      ownership, offline profile handling, independent rendering switches,
      the versioned render report and serve protocol 5.
- [ ] Implement and verify the full scope against the approved specifications;
      keep missing version evidence and human visual approval explicit.

- [x] Overnight completion (2026-12-07/08): saved variant/equipment/pose slices,
      automatic JAR discovery/model-configuration CI and fresh review images.
      Parallel ownership and verification: `tasks/entity-completion-plan.md`,
      overnight completion slice. Existing edits preserved; no `reviewed` flag set.
      - [x] Shared contract: `animal_state`, `monster_state` and `humanoid_state`
            implement one `apply(entity, data_version, family, variant, pose)` hook
            and report `consumed_paths`; `ResolvedEntity.code_paths` feeds
            `entity-fixture-audit`, so consumed keys are no longer reported as
            unhandled (corpus: 64 -> 58 reported keys).
      - [x] Animals: wolf angry coat, collar tints with the vanilla diffuse
            palette and red default, fox sleeping coat and `Crouching` pose,
            sheep `ColorLerper` wool tint plus the 26.2 wool undercoat layer,
            trader-llama carpet. Version-gated at 4671/4786.
      - [x] Monsters/misc: snow-golem pumpkin default state
            (`carved_pumpkin[facing=north]`, previously a missing block model),
            wither `Invul` scale and invulnerable texture, iron-golem crackiness
            from saved `Health`, ravager `AttackTick`/`StunTick`/`RoarTick`.
      - [x] Humanoids: armor-stand `Invisible`, bogged `sheared`, evoker and
            illusioner `SpellTicks` casting pose, idle spellcasters and
            vindicators staying crossed, piglin admiring-item and charged
            crossbow poses, mannequin hidden layers and arm poses, `FallFlying`
            head pin.
      - [x] Item frames: `Invisible` drops the frame body and moves the item to
            the vanilla `z = 0.5` offset.
      - [x] Automation: `cargo xtask entity-sync` verified end to end on the
            local 26.2 jar (157 registry IDs, 0 new, 358 layers, 355 models,
            3 unsupported and 147 unresolved reported explicitly); per-axis cube
            deformation no longer drops the 16 baby-armor layers; the gate
            requires `report.json` and fails on any `reviewed` flag that is not
            false; scheduled/manual workflow validated by parsing.
      - [x] Gallery: `--witnesses` supplies saved NBT for variants whose
            predicate cannot be synthesised (bee `angry*`, tropical-fish
            `kob_packed`), so the review report has no fail-closed samples.
      - [x] Review evidence: `renders/entity-gallery-2026-12-08/` and
            `renders/entity-review-2026-12-08/`, both pending human review.
      - [x] Implementation follow-through: species/age equipment layers, horse
            and wolf armor, baby-cat collar, armadillo shell, mooshroom blocks,
            fox/dolphin held items, Enderman carried blocks, legacy goat horns,
            neutral humanoid hands, mannequin profile/pose/scale and armor-stand
            X/Z signs now have targeted regressions. Global saved invisibility
            preserves tested armor/hand layers. These are implementation/test
            results, not human visual approval or proof for every version.
      - [ ] Remaining state/version evidence: historical baby cat/wolf sitting
            and armadillo animation, 1.21.10 animal model/atlas boundaries,
            projectile geometry/pose and other unevidenced overlay branches
            still require renderer-specific verification. Four-local-version
            tipped-atlas selection is covered by the later supplement. Ordinary invisible
            mooshroom/snow-golem block layers are covered by the later supplement;
            the actual glowing outline pass remains unsupported.
- [x] Block entities: typed static geometry, visible saved details, offline
      profiles, materials and shared CLI/service/Worker integration implemented
      and covered by targeted tests. Existing renderer inventory and approved
      contracts remain in `tasks/block-entity-inventory.md`,
      `tasks/block-entity-models-spec.md` and `tasks/block-entity-details-spec.md`.
- [ ] Static projected end-portal/end-gateway surfaces are implemented on
      CPU/DDA and natively on GPU builds (pixel-identical output not
      guaranteed); builds without GPU still fall back to CPU. Gateway
      beams remain unsupported, and missing-context diagnostics are not
      successful rendering.

### Entity handoff — 2026-12-27

- [x] Render saved Ender Dragon death ticks on the CPU rasterizer and DDA:
      1.20–1.21.11 explosion threshold and equal-depth body decal;
      26.1–26.3 independently sampled dissolve mask. Use unlit additive eyes
      through 1.21.1 and unlit translucent eyes from 1.21.2. GPU requests
      containing these passes use the complete CPU path. Local visual
      evidence is in `.agent/evidence/dragon-fragments/`; original-client visual
      approval is pending.
- [x] Match the dragon's backface lighting on both CPU paths: flip the
      normal for living cutouts from 1.21.9 and dissolving cutouts in 26.x.
      Earlier cutouts and death decals retain the original normal. Upper and
      lower views and controls are in `.agent/evidence/dragon-backfaces/`.
- [x] Rotate thrown items and fireworks around the entity origin (`1fb28c6`).
      Checked 24 client JARs and five CLI views of 318 synthetic saves,
      including saved rotations and angled rockets. Sampled DDA, serve,
      translucent tint, fixed OBJ/PLY and unaffected controls; local evidence
      in `.agent/evidence/thrown-items/`. Original-client visual approval is pending.
- [x] Restore and verify all 24 official clients locally: SHA-1, size and
      DataVersion checked against the official manifest; inventory in
      `renders/handoff/client-inventory.json` (identity evidence only, not
      geometry/visual acceptance). With matching libraries, LegacyLayerDump
      reads 204/415/431 raw layers for 1.20.1/1.21.10/1.21.11; 26.2
      entity-sync validates 357 models. Historical versions still require
      matching dependencies to reproduce; that requirement is resolved
      locally, and earlier missing-evidence records below are retained as
      history. Preserve synthetic evidence separately from private fixtures
      and original-client visual approval. Round-2 layer inventory totals
      7,448 readable raw layers across all 24 versions
      (`renders/handoff/layer-inventory-round2.json`; readability only, no
      renderer or visual acceptance).
- [x] Fix the six 1.21.10 missing-texture cases (pig saddle adult/baby,
      three armadillo states and the spawned-pig witness) and the
      1.21.10/1.21.11 saved armadillo static poses. Restore historical
      cold-pig fur on 1.21.10/1.21.11, inflating only its saddle body by
      0.001 model unit so the saddle stays visible over the coplanar fur.
- [x] Implement static sitting poses for 1.20.1/1.21.10/1.21.11 kittens
      and wolf pups.
- [x] Fix ordinary and spectral arrow UVs and saved shake, with CLI
      galleries in `renders/arrow-fix-<version>/` (1.20.1, 1.21.10,
      1.21.11, 26.2). The earlier handoff gallery batch (34 cases / 170
      images, including falling_block and ominous_item_spawner samples and
      excluding the separate synthetic report) remains unapproved.
- [x] Fix 1.20.1 pillager arrow/firework crossbow model selection; evidence
      is eight synthetic cases in `renders/handoff/pillager-1.20.1-fixed/`,
      not private captured images.
- [x] Use same-version official registries for 1.20.1 and 26.2 from
      `fixtures/private/registry/<version>/` via `--assets <directory>`.
      26.2 vault displays and dropped items in both versions now have
      seeded offsets. `67c42f0` and `ba4f344` have since fixed the
      registry/cache binding and world-space cluster coordinates; this
      does not make the wider item-stack work or acceptance complete.
- [x] The 96-region, 8-kind, 196147-entity mixed dropped-item stress test
      has a synthetic baseline.
- [x] Project static end-portal/end-gateway surfaces on CPU and DDA;
      GPU builds now render them natively (see second round below), and
      builds without GPU still fall back to CPU.
- [x] Keep the synthetic substitute separate: the original five private
      files are still missing, so use `fixtures/private/synthetic/cases.json`
      instead of claiming the private corpus ran. Build both binaries first
      so a stale debug xtask is not paired with a new CLI:
      `cargo build -p blockscope-cli -p xtask`, then
      `target/debug/xtask entity-visual-report --bin target/debug/blockscope --fixtures fixtures/private/synthetic --cases fixtures/private/synthetic/cases.json --output renders/handoff/synthetic --size 512`.
      Use a fresh output directory for each actual generation run. For
      `entity-gallery`, use the committed
      `xtask/data/entity_animal_cases.json` and
      `xtask/data/entity_arrow_cases.json` cases; see those files for details.
Second round (2026-12-27):
- [x] Verify/render 1.20.1 kitten and wolf-pup sitting poses.
- [x] Verify ordinary dropped items across 24 versions and vault displays
      in 19 versions (stated scope only, not full item-stack acceptance).
- [x] Cover arrows across 24 verified versions, including boundary cases;
      tipped-arrow and equipment-override cases and legacy baby UV remain
      noted caveats, not full arrow acceptance.
- [x] Inventory across all 24 versions: registry-aligned baseline measured
      at snapshot `fb7b944` in
      `renders/handoff/catalog-baseline-registry-aligned.json` — 4
      registered IDs without a catalog entry (5 version-ID pairs:
      poplar_boat and poplar_chest_boat in 26.3, creaking_transient in
      1.21.2–1.21.3, cushion in 26.3), 41 missing default materials
      (llama 9, trader_llama 9, farm sheep/chicken/cow/pig 21, breeze 2),
      and 826 version-fallback rows. Measurement alone resolves none of
      these; see the round-2 re-measure below for updated counts.
- [x] Round-2 catalog re-measure at `b29f485`
      (`renders/handoff/catalog-round2-registry-aligned.json`): 3,425
      official version×non-player entity pairs; registered IDs without a
      catalog entry 5 pairs → 0, missing default entity texture slots
      41 → 0, version-fallback rows 826 → 735 (empty-data default scope).
      `4b44578` then cut a further 44 fallback rows for three wind/ominous
      IDs; do not hardcode a final total until the full report is rerun.
- [x] Wire cushions in 26.3.
- [x] Correct llama/trader_llama decor and equipment slots, legacy farm
      animal materials, and early Breeze layers.
- [x] Render poplar boats in 26.3 and creaking/creaking_transient in
      1.21.2–1.21.3.
- [x] Native GPU portal projection (`846917e`, `951c0e1`): GPU builds
      render natively (pixel-identical output not guaranteed); builds
      without GPU still fall back to CPU. 12 Metal baseline comparisons
      recorded.
- [x] Final catalog rerun at `9f61787`
      (`renders/handoff/catalog-round2-final.json`): 3,425 official
      version×non-player entity pairs measured — 691 version-fallback
      rows, 0 registered IDs without a catalog entry, 0 variant-fallback
      rows, and 0 missing default entity materials (empty-data default
      scope; catalog-only unregistered IDs remain excluded from these
      registered totals). This supersedes the provisional total above.
- [x] Item/block default verification
      (`renders/handoff/item-materials-round2-final.json`, snapshot
      `cf82b47`): 252/252 success, 0 missing/unverified. The five
      1.20–1.20.4 empty-potion colour differences are fixed in `cf82b47`.
      This report carries forward prior unaffected samples (246 default
      cases) and remeasures the affected defaults; it does not constitute
      visual acceptance. No complete gate result is claimed here.
- [ ] Gateway beams: the no-beam case with `Age>=200` as a long integer
      is supported across 24 versions; dynamic beams still lack the
      required timing/world-height data and remain unsupported.
      All-version completion and item-by-item human acceptance remain
      unfinished. There are no original-client samples and no formal
      visual acceptance in this round, and native GPU output is
      approximate rather than pixel-identical. Glowing is deferred this
      round by explicit user decision and remains an unfinished goal
      when sufficient data is available.
- [x] Workspace gates at `dd53bf7`: `cargo xtask check`,
      `cargo build --workspace`, GPU Clippy (`cargo clippy -p blockscope-render
      -p blockscope-cli --features gpu --all-targets -- -D warnings`) and
      `git diff --check origin/main...HEAD` all exit 0; the xtask check test
      stage records 1,341 passed / 0 failed / 17 ignored. Evidence:
      `.agent/evidence/final-round2/*round3*` (`cargo-xtask-check-round3.*`,
      `cargo-build-workspace-round3.*`, `cargo-clippy-gpu-round3.*`,
      `git-*-round3.*`). This is a gate result at that snapshot only, not
      visual acceptance.
- [ ] Gallery and human approval remain pending: the gallery covers only
      known candidates, so do not tick manual approval on the basis of gate
      passes or candidate images. No `reviewed` flag was changed.
Third round (2026-12-27, integrated):

- [x] Catalog at `7bb0fba` (`renders/handoff/catalog-round3.json`):
      3,425 version×ID pairs; the 54-ID fix cuts version-fallback
      691 → 0, with 0 registered IDs without a catalog entry, 0
      variant-fallback rows and 0 missing default entity textures
      (empty-data scope).
- [x] Nonempty saved states re-verified on the original batch at
      `4e517c4` (`renders/handoff/variants-round3-integrated/README.md`):
      same 103,351 rows — version-fallback 11,053 → 0, missing-texture
      requests 56 → 0 (30 rows), independent differences 1,094 → 0;
      plus 96 supplementary samples (ender dragon, humanoid wings),
      kept outside the original denominator.
- [x] Block entities at `74769e0`
      (`renders/handoff/block-entities-round3-final.json`): 1,100 pairs;
      4,304 base cases unchanged, 4,271 legal concrete records with 0
      false rejections. This supersedes the earlier 'remaining to fix'
      wording for this audit: poplar sign text is resolved, moving-piston
      saved geometry is resolved for the original case, and the vault
      `32×diamond` case renders the normal 3 copies in 19 versions when
      paired with the same-version registry.
- [x] Follow-up diagnostics verified (`4564b14`, `83d971d`): four
      classes — beacon beam context, copper chest partner, skull atlas
      missing, unavailable sign font — now report located diagnostics
      without changing base geometry.
- [ ] `test_instance_block`: the saved red marker box requires
      `Metadata.Origin`; with a known origin it draws at the correct
      position, but labels, the status beam and the structure frame
      still require client viewer context.
- [x] 1.20.1 evidence: version matrix 122 used/verified families, 0
      explicit gaps; vanilla layered audit 43/43
      (`.agent/evidence/salmon-static-offset/formal-audit.log`, exit 0).
- [x] Ender dragon special passes (`b651a22`): saved death/eye passes
      are supported on CPU/DDA, with GPU requests falling back to the
      complete CPU renderer; synthetic 5 cases / 25 images.
- [x] Default item coverage at final code `06cc3d9`
      (`renders/handoff/item-coverage-round3-final.json`): 24/24
      versions, 33,687 default item pairings, and `item-coverage
      --require-complete` passes with every denominator matched to the
      same-version registry.
- [ ] GUI dynamic bundle selection: default stacks run in Fixed
      context; a hovered bundle's selection is transient GUI state with
      no persistent saved index, so `bundle/selected_item` stays
      unresolved and its diagnostic is retained. The strict
      default-stack scan does not certify that GUI render.
- [x] Final workspace gates at `06cc3d9`
      (`.agent/evidence/final-round3/rerun3-summary.md`): `cargo xtask
      check` (1,515 passed / 0 failed / 17 ignored), `cargo build
      --workspace`, GPU Clippy, Worker WASM Clippy and
      `git diff --check origin/main...HEAD` all exit 0. Python unittest
      passed earlier (36 tests) and was unchanged, so it was not re-run.
- [ ] Still pending, kept separate from the completed gates above:
      the five original private files are still missing; dynamic
      gateway beams and the other runtime-context effects above, plus
      Glowing, remain deferred; manual item-by-item approval is not
      done (`renders/handoff/gallery-round3/index.html`, 3,425 pairs
      awaiting human review; no `reviewed` flag changed). The
      measurements above cover only their stated scopes; no release or
      overall completion is claimed.

### Local evidence refresh — 2026-12-27

- [x] Apply CI formatting/lint repairs for 40f113f: normalize reported Rust
      formatting, preserve lazy depth/GPU-progress calculations with branches, and
      iterate mushroom quads directly without weakening the three-layer oracle.
      Keep material-layer declarations before the mesh color test module.
      Align armor-stand geometry/general-resolution oracles with Y-up X/Z signs;
      test mannequin family selection using explicit slim/wide offline profiles.
      Separate empty-input 26.x rendering parity from version-specific state
      audits, with a saved-arrow witness that preserves uninspected-version gaps.
      Trigger entity-sync quality checks for shared workspace dependency changes.
      Changed-file rustfmt and native GPU/WASM Clippy pass on installed Rust 1.100;
      retain all existing remote quality gates and unrelated local changes.

All final visual acceptance belongs to the user, individually. No new candidate
has been approved; no `reviewed` flag was changed to true.

- [x] Reuse batch JAR extraction, including hierarchy, box layout, UV, atlas
      dimensions, per-axis deformation/scale and face masks. The retained final
      26.2 inventory has 358 layers / 357 candidates; 1.21.11 has 431 / 430.
      Each excludes the invalid-atlas boat water-depth patch. The 147 ambiguous
      26.2 automatic associations are not 147 unsupported runtime entities.
- [x] Preserve complete raw layers, candidates, logs and earlier failed runs in
      `renders/entity-bulk-local-2026-12-26-r3/`. Retained comparison
      `renders/entity-review-batch-2026-12-26-r1/catalog-layer-comparison-r2.json`
      matches 63 selected full baked layers and 2 explicitly scoped shell
      subsets; it does not verify constructors, animation or visual correctness.
- [x] Recover independently readable metadata despite historical JVM failures:
      1.20.1 has 1409 entity/block PNG headers and 1.21.10 has 1711, all readable.
      These partial asset inventories contain no extracted model-layer proof.
- [x] Allay/Vex held items now use their own body/arm transforms and tick-zero
      poses; both saved equipment encodings, both hands, handedness, empty
      stacks, invisibility and explicit Vex charging have consumer regressions.
      Holding/dancing progress is not invented from equipment. `VexFlags` is an
      explicit renderer input, not a claim about vanilla persisted NBT.
- [x] Fix actual pack-geometry precedence over native chest/sign atlases,
      including loaded-but-unused atlas quota regression and the minecart
      payload caller. Do not mask the caller failure by changing its assertion.
- [x] Initial final targeted checks: 167 Rust regressions and 34 Python tool tests pass;
      native and WASM Clippy pass with warnings denied. Three small local-JAR
      regressions run explicitly. The large private all-entities/stress fixture
      remains unrun, and Cloudflare isolate peak memory remains unmeasured.
- [x] Prepare current multi-angle evidence and comparison links. Entry:
      `renders/entity-review-batch-2026-12-26-r1/index-r4.html`; the matching
      `review-checklist-all-versions-r4.json` takes the latest evidence per key
      and retains 29 superseded histories. There are 783 rendered-unapproved
      rows, 5971 unrendered planned rows, and zero user-approved rows.
      812 retained evidence groups contain 4060 PNGs across five camera angles.
- [x] Check file/link/PNG-container integrity for all generated views. The
      initial 28 alpha-only samples are nonempty and do not touch the frame edge;
      r3 adds 56 native-layer samples, including 24 intentionally transparent
      invisible cases checked against their declared state.
      r4 adds 33 nonempty arrow-state alpha samples, for 117 alpha-only checks.
      Desktop/mobile review UI is inspected at 1000/320 px without horizontal
      overflow or browser errors. These checks are not visual acceptance.
- [x] Native-layer visibility supplement: batch bytecode fingerprints locate
      mushroom layers and saved Pumpkin owners in all four local JARs without
      game bootstrap. Retained javap confirms placement and state branches.
      Restore historical mushroom attachments; ordinary invisibility hides
      mushrooms/pumpkins, and missing Pumpkin retains the native true default.
      Consumer tests cover all four data versions and signed nonzero NBT bytes.
- [x] Visibility supplement checks: 143 targeted Rust tests plus native/WASM Clippy
      pass after that slice's source changes. Fourteen states per local version
      produce 280 new multi-angle views with no command failures. Glowing cases
      explicitly report missing outline/viewer context; they are not approved.
- [x] Arrow texture-state supplement: extend the batch local fingerprint scan
      to locate all four tipped-arrow renderers. Retain save-reader, potion
      color, codec and signed ARGB packing bytecode. Implement only those four
      data versions: legacy Color precedence/Potion/custom effects versus modern
      pickup item components, signed color > 0, no fabricated whole-body tint.
      Three new consumer regressions cover positive/zero/negative color,
      obsolete fields, empty stacks, no-effect and all-hidden legacy effects.
- [x] Latest source checks: 112 targeted Rust tests plus native/WASM Clippy pass;
      preserve both failed intermediate logs and the passing r3 check log.
      Correct the earlier armor-stand X/Z consumer oracle found in misc_models.
      Thirty-three arrow candidates add 165 multi-angle PNGs; all await user review.
- [ ] Arrow geometry/pose is not complete for all versions: saved shake and
      angled gallery samples are now covered for 3465/4556/4671/4903, but
      modern arrow fletching and arrowhead direction remain under
      independent review. Texture/shake selection must not be reported as
      formal full-entity support or final acceptance.
- [ ] Implement/verify actual glowing outline passes with required viewer/team
      context; retained opaque surfaces and transparent invisible cases do not
      constitute that effect. Other implementation and version gaps below remain
      open; this local handoff does not close the overall entity-support task.
- [ ] User individually reviews version/state/variant candidates and supplies
      or confirms independent original-client comparisons. Previous
      implementation images are not original-client references.
- [x] Local library resolution for the historical versions: reproduction
      still requires version-matched libraries, but that requirement is now
      resolved locally for 1.20.1/1.21.10/1.21.11 (204/415/431 raw layers
      read), and all 24 official clients are obtained locally. Earlier
      missing-ABI failures (Authlib `Property.getName`, DFU
      `Codec.unit(Object)`) and the geometry-only startup probe failure are
      retained here as history, not current status or visual approval.
- [x] Six 1.21.10 animal cases that earlier reported missing textures (pig
      saddle adult/baby, three armadillo states and the spawned-pig witness)
      are fixed, as are the saved armadillo static poses on 1.21.10/1.21.11.
      Default falling_block and ominous_item_spawner gallery samples now
      carry their required payloads. These are implementation/gallery
      results only, not positive visual proof or approval.
- [ ] Complete original multi-item scatter/seed fidelity for dropped stacks and
      vault displays, and obtain any required transient/world context. Panda
      transient sitting/held-item state must not be reconstructed from invented
      saved fields. Unverified historical poses and extra invisible layers
      remain open as above.
- [x] Preserve existing changes and acceptance materials. No network fetches,
      installations, existing-file deletion, commit/push or system-setting
      changes. Rust file grouping and existing-output reorganization deferred.


- [x] Implement pillager crossbow part attachments: third-person contexts,
      original hand matrix, handedness, old/new equipment, nonempty stacks and
      loaded arrow/firework models. Synthetic final vertices/UVs/texture IDs,
      absent snapshots/models and full-mesh integration have passing regressions.
- [ ] Re-run the changed held-item rendering on all 8 real pillagers, compare
      the private corpus and complete workspace/final-human gates. Historical
      arm-pose-only evidence below does not approve the new attachments.

- [x] Fix the reported pillager arm appearance: restore independent arms, choose
      neutral/crossbow-hold from saved equipment and follow head pitch. Preserve
      pixel UV dimensions, renderer scale and hidden hat; retain crossed arms
      for other illagers and the illusioner's visible hat. Correct shared box
      top/bottom atlas regions after Y-up conversion. Verify original joint
      vertex/UV oracles, catalog poses, isolated views and the real corpus.
      Villager/witch family geometry and held weapon attachments remain separate.
      Verified: 9 new regressions; workspace 957 passed / 13 ignored, plus the
      explicit 26.2 real-jar humanoid test; workspace Clippy, release build and
      scoped rustfmt pass. Disabling crossbow pose selection fails its regression.
      Isolated front/side renders cover all 8 actual pillagers and saved pitch.
      Five-fixture report: all 25 renders and catalog/texture audits pass;
      11 views intentionally differ (general entities, magma caps, 8 pixels in
      the farm), while signs and dropped-item stress remain pixel-identical.
      Reports: `renders/arm-review/index.html` and
      `renders/entity-visual-pillager-fix-2026-12-07/index.html`.
      Full `cargo xtask check` still stops at the pre-existing supervise/view
      formatting. No visual approval flags changed.

- [x] Fix regular standing/wall signs from the private sign fixture: replace the
      generic vertical plank, retain block-entity NBT, render front/back and legacy
      text with the shared font system, and keep text on the non-streaming path.
      Verify geometry/UV/orientation, text clipping/color, CLI and serve/export
      behavior, then regenerate the local sign views. Hanging signs remain a
      separate block-entity slice.
      Verified: 7 added regressions (geometry 2, atlas UV 1, CLI/service 3,
      first-line text layout 1); workspace 948 passed / 13 ignored; workspace
      Clippy passed. Disabling sign-text streaming detection makes the CLI test
      fail; restored implementation passes. Private sample text is visible at
      yaw 225; only the sign case changes against the five-fixture baseline.
      Before/after report: `renders/entity-visual-sign-fix-2026-12-07/index.html`.
      Release build and scoped rustfmt checks pass; final release render is
      `renders/sign-corrected.png`. Full `cargo xtask check` still stops on the
      pre-existing supervise/view-validation formatting, unchanged by this fix.

- [x] Local visual acceptance corpus (2026-12-07): manifest all five supplied
      `fixtures/private/entity_test` inputs, run matching-jar five-view CLI renders,
      and generate a private HTML/JSON report with audit evidence.
      Add decoded-RGBA regression comparison and record observed limitations;
      original-client reference capture and visual approval remain separate.
      Plan: `tasks/entity-completion-plan.md`, local visual acceptance slice.
      Verified: 25 views per run, 196,276 entity instances / 12 IDs and 16 block
      entities; all repeat RGBA comparisons identical; zero unknown/version/
      variant/selector/entity-texture gaps. Nine new xtask tests, dropped-item
      tests including the real stress fixture (3/3), and xtask Clippy pass.
      Workspace tests: 941 passed, 13 ignored outside the sandbox (Windows video
      timeout tests require ping). `cargo xtask check` still stops on pre-existing
      CLI supervise/view-validation formatting. Reports: ignored
      `renders/entity-visual-acceptance-2026-12-07/index.html`.
- [ ] Original-client visual references and isolated samples: the current
      corpus overlaps/occludes entities, contains no shulker despite the farm
      filename, and does not cover the full registry. Review saved poses,
      hand/armor items, goat horns and invisible armor stands; hanging signs and
      other block-entity details remain incomplete. No reviewed flags changed.

Capability map: `tasks/entity-rendering-capability-map.md`

- [x] Review and approve the capability map, module boundaries, and build order.
- [x] `entity-data`: parse `Entities` into Scene IR, diagnostics, hash, manifest.
  Spec: `tasks/entity-data-spec.md`.
  Plan: `tasks/entity-data-plan.md`.
  - [x] Task 1: Add `Entity` IR and `Region.entities`.
  - [x] Task 2: Move statistics, heap, hash, manifest, and diagnostics to entities.
  - [x] Task 3: Parse v2+ `Entities` and normalize positions.
  - [x] Task 4: Parse v1 `Pos` + `EntityData` wrappers.
  - [x] Task 5: Cover malformed entities, defaults, duplicates, and negative sizes.
  - [x] Task 6: Remove `entity_count` and migrate all constructors.
  - [x] Task 7: Add CLI golden fixture and verify `inspect` / `stats`.
  - [x] Task 8: Update format docs and run the full gate.
- [x] `entity-catalog`: entity/variant registry, model DSL, coverage gate.
  Spec: `tasks/entity-catalog-spec.md`.
  Plan: `tasks/entity-catalog-plan.md`.
  - [x] Task 1: Scaffold `blockscope-entity` and core entity types.
  - [x] Task 2: Implement NBT paths and variant predicates.
  - [x] Task 3: Implement model family, part, box, pose, and attachment types.
  - [x] Task 4: Add JSON loader, schema validation, and embedded data.
  - [x] Task 5: Implement version selection, variant resolution, pose, and fallback.
  - [x] Task 6: Add coverage report and `cargo xtask entity-coverage`.
  - [x] Task 7: Add seed registries and models for every kind.
  - [x] Task 8: Add version data, docs, changelog, and full gate.
  - [ ] Follow-up: replace seed models with the full reviewed registry.
- [x] `entity-materials`: entity textures, variant tints, resource-pack lookup, color fallback.
  Spec: `tasks/entity-materials-spec.md`.
  Plan: `tasks/entity-materials-plan.md`.
  - [x] Task 1: Add `textureTints` to `PartsVariant`.
  - [x] Task 2: Add entity material types and tint table.
  - [x] Task 3: Resolve `parts` texture slots and fallbacks.
  - [x] Task 4: Resolve painting, player, and billboard materials.
  - [x] Task 5: Build `EntitySnapshot` and material report.
  - [x] Task 6: Export, document, and run the full gate.
  - [x] Follow-up: connect `materials` CLI output in `entity-integration`.
- [x] `text-rendering`: font atlas and text layout shared by signs and text displays.
  Spec: `tasks/text-rendering-spec.md`.
  Plan: `tasks/text-rendering-plan.md`.
  - [x] Task 1: Scaffold `blockscope-text` and add `TextureSet::insert_rgba`.
  - [x] Task 2: Implement text components, style inheritance, and legacy codes.
  - [x] Task 3: Load reference/space/bitmap providers and measure glyphs.
  - [x] Task 4: Parse unihex providers and emit pixel-run glyphs.
  - [x] Task 5: Implement layout, wrapping, alignment, decorations, and quads.
  - [x] Task 6: Add `TextSnapshot`, diagnostics, and concurrency tests.
  - [x] Task 7: Export, document, real-jar check, full gate.
  - [x] Follow-up: wire text quads into `text_display` and entity mesh.
- [x] `item-models`: item geometry, equipment, and display item attachments.
  Spec: `tasks/item-models-spec.md`.
  Plan: `tasks/item-models-plan.md`.
  - [x] Task 1: Scaffold `blockscope-item`, add `ItemStack`, errors and diagnostics.
  - [x] Task 2: Extend material model metadata and add the generic item quad builder.
  - [x] Task 3: Implement legacy model loading, builtin detection and generated geometry.
  - [x] Task 4: Implement display transforms, contexts and the first snapshot slice.
  - [x] Task 5: Implement tint sources and legacy item color rules.
  - [x] Task 6: Implement cuboid/block-item geometry through the material builder.
  - [x] Task 7: Implement modern definition loading.
  - [x] Task 8: Implement modern properties and legacy overrides.
  - [x] Task 9: Implement special descriptors and the handler registry.
  - [x] Task 10: Finalize snapshot preparation, diagnostics and concurrency.
  - [x] Task 11: Add `AssetSource::list` and the `ItemCoverage` report.
  - [x] Task 12: Wire `cargo xtask item-coverage` and real-jar scanning.
  - [x] Task 13: Export, document, real-jar checks and full gate.
  - [x] Follow-up: register static special item handlers in `block-entity-models`
        and later modules; unknown descriptors and projected `end_cube` remain
        explicitly unsupported, not successful empty fallbacks.
  - [ ] Follow-up: synthesize missing trim variant textures or source a complete jar.
  - [ ] Follow-up: replace fixed plains grass tint with the biome colormap when world data exists.
  - [x] Follow-up: wire implemented item meshes into `entity-mesh`, signs and `item_display`.
- [x] `entity-mesh`: placeholder-box pipeline, then exact model integration, block displays, attachments.
  Spec: `tasks/entity-mesh-spec.md`.
  Plan: `tasks/entity-mesh-plan.md`.
  - [x] Task 1: Add `TextureSet::append` and missing-path merge tests.
  - [x] Task 2: Add `Quad.billboard`, CPU projection, and GPU fallback.
  - [x] Task 3: Add `RenderOptions.render_bounds` and effective-bounds camera/policy.
  - [x] Task 4: Scaffold `blockscope-entity-mesh`, errors, diagnostics, transforms, texture merge, page builder.
  - [x] Task 5: Implement box UV geometry, mirror, inflate, and render layers.
  - [x] Task 6: Implement part hierarchy, pose, root transform, entity iteration, statistics, bounds.
  - [x] Task 7: Implement `block` kind and block-state collection.
  - [x] Task 8: Implement `item` kind, item-stack collection, and item frames.
  - [x] Task 9: Implement `painting` and `billboard` kinds.
  - [x] Task 10: Implement display transformations and item/block displays.
  - [x] Task 11: Implement `text_display` with real text layout.
  - [x] Task 12: Implement item/block/text attachments.
  - [x] Task 13: Implement special handler registry and placeholder fallback.
  - [x] Task 14: Merge entity pages into the block mesh and wire non-streaming `render`/`mesh`.
  - [x] Task 15: Wire streaming fallback, combined textures, render bounds, and shared `PreparedScene` consumers.
  - [x] Task 16: Export, document, goldens, real-jar checks, changelog, full gate.
  - [ ] Follow-up: replace seed/placeholder entity families with reviewed exact models in `entity-models-*`.
  - [ ] Follow-up: finish special-handler/version/context coverage; static
        handlers are registered, but unknown and projected effects remain open.
  - [x] Follow-up: implement the supported block-entity typed geometry and
        visible saved details; projected/world-dependent effects remain open.
  - [ ] Follow-up: calibrate `vertical`/`horizontal` billboards per entity family.
  - [ ] Follow-up: complete the full version-renamed texture matrix; known
        aliases including the armor-stand path are implemented, but 1.21.10
        animal cases and versions without local assets remain unverified.
  - [x] Follow-up: surface entity statistics and diagnostics in CLI/manifest (`entity-integration`).
- [ ] `entity-models-*`: humanoid, animal, monster, and misc exact models.
  Humanoid spec: `tasks/entity-models-humanoid-spec.md`.
  Humanoid plan: `tasks/entity-models-humanoid-plan.md`.
  - [x] Task 1: `textureSelectors`, optional texture slots, material key, tests.
  - [x] Task 3: split humanoid entity and model files, extend includes.
  - [x] Task 4: `entity-model-dump`, baked `entity-model-layer`, Y-up
        normalizer, and `entity-model-audit` comparator.
  - [x] Task 4 audit: 50 mapped humanoid/animal/monster families passed the earlier 26.2 audit.
        This is historical, limited comparison evidence, not full renderer or visual acceptance.
  - [x] Task 5: exact `humanoid_adult`, zombie, and giant families from baked layers.
  - [x] Task 6: exact zombie/husk/drowned/zombified piglin adult and baby families.
  - [x] Task 7: zombie villager selectors for all types, professions, and levels.
  - [x] Task 8: exact skeleton/stray/bogged/parched/wither skeleton families.
  - [x] Task 9: villager, baby villager, and wandering trader families.
  - [x] Task 10: illager and witch families with static crossed-arm pose.
  - [x] Task 11: piglin, baby piglin, and piglin brute families.
  - [x] Task 12: giant family with explicit renderer scale 6.
  - [x] Task 13 (partial): wide/slim mannequin model families and wide default skin.
  - [x] Task 13 implementation: offline slim/profile skin selection and hidden
        layers, with explicit unavailable-profile diagnostics; visual approval pending.
  - [x] Task 14 implementation: supported hand/armor attachments and per-family
        saved pose bindings; unverified historical/transient cases stay open.
  - [ ] Tasks 15-18: goldens, real-jar audit matrix, docs, and handoff.
- [ ] `entity-models-animal`: remaining animal families.
  Approved spec: `tasks/entity-models-animal-spec.md`.
  - [x] First slice: cow, pig, chicken, sheep, horse exact families and variants.
  - [x] Register remaining rabbit, wolf, cat, fox, llama, panda, polar bear, goat,
        frog, axolotl and aquatic families with scoped geometry/material tests.
  - [ ] Complete their version/variant/pose evidence and individual visual review.
- [ ] `entity-models-monster`: remaining monster families.
  Approved spec: `tasks/entity-models-monster-spec.md`.
  - [x] First slice: creeper, spider, cave spider, enderman exact families.
  - [x] Register slime/magma cube, blaze, ghast, phantom, guardian, shulker,
        wither, dragon and illager-mount families with scoped tests.
  - [ ] Complete special layers, version/state evidence and individual visual review.
- [ ] `entity-models-misc`: vehicles, projectiles, dropped items, displays, and special handlers.
  Approved spec: `tasks/entity-models-misc-spec.md`.
- [ ] Parallel completion prerequisites (2026-11-13 investigation).
  Approved execution plan: `tasks/entity-completion-plan.md`.
  - [x] Parallel branch batch 1 (2026-11-14, baseline `ad0493c`):
        `entity/misc-red`, `entity/animals-aquatic`, `entity/animals-land`,
        `entity/animals-small`, `entity/new26`, `entity/misc-extras`,
        `entity/leash-knot`. Each branch owned a disjoint slice; parent reviewed,
        merged, added includes, and ran the full gate plus real-jar tests.
  - [x] Merged `entity/misc-extras`: end crystal, llama spit, ominous item spawner,
        shulker bullet, wind charge, breeze wind charge. Six focused tests pass.
  - [x] Merged `entity/misc-red`: payload minecarts, TNT, glow item frame,
        fishing bobber and invisible entities. Previously red misc/material tests pass,
        including the 26.2 payload default-state jar test. Entity/material/mesh suites pass.
        Attachment DSL now supports default block state, saved DisplayOffset, and
        vanilla block-display transform order.
  - [x] Merged `entity/animals-small`: bat resting/flying, bee age/nectar/anger,
        frog variants, parrot variants/sitting. Six focused tests pass; includes added.
  - [x] Merged `entity/animals-aquatic`: axolotl, cod, dolphin, glow squid,
        pufferfish, salmon, squid, tadpole, tropical fish, turtle. Twelve focused
        tests pass; includes added. Pufferfish `gte 2` now covers clamped states.
        Remaining exactness limits: tropical fish only common packed variants
        (DSL has no bitfield extraction), glow squid fullbright unavailable,
        per-variant hitbox dimensions unavailable.
  - [x] Correct turtle baby UVs and release-specific egg rendering. Compare the
        official layers and saved keys across 24 clients; exercise four states
        through the CLI and inspect the underside. Individual visual approval remains open.
  - [x] Merged `entity/animals-land`: 15 land mammals and variants/babies.
        Eleven focused tests pass; includes added. Armadillo shell/rolled pose,
        camel sitting, environmental strider cold texture, saddle layers and
        mooshroom mushroom block overlays remain explicit gaps.
  - [x] Merged `entity/leash-knot`: real parts family, corrected 0.375x0.5
        dimensions, no missing special handlers. Rope/swing animation is dynamic.
  - [x] Merged `entity/new26`: camel husk, copper golem, happy ghast, nautilus,
        zombie nautilus, sulfur cube. Seven focused tests pass; includes added.
        Per-variant hitboxes, camel-husk sitting, happy-ghast ropes/baby harness
        layer, copper-golem antenna/statue and sulfur contained block remain gaps.
  - [x] Delegate read-only coverage, dropped-item, and verification investigations.
  - [x] Restore builtin catalog consistency: all previously referenced families load.
  - [x] Complete the 26.2 non-player ID set: 157/157 unique IDs registered,
        165 versioned records (including 3 legacy aliases), 277 variants, 167 families,
        0 missing special handlers.
      - [x] 1.20.1 all-entity fixture: 124 regions, 198,556 entities, 13M+ rendered
            triangles. Added legacy boat/chest-boat (`Type`, distinct bamboo raft),
            potion, display-version and painting `variant`/`Motive` support.
            Opt-in test requires `BLOCKSCOPE_ALL_ENTITIES_LITEMATIC` and
            `MINECRAFT_CLIENT_JAR`; player remains intentionally unknown.
      - [x] Add `cargo xtask entity-fixture-audit`; it resolves real NBT and reports
            unknown IDs, version/variant fallback, uncovered selector values and
            unconsumed NBT keys. 1.20.1 fixture: 124 IDs, initially 55 version
            fallback IDs (now 0 after the 1.20.1 legacy records),
            0 uncovered selectors; fixed namespaced selector keys, horse bit masks,
            and lowercase painting facing. Remaining keys include interaction
            dimensions, shulker orientation/peek, snow-golem pumpkin, furnace fuel.
      - [x] First typed `EntityState` slice: experience-orb `Value`/`Age` with the
            vanilla sprite atlas, 0.3 scale/center and versioned texture path;
            interaction saved width/height/response with vanilla 1x1 defaults.
            Fixture audit then left 8 unhandled keys. Remaining rendering work:
            shulker/furnace/firework/area-cloud/evoker/item state.
      - [x] Snow golem `Pumpkin` renders the vanilla carved-pumpkin head block layer;
            numeric block-attachment sources now use the declared default state.
      - [x] Furnace minecart `Fuel` drives the furnace `lit` display state in both
            block-state collection and meshing.
      - [x] Horse markings use a whole-model texture overlay. Optional selectors
            without defaults are not audit gaps.
      - [x] Shulker model rebuilt from the 26.2 baked layer; saved `Peek` drives
            lid lift and twist, and `AttachFace` rotates around the block-center
            hinge. Remaining dynamic/particle/camera NBT is typed, so the fixture
            audit now reports 0 unhandled keys. This is not visual acceptance.
      - [ ] Continue typed state for tropical-fish packed variants and saved poses.
      - [ ] Visual acceptance: 0 reviewed entities/variants/families; no golden samples.
      - [x] Verify entity texture paths against supplied 1.20.1, 1.21.11 and 26.2
            client jars. Added a versioned alias table and audit `--jar`; all three
            report zero missing observed entity textures. 1.20.1 and 1.21.11 jars
            are official, unremapped jars, so geometry extraction is still blocked.
      - [x] Locally remap the supplied 1.20.1 and 1.21.11 client jars with official
            mappings and matching libraries. `ModelDump` now tolerates old PartPose
            fields without scale; both SHULKER layers match 26.2.
      - [x] Treat 26.1/26.2/26.3 as one entity contract. All 26.2 non-player IDs
            resolve without fallback and identically at 4786, 4903 and 5023.
      - [x] Target version union: compared every fixture family against the local
            1.20.1 and 1.21.11 remapped jars. Added 12 legacy 1.20.1 families,
            14 baked 1.20.1 baby families, 2 legacy 1.21.11 rabbit families,
            55 legacy 1.20.1 entity records, and 24 1.21.11 records. The 1.20.1
            fixture now reports 0 version fallback IDs, 0 variant fallbacks,
            0 uncovered selectors, 0 unhandled keys and 0 missing textures.
            `entity-model-audit --version 1.20.1` verifies 30 families against
            baked layers. Remaining gaps: custom baby transforms (rabbit,
            llama, camel, strider, squid, dolphin, horse family), 1.21.11 baby
            families, horse-family saddle/chest overlays, and arrow quad
            orientation.
      - [x] 1.20.1/1.21.11 layer comparison: axolotl, camel, chicken, cow,
            mooshroom, hoglin, zoglin, parrot, pig, pufferfish medium, rabbit,
            salmon, bat and wolf differ from 26.2; bee, cod, dolphin, fox, frog,
            glow squid, goat, llama, ocelot, panda, polar bear, squid, strider,
            tadpole, trader llama, tropical fish, turtle, cat, mounts, end crystal,
            evoker fangs, leash knot, llama spit, shulker bullet, sniffer, trident
            and wither skull reuse the existing families. Cow/pig/chicken/
            mooshroom/hoglin/zoglin 1.20.1 baby transforms are baked from the
            model `AgeableListModel` parameters.
      - [x] Add `xtask/data/version_verification.json` and the jar-free
            `entity-version-check` gate in `cargo xtask check`: every family used
            at 3465 is explicitly verified or a budgeted `explicit-gap`.
            `entity-version-audit` reads the same matrix and re-checks every
            layer-backed family against a local 1.20.1 jar; self-hosted CI
            template is in `.github/workflows/entity-audit.yml`.
            Current matrix: 127 families, 127 verified, 0 explicit gaps;
            `--require-complete` passes.
      - [x] Reduce the 1.20.1 `gapBudget` from 72 to 0: covered the 56 non-55
            fixture IDs, humanoid/monster legs and babies, custom animal/horse/
            llama/rabbit/strider babies, sheep, rafts and the warden/wither/
            snow-golem overlay records. The matrix now contains 29 match,
            16 legacy, 81 renderer and 1 no-geometry family.
      - [ ] 1.12.2 is outside the target union and uses legacy MCP names; not used.
      - [ ] Variant/details gaps: tropical-fish packed colors, horse armor,
            painting motives, cat baby collar, saved poses, saddles, per-variant hitboxes,
            custom 1.20.1 baby transforms (rabbit, llama/trader llama, camel,
            strider, squid/glow squid, dolphin, horse family), 1.21.11 baby
            families, 1.20.1 horse-family saddle/chest overlays, and 1.20.1 arrow
            quad orientation.
            Horse markings now use a second texture slot and whole-model overlay.
      - [ ] Block entities: 49 types still lack typed geometry/details.
  - [x] Harden geometry audit against extra parts/slots and unsupported scale/UV semantics.
  - [x] Validate final mesh UVs, inflated/scaled boxes, zero-thickness parts and part scales
        with independent tests. Scaled-root baked-layer audit remains fail-closed.
  - [ ] Correct real saved-data selection: negative `Age` and packed horse color/
        markings are wired; saved animal poses, wolf armor and wolf anger remain.
  - [ ] Restore version-specific entries for the remaining 1.20-1.21.11 IDs
        (horse, sheep, villager, block entities); the 55 fixture IDs are done above.
  - [x] Register `minecraft:item` and test its actual registry entry through collect/prepare/mesh.
        Full builtin pipeline still requires catalog repair; visual acceptance remains pending.
  - [ ] Add dropped-item NBT-to-mesh/render tests, deterministic stack-copy layout, and special-item handlers.
  - [x] Approve remaining module specs and separate `tasks/entity-completion-plan.md`.
  - [ ] Keep shared includes, DSL, audit maps, and integration tests parent-owned.
  - [ ] Re-run ordinary tests, explicit entity real-jar tests, and the full quality gate.
  - [ ] Active slice: restore referenced monster families from baked layers; parent integrates includes.
        Verify: schema, monster geometry and material tests; retain reviewed=false.
  - [x] Active slice: uninflated UV dimensions and finite zero-thickness faces.
        Verified: 18 mesh library tests and 4 independent box-UV tests; full suite pending catalog repair.
  - [x] Active slice: dropped-item ground mesh, stack copies, collection and bounds tests.
        Nine synthetic tests and the explicit 26.2 apple/stone jar test pass.
        Two actual CLI PNG tests now pass: modern/legacy stacks, deterministic textures,
        and bounds outside an air-only region. Special-item geometry remains pending.
  - [x] 10 MB dropped-item stress fixture verified through the CLI: 96 regions,
        196,147 entities (8 item kinds, count 1), 5,503,166 rendered triangles.
        `--force-limits` now raises the entity-mesh budget; the opt-in test requires
        `BLOCKSCOPE_STRESS_LITEMATIC` and `MINECRAFT_CLIENT_JAR`.
        1024px CPU render took about 27 s; 4096px about 36 s.
  - [x] Add numeric `lt` predicate and wire saved negative animal Age to baby families.
        Verified: 7 predicate regressions and animal catalog Age matrix test.
  - [ ] Animal companions batch: rabbit/wolf/cat/fox adult/baby model files and custom catalog tests.
        Acceptance: real saved fields, collar/texture states, correct scale/UV or explicit blocker.
        Eight base families delivered; 26.2-only selector sweep passes. Baby cat collar's
        independent 1.01 root scale, saved poses, armor and visual review remain incomplete.
  - [ ] Vehicle batch: boat/raft and minecart geometry, payload gaps and custom catalog tests.
        Acceptance: baked geometry, no visible water-mask proxy; registry proposals integrated separately.
        Five model families and 21 actual registry entries integrated; four geometry tests pass.
        Payload minecarts remain absent rather than empty-frame aliases; visual review pending.
        Independent review found and corrected missing boat X reflection and a spurious
        minecart quarter-turn; two renderer-space asymmetric vertex/UV/winding tests pass.
        Payloads need default blockstate plus saved DisplayOffset attachment support;
        the existing mandatory-source/fixed-transform DSL cannot represent them faithfully.
  - [x] Restore builtin catalog initialization with all previously referenced monster data families.
        Scale/UV separation uses registry scale for ghast/elder and per-slot atlas sizes for Breeze.
        Schema passes. This is catalog consistency, not completion or visual approval.
  - [ ] Resolve post-integration red tests: monster size rules, exact armor stands,
        projectiles/billboards/invisible entries and real payload minecarts.
        Monster size arithmetic and saved hoglin Age now pass: 12 monster tests,
        3 numeric-scale regressions and 21 schema tests.
        Exact adult/small armor geometry and UV-independent part scaling are now integrated;
        four isolated armor tests, seven mesh scale tests and 13 resolver tests pass.
        Projectile slice now integrated: 16 registrations and four geometry families;
        heading/pitch, missing-stack defaults and runtime effects remain incomplete.
        Latest combined run: misc_models 5 failures (payload carts, fishing bobber,
        glow frame, TNT, invisible policy); material entity_misc 2 (payload carts/bobber).
        Mesh suites, monster suites, 27 schema tests and xtask pass. Format and scoped
        all-target clippy pass. Log: Temp/opencode/entity-completion-integrated.log.
        Latest `cargo xtask check` passes format/workspace clippy, then stops on the
        same five misc-model tests. No assertions skipped or unsupported payloads aliased.
        Check log: Temp/opencode/entity-completion-check.log.
- [ ] Manual projection pass (2026-12-07): rendered `fixtures/private/entity_test`
      with the 1.20.1 and 26.2 client jars. All five fixtures report 0 unknown
      IDs, 0 version/variant fallbacks, 0 uncovered selectors and 0 missing
      textures; the 10 MB dropped-item stress test passes with 5,796,032
      triangles. Outputs are under `renders/entity-test/`. Reproduce with
      `cargo xtask entity-fixture-audit --litematic <file> --jar <jar>` and
      `blockscope render <file> --client-jar <jar> --views 45,225`. Open findings:
  - [ ] Snow golem `Pumpkin` resolves to a colour block because
        `defaultState: "minecraft:carved_pumpkin"` omits `facing`; the 1.20.1
        blockstate only defines `facing=` variants, so `select_variants` returns
        none and the render reports `missing models 1`. Fix with
        `minecraft:carved_pumpkin[facing=north]` and update the
        `snow_golem` test pack to use real facing variants.
  - [ ] `sign_test` has no text or typed sign geometry; `block-entity-details`
        remains pending, so only fallback board shapes are tested.
  - [ ] The projections still exercise unhandled equipment and pose keys:
        `HandItems`/`ArmorItems`, fox sitting/sleeping/crouching, goat horns,
        llama eating pose and creeper `ignited`.
- [ ] `block-entity-models`: typed block-entity geometry.
      Approved spec: `tasks/block-entity-models-spec.md`.
- [ ] `block-entity-details`: sign text, banner patterns, skull skins, items.
      Approved spec: `tasks/block-entity-details-spec.md`.
- [ ] `entity-integration`: CLI/serve/worker, protocol, docs, golden corpus.
      Approved spec: `tasks/entity-integration-spec.md`.
- [ ] Full union gate: 1.20鈥?.21.11 and 26.1鈥?6.3, all special kinds, all block-entity details.
- [ ] Release gate: 100% entity/variant coverage plus all block-entity details.

## CLI presentation

Plan: `tasks/cli-ux-plan.md`

- [x] Slice 1: UI foundation, color mode, banner, help/error styling.
- [x] Slice 2: human-readable output alignment and semantic color.
- [x] Slice 3: page/tile progress callbacks and CLI wiring.
- [x] Slice 4: docs, changelog, and full gate.
- [x] Slice 5: static banner width tiers.
- [x] Slice 6: live progress reflow on terminal resize.
- [x] Manual check of the welcome banner and live progress in a real
      Windows Terminal at 80 and 120 columns, plus 55/40/28/18-column tiers
      via a PTY.

## Optional GPU backend

Plan: `tasks/gpu-feasibility.md`

- [x] Add `RenderBackend`, `RenderOptions.backend`, `backendUsed`, and
      `BACKEND_UNAVAILABLE`.
- [x] Implement the offscreen wgpu pipeline, atlas, vertex upload, readback,
      premultiplied resolve, and process-wide device/pipeline cache.
- [x] Dispatch CPU/GPU/auto and require a full mesh for GPU paths.
- [x] Add `--backend` to `render`/`bench`, service `backend`, and
      `hello.backends` / `backendUsed`.
- [x] Add parity and CLI/service tests; skip when no hardware adapter exists.
- [x] Document determinism, streaming, deployment, and measured performance.
- [x] Review the updated `tasks/gpu-performance-spec.md` and resolve the
      remaining calibration, parity-tolerance, and platform-matrix questions.
      The 0.1% parity target is documented as not met; bucket and WBOIT defaults
      are calibrated; musl/wasm stay CPU-only.
- [x] Decide whether release artifacts should ship a separate glibc GPU build.
      Linux x86_64 GNU is added as a GPU-enabled artifact; musl remains
      CPU-only.

## GPU performance path

Spec: `tasks/gpu-performance-spec.md`
Plan: `tasks/gpu-performance-plan.md`

- [ ] Prerequisite: CPU streaming chunk policy and multi-view reuse landed.
- [x] Phase 1: baseline and shared texture/atlas cache (Tasks 1-4).
  - [x] Task 1: GPU stage timings.
  - [x] Task 2: record baseline matrix and parity baseline.
  - [x] Task 3: shared texture storage.
  - [x] Task 4: GPU atlas cache.
- [x] Phase 2: GPU transform and compact instances (Tasks 5-9).
  - [x] Task 5: GpuQuad layout and CPU cull/encode.
  - [x] Task 6: camera-relative transform and precision guard.
  - [x] Task 7: opaque/cutout instanced draw.
  - [x] Task 8: textured/lit/cutout shader path.
  - [x] Task 9: remove the old opaque projection path.
- [x] Phase 3: GPU page streaming and multi-view (Tasks 10-14).
  - [x] Task 10: GpuRenderSession and staging ring.
  - [x] Task 11: wire GPU streaming through the CLI.
  - [x] Task 12: GPU allocation fallback and error paths.
  - [x] Task 13: multi-view session targets.
  - [x] Task 14: multi-view CLI and service wiring.
- [x] Phase 4: coarse depth buckets and WBOIT (Tasks 15-17).
  - [x] Task 15: translucent depth bucket spill and cleanup.
  - [x] Task 16: WBOIT targets, pipeline, and composite.
  - [x] Task 17: composite calibration and fallback (client-jar wall-time
        gate recorded as not met).
- [x] Task 18: hardware-aware `auto` policy.
- [x] Task 19: service policy and streaming documentation.
- [ ] Task 20: release matrix, CI, and final report. Workflows, docs, and the
      changelog are updated; the release workflow dry run and hardware matrix
      sign-off remain with the maintainer.
- [ ] Checkpoint F: success criteria are documented as not met for the 0.1%
      parity target and the two `000001` wall-time gates; GPU artifacts and
      human release approval remain pending.

## Video session slice

Spec: `tasks/video-export-spec.md`

- [x] Add `--sphere-fit` to `render`/`bench` and `RenderOptions`.
- [x] Add `GpuFrameSession`: upload opaque/cutout geometry once, then render
      frames by rewriting only the camera uniform and re-projecting
      translucent geometry.
- [x] Add `GpuFrameSession::render_frames` and a GPU parity/loop test.
- [x] Add the `blockscope-video` timeline and ffmpeg encoder, plus
      `blockscope animate` with CPU fallback.
- [x] Service protocol v4: `hello.video`, video requests/results,
      `--ffmpeg`, and the supervisor `--video-timeout`.
- [x] Hardware encoder probing: lazy device probe at the target output size,
      `auto` fallback to libx264, explicit `ENCODER_UNAVAILABLE`.
- [x] Manual smoke test with NVENC, ffmpeg, and a client jar: MP4/GIF through
      `animate`, `serve`, and `supervise`. QSV/AMF/VAAPI/VideoToolbox still need
      testing on the matching hardware matrix.
- [x] Record the 600-frame 1024x1024 video memory, CPU/GPU, and
      software/hardware encoder results in `docs/performance.md`.
- [ ] Optional: repeat the encoder matrix on release hardware for every
      advertised hardware family.

## Pending verification

- [x] Measured frame-time optimization for `000001` and `test-No2/vss.litematic`.
      Authorized 2026-12-06; spec and plan: `tasks/residency-framerate-spec.md`.
      - [x] Opt-in residency GPU timestamps and CPU stage measurements.
      - [x] Repeated complete-frame baselines and one-cost-at-a-time experiments:
            `vss` median -15-18%; `000001` -42% with identical PNGs. GPU depth
            reduction was slower and discarded. Results: `docs/residency-framerate-results.md`.
      - [x] Image parity, 1,195 workspace tests, strict all-target clippy, format,
            CPU-only check, viewer release build and actual-window benchmark.
- [ ] Interactive profiling follow-ups after the GPU presentation and background
      preparation fixes. Original diagnosis: `docs/interactive-gpu-diagnosis.md`.
      Implementation and measured results: `docs/interactive-latency-results.md`.
      Choryx source assessment: `docs/choryx-interactive-reference.md`.
      Implementation authorized; spec: `tasks/interactive-latency-spec.md`,
      plan: `tasks/interactive-latency-plan.md`.
      - [x] Present through a compatible GPU surface; small-scene p50 is
            1.087-1.117 ms versus 5.775-5.806 ms through readback, two repeats.
            Acquisition, submission and presentation call intervals are separate.
      - [x] Move RAM meshing/encoding off the event thread with bounded pending
            bytes, cancellation and measured input scheduling latency under load.
            `000003` event-to-presentation-call p50 is 9.827-10.107 ms versus
            19.199-19.352 ms synchronous; loading time falls about 17%.
      - [x] Add opt-in residency GPU queue timestamps and CPU stage timings;
            presentation intervals remain CPU wall time. Overflow traffic is
            reported separately. See `docs/residency-framerate-results.md`.
      - [x] Extend the current latency matrix to `000001` and `vss.litematic`,
            including residency, RAM bytes and per-frame geometry traffic.
            Default-cache p50: `vss` 14.084 ms surface / 25.329 ms readback;
            `000001` 319.128 / 337.462 ms with about 1.08 GiB uploaded per frame.
            The `000001` pair does not establish a stable 5.4% speedup. The
            benchmark now finishes warmup when cache growth stops even if pages
            keep being replaced; regression tests cover both cases.
      - [ ] Measure duplicate-page rate and fingerprint cost before introducing
            geometry sharing; account for borders, block entities and fallback
            placement. Choryx supplies CPU chunk streaming, not GPU presentation.
- [ ] Fix the existing `cost_attribution` example's feature gating: default
      `cargo xtask check` fails all-target clippy because diagnostic-only
      render exports are unavailable. GPU + diagnostics all-target clippy
      passes for the preview fix.
- [ ] Run the real-file smoke tests with
      `LITEMATIC_FIXTURES_DIR=... cargo test --workspace -- --ignored`.
- [ ] Review `docs/litematic-format.md` with a human.
- [ ] Measure `--greedy-mesh` on a real flat or repetitive build and decide
      whether it should become the default. It stays opt-in while random-palette
      scenes pay extra mesh time for little reduction.

## Rendering fidelity

- [x] Shape water and lava surfaces from neighboring fluid levels, hide shared
      fluid faces, and fill columns under the same fluid.
- [x] Give redstone wire a built-in flat dust model and the `power=0..15` tint
      in the color catalog, with a square-root ramp so power 0 and 1 differ.
- [x] Add water layers to waterlogged partial blocks while keeping their own
      models; treat bubble columns and always-water plants correctly.
- [x] Add fidelity tests and regenerate the water golden PNG.

## Memory baseline and sparse spike

Plan: `tasks/memory-plan.md`

- [x] Task 1: Add the allocation meter and synthetic fixtures
      (`crates/litematic/tests/memory.rs`).
- [x] Task 2: Record the baseline and commands in `docs/performance.md`.
- [x] Task 3: Add the streamed/full-mesh diagnostic on a real fixture.
- [x] Checkpoint: baseline gate (`fmt`, `clippy`, `cargo test --workspace`).
- [x] Task 4: Implement the standalone streaming `BlockStates` probe.
- [x] Task 5: Record the spike result and go/no-go decision.
- [ ] Checkpoint: write a new implementation plan for `sparse-litematic`
      before touching production code.

## Textured render memory

Plan: `tasks/render-memory-plan.md`

- [x] A: default `render` to `--stream-mesh=auto`; keep `off`/`on` overrides.
- [x] B: compact translucent `Triangle` from 112 B to 72 B.
- [x] C1: exact translucent spill to temporary bucket files; 618 MB measured.
- [x] Measure streamed/full textured memory and update `docs/performance.md`.
- [x] Update CLI/render tests and changelog.
- [x] `serve`/`supervise` protocol `streamMesh` support (v4), single-view
      streaming.

## CPU streaming optimization

- [x] Buffer small streamed mesh chunks to 150,000 quads before rendering in
      `render` and the CPU `serve` path.
- [x] Add owned-chunk streaming mesh APIs so the CLI moves pages instead of
      cloning quads.
- [x] Reuse per-tile bin allocations across streamed chunks and shrink large
      retained lists to bound the peak.
- [x] Fuse projection and binning page by page.
- [x] Persist the page capacity hint across streamed chunks.
- [x] Encode each translucent spill triangle once and patch only the tile index.
- [x] Replace the per-tile stable translucent sort with an unstable sort that
      uses the original bin order as the tie-break.
- [x] Measure and reject camera-depth buckets for opaque early-Z: cache and bin
      costs outweighed any depth-test saving.
- [x] Measure and reject the f32 edge/barycentric rasterizer: within run noise
      and a higher pixel difference than the existing fast mode.
- [x] Measure and reject flat CSR bins: lower peak but about 1 s slower per
      `000001` jar render than the reused `Vec<Vec<u32>>` bins.
- [x] Measure and reject 64-page mesh chunks: faster mesh but about 250 MB more
      peak than 32 pages; the persisted hint recovers the mesh speed instead.
- [x] Measure and reject intra-chunk render splitting: extra tile passes made
      `000001` jar render much slower.
- [x] Add a nearest-neighbor texture fast path for in-range UVs.
- [x] Add stage timing diagnostics (`BLOCKSCOPE_STREAM_TIMING`) and a
      translucent-budget override (`BLOCKSCOPE_TRANSLUCENT_BUDGET`).
- [x] Measure the spill writer wait at about 0.04 s on `000001` jar; the writer
      is not the critical path, so parallel spill writers are not a priority.
- [x] Measure and reject part-outer tile scheduling: repeated thread scopes and
      tile-buffer setup made the tile stage roughly twice as slow.
- [x] Measure and reject two-bucket translucent grouping: bucket render
      improved but the larger read-ahead could not finish in time.
- [x] Measure and reject `BUCKET_TILES=8`: better bucket-render balance but
      about 190 MB more peak and no stable wall-time win.
- [x] Measure and reject 128px tiles: cache locality outweighed the lower
      per-tile overhead.
- [x] Measure and reject the 1 MB block bucket reader: the reader is not the
      critical path.
- [ ] Follow-ups: the `000001` jar stage split is project about 2.0 s, tile
      about 3.4 s, and translucent resolve about 2.8 s. The simple scheduling
      variants are exhausted; a persistent worker pool or a structural
      rasterizer change would be needed for the next step.

## Fallback color coverage

- [x] Resolve decorated variants (`quartz_pillar`, `chiseled_*`, `smooth_*_slab`)
      through the base material entry instead of the magenta sentinel.
- [x] Skip invisible blocks (`barrier`, `light`, `structure_void`).
- [x] Add palette entries for anvils, hoppers, lanterns, end rods, cocoa, and
      weighted pressure plates.

## Terminal image display

- [x] Fit terminal images to the visible grid (kitty/iTerm2 cells, sixel pixels)
      and emit the image after the summary.
- [x] Fall back to half blocks inside `tmux`/`screen`; warn when stdout is not a
      terminal; stop sending `width=auto`/`height=auto` to iTerm2.
- [x] Update CLI docs and changelog.

## Release 0.4.1

- [x] Remove `--lod auto`; LOD requires an explicit `1..=16` factor.
- [x] Warn when LOD is enabled: `Enabling LOD will result in a significant loss
      of detail`.
- [x] Raise the `serve`/`supervise` protocol to v2 because `lod` no longer
      accepts `"auto"`.
- [x] Update CLI tests, docs, and changelog.
- [x] Push `v0.4.1` and let the release workflow publish the artifacts
      (maintainer).

## Server-side preview (deferred)

Spec: `tasks/server-preview-spec.md`
Contract: `tasks/server-preview-contract.md` (design record, do not implement)

- [x] Run the latency spike on the existing render paths for `000002` and
      `000001`. Textured stateless 384x384 warm p95 is 1.77-1.82 s and 10.5 s;
      the 300 ms gate failed. Lower resolution is geometry-bound; streaming
      bounds memory but is slower. Results in `docs/performance-preview.md`.
- [x] Run the resident-session spike. Textured `000002` is
      `BACKEND_UNAVAILABLE` on the 4 GB card (3.66 GB needed, 1.29 GB budget);
      `000001` needs more. Color-only `000002` 384x384 stateless meets the gate
      at p95 234-265 ms and 334 MB; color-only `000001` is 4.8-5.0 s. Color-only
      `000002` resident at 256x256 is about 27 ms/frame with 201.9 MB resident.
- [x] Defer to a future issue (2026-11-07). Color-only blockout preview is the
      recommended direction; textured preview is opt-in on larger GPUs and
      `000001`-class stays batch `--draft`.

## 3D interactive engine MVP

Spec: `tasks/3d-engine-mvp-spec.md`
Plan: `tasks/3d-engine-mvp-plan.md`

- [x] Task 1: fix VRAM budget probe and expose adapter diagnostics. Windows
      DXGI now reports the real adapter memory; the reference 4 GB card moved
      from a 1.29 GB to a 2.47 GB working set.
- [x] Task 2: no-readback frame path and GPU timing. `render_frame_no_readback`
      and `wait_for_gpu` added; 000002 color reaches 84 FPS at 720p and 70 FPS at
      1080p without readback.
- [x] Task 3: region grouping, face-direction groups, and frustum culling.
      `new_interactive` groups pages into regions, halves submitted quads with
      face groups, and reaches 139 FPS at 720p for `000002` color. Frustum
      culling awaits the caller-controlled camera in Task 4.
- [ ] Task 4: translucency strategy. Opt-in instanced WBOIT is implemented and
      measured; it is slower than the sorted path on the 10.66M-quad stress
      scene, so it stays opt-in. Per-page sorted translucency remains.
      **Superseded 2026-11-28 by the interactive region pipeline:** the
      "slower" finding was wall-clock including readback. Under timestamp GPU
      time WBOIT's translucent pass is 31x faster on the same scene. See
      `docs/performance-interactive.md` and the "Interactive region pipeline"
      section below. Next step is to make WBOIT the default interactive
      translucent path and drop the per-page sort from the plan.
- [ ] Task 5: engine library and `blockscope engine` subcommand. Camera target
      and zoom already work with a stable frame origin; 8x zoom culls a synthetic
      two-region scene to one region.
- [ ] Task 6: independent-process frame transport and `serve` session messages.
- [ ] Task 7: page residency for jar scenes. `PageMesher` builds one 16鲁 page on
      demand; `PageResidencySession` has a fixed page/byte cache and eviction.
      The first 000002 jar probe loaded 919 pages in a 256 MB budget, but
      per-page draws cost about 0.6 s/frame. Arena/multi-draw, async upload, and
      page occlusion are the remaining work.

Research and scope decisions: `tasks/3d-interactive-engine-feasibility.md`.

## Interactive region pipeline

Spec: `tasks/interactive-region-pipeline-spec.md`
Plan: `tasks/interactive-region-pipeline-plan.md`

Replaces the interactive path inside `GpuFrameSession` with a compact-instance
region arena. Runs before Task 4 above; translucent compact records are
deferred until the region sort is decided.

- [x] Task 1: `CompactQuad` record, `qualify`, CPU corner mirror, unit tests.
      32 bytes, 18 tests. Spec deviations found while implementing: the
      record uses `[i16; 4]` origin (wgpu has no `Sint16x3`), UV rect is
      signed `i16` because `face_uv` can emit negative spans, and shade is a
      1-bit opt-out because face shade has one value per face group.
- [x] Task 2: `compact.wgsl`, six face-group pipelines, GPU parity against
      the flat `new` path byte-for-byte on `stone_scene`. Shader compiles on
      D3D12; all 19 GPU tests pass. Byte parity gate moves to Task 3 where
      the arena first makes a compact draw possible. Face shade is a CPU
      uniform, not shader math.
- [x] Task 3: region arena build (compact per region, global fallback buffer),
      draw loop rewrite. `new_interactive_wboit` is kept as the measurement
      baseline and rewired onto the compact arena. `resident_bytes` computed
      from real arenas, now a true total that includes the WBOIT translucent
      buffer; `translucent_bytes()` reports that subset. Admission counts
      the translucent bytes too (it previously allocated after the check).
      Byte parity with the flat `new` path holds on `stone_scene`; fallback
      path verified; 21 GPU tests pass serial and parallel. Two findings
      drove the layout: the mesh emits corners in a winding that depends on
      the normal sign (so each face group needs its own corner table), and
      `face_uv` runs v top-down so corner 1 moves along texture v, not u.
- [x] Task 4: `TIMESTAMP_QUERY` when supported; `gpu_opaque_us`,
      `gpu_translucent_us`, `gpu_frame_us`, `gpu_time_source` statistics.
      Confirmed on the reference D3D12 adapter: period 1 ns, and the parity
      scene measures 8 us opaque versus 1194 us translucent. The translucent
      figure exposes a per-frame vertex buffer allocation in `draw_batches`
      that was invisible under wall-clock timing. Offline sessions stay on
      `"wall_clock"`. Stats report the previous frame's resolve because the
      resolve is submitted at the end of the frame it measures.
- [x] Task 5: billboard scenes rejected with `BILLBOARD_UNSUPPORTED` in
      `new_interactive` / `new_interactive_wboit`, message carries the count.
      `new` still renders them through the CPU projection. `RenderErrorCode`
      gains a public variant; the worker's wildcard match maps it to 422.
      Follow-up: `PageResidencySession` builds pages on demand and has no
      constructor-time mesh to inspect, so it still has no billboard guard.
- [x] Task 6: bench p50/p95 with camera script, hollow textured fixture,
      numbers recorded in `docs/performance-interactive.md`. The bench loads
      a client jar via `--jar` and reports GPU time per pass, resident bytes
      split by arena, and a warm second sorted pass as the honest baseline.
      Numbers recorded for `000002` and `2w...` color at 720p and 1080p.
      `000001` is 99.987% non-air and needs 2.61 GB compact, over the 4 GB
      card's 2.30 GB working set; it is recorded as an 8 GB-card case. A
      hollow textured build remains unmeasured.
      **Reversal:** under GPU time, instanced WBOIT's translucent pass on
      `2w...` is 511 us against 15,938 us for CPU sorting (31x), and wall-clock
      p95 drops from 47 ms to 15 ms. The feasibility study's "WBOIT is
      slower" finding was wall-clock including readback. The sorted path's
      cost is GPU-side per-frame vertex buffer allocation in `draw_batches`,
      not CPU projection.
      Bug found by the bench: dynamic uniform offsets used a 16-byte stride
      and failed D3D12 validation (`min_uniform_buffer_offset_alignment` 64)
      on the fifth region. Fixed by padding to the device alignment; an
      eight-region regression test guards it.

## Block-state instancing

Spec: `tasks/block-state-instancing-spec.md`
Plan: `tasks/block-state-instancing-plan.md`

Second resident layout: one shared geometry table per block state plus one
16-byte record per block instance, AO in a side table. Admission uploads the
smaller of this and the compact arena. Motivated by the spike
(`state_instancing_spike`): `000001` is 2,411 MB as an arena and 150 MB as
state + instances, while `000002` is the reverse (70 MB vs 773 MB) because
its 49M interior blocks expose no face.

- [x] Task 1: builder structured mode in `blockscope-mesh`
      (`BlockInstance` with visible-quad indices and per-quad AO; quad path
      unchanged; goldens byte-identical). `Mesh::states` exposes the resolved
      `BlockModel` per canonical state id. Fluids and fully enclosed blocks
      emit no instance. Greedy + structured is refused with the new
      `INVALID_MESH_OPTIONS`. 6 new mesh tests; 31 total; all CPU goldens
      and 24 GPU tests unchanged.
- [x] Task 2: `StateTable` from `ResolvedBlock` models; `arena_only` for
      states that do not qualify or exceed 32 quads. Routes each `ModelQuad`
      through a one-block page into the same `compact::qualify`, so corner
      and UV rules have one implementation. Rejected states roll back
      committed records. 8 unit tests. Found: `ModelQuad` vertices are in
      1/16 block units and must be divided by 16 before qualify.
- [x] Task 3: 16-byte `InstanceRecord`, AO side table, admission choice,
      `resident_layout` / `candidate_bytes` accessors and statistics.
      `BlockInstance.quad_range` lets the encoder subtract instanced quads
      from the arena without touching `Quad`. Session still uploads the
      arena until Task 4. **Spike correction:** fully enclosed blocks emit
      no instance, so a solid 5x5x5 cube is 4800 B arena vs 2008 B state;
      the state layout wins on every scene measured so far, and the
      crossover is higher than the spike predicted.
- [x] Task 4: `instanced.wgsl`, six pipelines, draw loop, byte parity on a
      partial-block scene through both layouts. WebGPU has no per-instance
      divisor, so the vertex buffer holds one record per (block, visible
      quad) with the quad index in `position.w`. Two bugs caught by parity:
      the state table used the model tint instead of the state's palette
      colour (every pixel rendered white), and every record read quad
      zero's model record. `Mesh::states` now carries `StateGeometry`
      (name, model, colour). 29 GPU tests; parity holds on `stone_scene`
      at two cameras, a single block, and `arena_only` fallback.
- [x] Task 5: bench both layouts; record `000001` (first upload on the 4 GB
      card, first textured interactive measurement), `000002`, `2w...`.
      **The spike was wrong twice.** (1) WebGPU has no per-instance divisor,
      so the vertex buffer needs one record per (block, visible quad), not
      per block. (2) Only states whose model quads are all on the 1/16 grid
      can be instanced; with the 26.2 jar, 73% of `000001`'s states are
      ineligible and the state layout needs 11.2 GB (refused). Color-only
      `000001` is 2,308 MB (not 150) and is the only scene the state layout
      renders that the arena cannot. **GPU time: the state layout is 6-9x
      slower than the arena** (71.6 vs 12.3 ms opaque on `2w...`; 37.6 vs
      2.7 ms on `000002`) because of raw-word decoding and the AO mask walk
      per vertex. Admission now picks the arena whenever it fits; state is
      the fallback for scenes the arena cannot hold. Also fixed: the budget
      check validated the admission choice but uploaded the forced layout,
      so a forced arena on `000001` silently exceeded the budget; and the
      state candidate did not count its fallback arena.
      Numbers in `docs/performance-interactive.md`.

## Compact WBOIT translucency

Spec: `tasks/compact-wboit-spec.md`

Layer 1 of the translucency plan: move the WBOIT baseline from 92-byte
full records to 32-byte compact records in per-region arenas, so it fits
`000001`-class scenes and gains the region and face-group culling the
opaque pass already has.

- [x] `fs_wboit` in `compact.wgsl` with the same accumulate/reveal math as
      `instance.wgsl`; six compact WBOIT pipelines built through the same
      `backend::create_wboit_pipeline` (now parameterised on pipeline
      constants) so the blend state has one definition. Stored in
      `GpuContext::compact_wboit_pipelines`, present only when the adapter
      blends `WBOIT_FORMAT`.
- [x] Per-region translucent arena: `TranslucentRegion { bounds, buffer,
      ranges }` encoded with `compact::qualify`, mirroring `encode_arena`.
      Non-qualifying translucent quads keep `GpuQuad` in a translucent
      fallback batch. Encoded on the CPU before admission so the budget
      check counts real compact bytes; `MAX_GPU_TRANSLUCENT_BYTES` is 2 GiB
      and the budget check is the real limiter.
- [x] Draw through `backend::draw_compact_regions_wboit`: same
      `region_visible` + `face_visible` culling as `draw_regions`, one draw
      per (region, face group), fallback through the full-record WBOIT
      pipeline, one composite. `visible_quads` / `drawn_regions` /
      `total_regions` now include the translucent pass.
- [x] Tests: byte parity with the sorted path on `stone_scene` (fallback)
      and an ice scene (compact) at several cameras; x32 bytes with zero
      fallback on the ice scene; zoom culls the far translucent region.
      32 GPU tests. `instance::encode_translucent_page` and
      `backend::draw_wboit_instances` removed (single caller each).
      **Finding:** sloped fluid surfaces never take the compact record. A
      resting source is at 8/9 of a block and where the level changes the
      mesher emits float-position quads. Flat water at one level does
      qualify (`2w...` keeps 95.9% compact); `stone_scene`'s ten water
      quads are all sloped and all fallback. Glass and ice always qualify.
- [x] Measure `000001` and `2w...`; recorded under "Compact WBOIT" in
      `docs/performance-interactive.md`. `2w...` 1080p 60 frames:
      translucent p50 **184 us** against the 92-byte baseline's 511 us
      (0.36x, criterion was under 2x), GPU frame p50 13,477 us, translucent
      bytes 3.3 MB from 8.8 MB. `000001` at 720p: the WBOIT session is
      **refused** on the 4 GB card (`state layout needs 3,070,329,042
      bytes, budget 2,472,542,208`). Compact records cut its translucent
      bytes from 778.8 MB to 270.9 MB, but the opaque layer alone is at or
      over budget under both layouts, so the translucent pass time on
      `000001` was not measured. The spec's "fits the 2.35 GB budget"
      criterion is not met on this card and is an 8 GB-card case.
      **Spec deviation:** the brief's "zero fallback on stone_scene" does
      not hold because that scene's water is sloped; the x32/zero-fallback
      test uses an ice scene instead, which is what the spec's "grid-aligned
      scene" wording describes.

## Culling (interactive layers, layer 2)

Spec: `tasks/interactive-framerate-layers-spec.md`, section "Layer 2".

- [x] Page graph and occlusion BFS (`rasterizer/gpu/cull.rs`). Per
      occupied 16^3 page a six-bit mask of faces that are solid walls of
      opaque full cubes; BFS across open faces from the region faces the
      camera looks into plus the camera page; a page is travelled only
      when entered through an open face. 14 unit tests. Two deviations
      from the spec wording, both for byte parity on an orthographic
      camera: seeded from the region boundary instead of the camera page
      alone, and per-face openness instead of a whole-page flag (a page
      with a doorway or glass is not a wall).
- [x] Session wiring. `GpuFrameSession` builds the graph for every
      interactive layout, culls per frame, skips a region when every one
      of its mesh pages is hidden, and reports `pagesTotal`,
      `pagesFrustum`, `pagesOccluded`, `pagesDrawn` over drawable pages.
      Auto-fit (no target, no zoom) skips the search. 3 GPU tests on a
      sealed furnished cavity: byte-identical at zoom 1 and 4x, 27 of 125
      pages hidden, every page drawn at auto-fit; 29 existing GPU tests
      unchanged. Found while wiring: mesh page origins are block
      coordinates and the graph is keyed by page index.
- [x] Bench and numbers. `frame_session_bench` prints the page counters
      and its camera script takes an optional target. Recorded in
      `docs/performance-interactive.md` under "Culling". Result: the
      culling is correct and the search is cheap, but it does not buy
      frame time on the private fixtures: the arena draws whole regions,
      and solid cubes have almost no hidden geometry left after meshing
      (`000003`: 15-112 of 4,232 drawable pages). `000002` is a material
      catalog whose 5 non-opaque materials open 13,173 of 13,824 pages.
- [x] Follow-ups. Feed the occlusion set into layer 3's `desired_pages`
      so hidden pages are never requested (done 2026-11-29, see "Residency
      occlusion-guided page requests" below; `wallPages` on `000001` is 0, so
      the material catalog cannot benefit); derive the opaque-cube
      predicate from the mesh's own catalog for textured sessions; a
      hollow or interior fixture to measure what the culling saves when
      pages are the draw unit (`000003` at 4x: 8,074 of 10,026 frustum
      pages occluded).
## Residency on the compact arena (Layer 3)

Spec: `tasks/interactive-framerate-layers-spec.md`, section "Layer 3: Residency"

`PageResidencySession` encoded 92-byte records into one `wgpu::Buffer` per
page and rebound the vertex buffer per page (0.6 s/frame for 919 pages). It
now encodes `CompactQuad`s into one slotted arena and draws with a single
`set_vertex_buffer` per frame.

- [x] Task 1: slotted arena. One buffer of `max_pages * SLOT_QUADS * 32`
      bytes, free list, `queue.write_buffer` per slot, slot-relative ranges.
      Budget accounted as `pages * slot_bytes`. **Measured:** the cube-only
      cap (12,288) overflowed on every `000001` page (p50 34,437 quads);
      raised to 9 * 16^3 = 36,864 from the data.
- [x] Task 2: compact draw. `draw_compact_pages` in `backend.rs`: one
      `set_vertex_buffer(0, arena)`, region uniform per slot with dynamic
      offsets, one `draw` per (page, visible face group). **Found:** per-page
      admission put every catalog page on the fallback; the split is now per
      quad into one shared fallback buffer. 2 binds per frame.
- [x] Task 3: async build. Page meshing + qualify runs on a scoped worker.
      **Found:** a full budget made the loader rebuild every missing page
      every frame (12 s CPU); it now stops at the first page that cannot
      fit.
- [x] Task 4: tests. Arena is one buffer (+ shared fallback); an off-grid
      page splits across both pipelines byte-identically; `missing_pages ==
      0` after three static frames; cap and oversize unit tests; the two
      existing residency tests byte-identical. 33 GPU tests, 0 skipped.
- [x] Task 5: `000001` textured at 512 MB / 4x zoom: **p50 25.3 ms, p95
      27.9 ms**, 2 binds, load 2.3 s (was 1.87 s/frame, never converging).
      `000002`: p50 6.3 ms. Recorded under "Residency" in
      `docs/performance-interactive.md`.
- [ ] Follow-up: variable slot sizing. Fixed slots charge a sparse page a
      full 1.125 MB; 455 of 1,524 desired pages fit in 512 MB.
- [ ] Follow-up: parallel page meshing. `prepare_pages` meshes one page per
      scoped thread and joins before the next; the streaming builder's
      cursor-chunk pattern is not reused because `PageMesher::build_page`
      takes `&mut self`.

## Residency occlusion-guided page requests

Spec: `tasks/residency-occlusion-requests-spec.md`
Plan: `tasks/residency-occlusion-requests-plan.md`

Closes the layer 2 follow-up "feed the occlusion set into layer 3's
`desired_pages`". `PageResidencySession` builds the `PageGraph` and filters
`desired_pages` through the same search `GpuFrameSession` runs, so hidden
pages are never meshed, uploaded, or charged.

- [x] Task 1: shared root selection in `cull.rs`.
      `cull::page_cull(graph, camera, target, bounds, auto_fit, drawable,
      intersects_viewport) -> PageCull` owns the auto-fit short-circuit, entry
      pages, camera page root, and `visible_pages`; `depth_span` moves with it.
      `GpuFrameSession::cull_pages` builds its frustum set and delegates.
      - Acceptance: `gpu_occlusion_culling_*` counters unchanged (125/125/27/98
        at zoom 1); byte parity holds; new unit test: a camera inside an
        occupied page adds it as a root, a camera outside every page adds none.
      - Verified: 20 cull unit tests, 3 `gpu_occlusion` tests. **Found:** the
        helper's viewport predicate must be geometric, not set membership over
        drawable pages: the BFS travels through air the mesh has no page for.
        A unit test (`page_cull_culls_only_the_interior_of_a_shell_with_an_air_gap`)
        pins the difference.
- [x] Task 2: residency filter and counters.
      `page_graph` built in `new`; `desired_pages` returns the cull alongside
      the ranked list and drops occluded pages; `prepare_pages` stores it;
      `draw_frame` reports `pages_total`, `pages_frustum`, `pages_occluded`,
      `pages_drawn`. `missing_pages` counts only pages the search kept.
      - Acceptance: `sealed_cavity_scene` at 4x zoom converges with
        `pages_occluded > 0`, `missing_pages == 0`, image byte-identical to
        the flat session; auto-fit reports `pages_occluded == 0`; the 33
        existing GPU tests unchanged.
      - Verified: 42 GPU tests, 0 skipped. Measured on the cavity at 4x:
        frustum 67, occluded 23, desired 44, resident 44, missing 0.
      - **Found:** mesh page origins are block coordinates and the graph is
        keyed by page index (the same trap layer 2 recorded). First attempt
        passed origins to the graph, so every page was unknown and nothing
        was occluded; second passed index to a predicate expecting origin,
        so the frustum was wrong. Both keyed by index now, with
        `cull::page_origin` for the viewport test.
- [x] Task 3: bench output and measurement.
      `page_residency_bench` prints the four page counters plus
      `occupiedPages` / `wallPages` (`PageResidencySession::occlusion_walls`).
      - Verified on `000001` textured 720p 4x 512 MB, before (`52ec2a2`) and
        after: `desiredPages` is **1,524 both times**; `pagesOccluded` is 0.
        `wallPages` is **0 of 2,744**: the material catalog scatters non-cube
        states through every 16x16 face, so no face closes and page-level
        occlusion cannot help this scene. The spec's criterion that
        `desiredPages` falls on `000001` is **not met, and cannot be** by this
        method; recorded in `docs/performance-interactive.md`.
      - On `000003` (17 opaque materials, 16,384 wall pages) the same build
        occludes 8,074 of 10,026 frustum pages; `desiredPages` 1,952.
        Frame p50 5.5 ms.
      - The spec's `cargo test -p blockscope-render --lib cull` needs
        `--features gpu`; the module is feature-gated. Corrected below.

Checkpoint: 42 GPU tests pass without `BACKEND_UNAVAILABLE`; the residency
image is byte-identical on every tested camera; the `000001` row is
recorded, with the negative result and its cause.

**What this changes for `000001`:** page-level occlusion is not a lever
there. The remaining levers are variable slot sizing (455 of 1,524 wanted
pages fit) and a wider compact record (73% of textured states fall back to
92 bytes). Parallel page meshing addresses load time, not steady state.

## Residency arena grows on demand

Spec: `tasks/residency-arena-growth-spec.md`
Plan: `tasks/residency-arena-growth-plan.md`

`new` pre-allocates the arena at the full budget, so 1536 MB and 2048 MB
budgets fail on the 4 GB card before the first frame while 1024 MB uses
342 MB of its 1024 MB arena. The arena now grows in 64-slot increments
and the budget is capped at what the card can hold after fixed allocations
plus a 25% driver headroom.

- [x] Task 1: working-set cap and accessors.
      `page_geometry_cap(working_set, fixed_bytes)` free function with a
      unit test; `effective_budget = min(max_bytes, cap)` computed in `new`;
      `budget_slots` from it; `effective_budget_bytes()` and
      `requested_budget_bytes()` accessors.
      - Verified: 3 unit tests; `u64::MAX` clamps to 1,768 MB at 25 percent
        headroom; the 512 MB bench row is unchanged.
- [x] Task 2: arena growth.
      `ARENA_INCREMENT_SLOTS = 64`; `new` allocates one increment;
      `grow_arena` creates the larger buffer, copies with
      `copy_buffer_to_buffer`, mints free slots, extends `region_origins`,
      rebuilds the region uniforms; called before a page takes a slot.
      `arena_bytes()` / `arena_slots()` / `budget_slots()` accessors.
      - Verified: 100 pages into a 200-slot budget end at 128 slots,
        100 resident, byte-identical to the flat session; a 4-slot budget
        never grows past 4; one buffer, one bind. 45 GPU tests, 0 skipped.
- [x] Task 3: bench fields and `000001` rows.
      `arenaSlots`, `arenaBytes`, `budgetSlots`, `requestedBudgetBytes`,
      `effectiveBudgetBytes` in the JSON; `BLOCKSCOPE_RESIDENCY_TRACE=1`
      prints one line per load frame. Rows at 512 / 1024 / 2048 MB in
      `docs/performance-interactive.md` under "Arena growth".
      - **Found and changed:** 25 percent headroom was not enough. At
        1,768 MB cap the 2048 MB budget still failed at 1,723 MB resident.
        The trace showed the failure is the load-time peak, not steady
        state: `rebuild_fallback` holds the new and old fallback buffers
        for one submit, and on `000001` the fallback is two thirds of the
        resident bytes. Headroom is now 40 percent; cap 1,403 MB; the
        2048 MB budget opens and holds 416 pages.
      - Measured: 512 MB unchanged (152 pages); 1024 MB arena 1024 to
        360 MB, load 9.1 to 6.4 s, p50 63 to 42 ms at the same 304 pages;
        2048 MB from Out of Memory to 416 pages, 8.1 s load, 83 ms p50.
      - The increment stayed at 64: the growth copies did not show in
        `loadMs` against the fallback rebuild cost.

Checkpoint: 45 GPU tests pass without `BACKEND_UNAVAILABLE`; parity holds
after growth; the 2048 MB row is recorded with the clamp value and the
reason for 40 percent.

**Next lever:** incremental fallback upload. `rebuild_fallback` is both
the load-time peak (two fallback buffers for one submit) and the reason
`loadMs` grows faster than the page count. Removing the duplicate lets the
headroom drop back toward 25 percent, which is 300 MB more pages on the
4 GB card.

## Residency byte arena

Spec: `tasks/residency-byte-arena-spec.md`
Plan: `tasks/residency-byte-arena-plan.md`

Supersedes "incremental fallback upload" and "variable slot sizing" by
doing both: size-class allocation over two byte arenas (32 B compact, 92 B
fallback), pages charged their class size, records written once at load,
`rebuild_fallback` removed.

- [x] Task 1: `residency_alloc.rs` with unit tests.
      `ByteArena`: class table 8 KB to 2 MiB, free list per class,
      `alloc(bytes) -> Option<Allocation>`, `free(offset)`, `grow`, `bytes`
      (charged) and `record_bytes` (exact).
      - Verified: 16 unit tests. **Found during Task 2:** the opening
        layout minted one allocation per class, so any scene past one page
        grew once per page and a budget below the opening arenas could not
        grow at all. The opening now gives every class an equal share of
        the first increment; `mint_class` has its own test.
- [x] Task 2: compact arena in the session.
      `CachedPage` holds an `Allocation` and page-relative ranges;
      `draw_compact_pages` receives absolute instance ranges; uniform slot
      free list replaces `slot == uniform index`; `slot_bytes()` /
      `slot_quads()` kept as aliases for `MAX_CLASS_BYTES`.
      - Verified: 46 GPU tests byte-identical; `000003` 512 MB holds every
        wanted page (`missingPages == 0`, 16 MB charged, was 455 of 1,952
        at 536 MB).
- [x] Task 3: fallback arena; remove `rebuild_fallback`.
      **Deviated from the plan:** fallback uses first-fit over byte ranges
      (`residency_fallback.rs`), not the compact arena's size classes.
      Size classes halved `000001`'s pages: its 2.4 MB fallback pages land
      between 2 and 4 MiB classes and waste 40 percent, where the
      contiguous buffer this replaced had none. Fallback sizes do not
      cluster, so classes are the wrong tool there.
      - Verified: 46 GPU tests, off-grid parity byte-identical;
        `rebuild_fallback` removed. `000001` 1024 MB: 300 pages, load 6.4
        to 4.0 s. 2048 MB: 406 pages at a 1,403 MB cap.
- [x] Task 4: headroom measurement and docs.
      **Headroom stays at 40.** With the fallback duplicate gone, 32 and
      25 percent both fail on `000001` at 2048 MB. The headroom covers
      the gap between arena capacity and charged bytes (compact class
      rounding, fallback first-fit holes, whole increments), not the
      duplicate. Recorded in `docs/performance-interactive.md` under
      "Byte arenas" with the before/after rows.
      - Verified: full workspace clippy with the gpu features;
        `cargo fmt --all --check`.

Checkpoint: 46 GPU tests pass without `BACKEND_UNAVAILABLE`; parity holds
at every tested camera; `000003` is all-resident at 512 MB; the headroom
decision is recorded with the rows that produced it.

**What this leaves for `000001`:** it does not gain from this slice at
512 MB (135 pages against 152) and is within noise at larger budgets.
Its compact class rounds 0.7 MB up to 1 MiB, and its fallback first-fit
leaves holes that grow the arena 21 times. Both are recorded under "What
this leaves" in the doc. The real lever for `000001` remains a wider
compact record (73 percent of its textured states fall back to 92 bytes),
which changes pixels and needs its own decision.

## Residency host cache

Spec: `tasks/residency-host-cache-spec.md`
Plan: `tasks/residency-host-cache-plan.md`

Evicted pages keep their encoded records in a bounded LRU cache in RAM
(ten percent of host RAM, 64 MiB..8 GiB, detected by the caller); a
revisit uploads instead of meshing. Decisions 2026-12-02: LRU; budget as
a fraction of RAM; builder `with_host_cache_bytes`, `new` unchanged.

- [x] Task 1: `residency_cache.rs` with unit tests.
      `HostCache` LRU over `Arc<PageRecords>` with a byte budget and a
      stamp counter; `host_cache_budget(total_ram_bytes)` ten percent
      clamped 64 MiB..8 GiB.
      - Verified: 9 unit tests: budget bounds, take/insert, LRU order,
        replace, oversize refusal, disable, shrink, record byte counting.
- [x] Task 2: session wiring.
      `CachedPage.records: Arc<PageRecords>` and the draw loop reads the
      face-group ranges from it, so there is one copy; hit/miss on the
      load loop; insert in `evict_page`; `with_host_cache_bytes`; the
      three statistics fields; `draw_frame` rejects a lighting change.
      - Verified: every GPU test byte-identically; lighting change refused.
- [x] Task 3: revisit test.
      Mesh calls are `loaded_pages - host_cache_hits`, so no test hook
      was needed. 100 pages, zoom 8x (73 leave), zoom back: 100 mesh
      calls, 73 hits, image byte-identical to the flat session. A
      zero-byte cache re-meshes all 73. Lighting guard tested.
      - Verified: 49 GPU tests, 0 skipped.
- [x] Task 4: bench and docs.
      Optional 8th argument `host_cache_mb`; without it the session's
      rule applies to detected RAM. The bench zooms 8x further and back
      and reports `revisitMs` with the revisit's own hits and misses.
      - Measured on `000003` 512 MB: revisit 289 ms against an 806 ms
        first load, 1,919 hits and 0 misses; with the cache off, 776 ms
        and 1,919 misses. On `000001` 1024 MB: revisit 155 ms, 94 hits
        and 136 misses, because the 32x zoom evicts pages before all of
        them are cached. Rows under "Host cache".
      - Verified: full workspace clippy with the gpu features;
        `cargo fmt --all --check`.

Checkpoint: 49 GPU tests pass without `BACKEND_UNAVAILABLE`; parity holds
after a revisit; the revisit rows are recorded with the command.

**What this leaves:** the bench detects RAM itself because the cli's
`capacity` module is private to the binary; the engine session, when it
lands, should pass the budget from `Capacity::detect()` rather than
duplicate the probe. Prefetch (uploading pages the camera is about to
want) is the next step if revisit latency still matters after this.

## Local debug window (not in the repository)
- [x] Interactive RAM geometry. The window keeps encoded pages across camera
      changes and draws GPU cache misses from RAM within the same frame. The
      moving-camera and oversized-page tests check depth, translucency, image
      parity and zero remeshing. Release orbit runs on `vss`, `000001` and
      Forbidden City report RAM bytes, per-frame uploads and complete images
      including readback. See `docs/performance-interactive.md`.
- [x] Retain off-screen pages until another page needs their allocation. The
      fully resident `vss` zoom-away/return run needs zero uploads. Draw only
      pages selected for the current view, including both transparency layers.
- [x] Complete budget-limited stills using incremental opaque/depth and
      translucent passes. `000001` at 720p and 512 MiB finishes all 2,744
      wanted pages with 121 resident. The window yields between page builds
      and shows progress while the full-detail image is being rendered.
- [x] Check the glass/air/ice/stone sightline in both resident and streamed
      images. Address fallback glass alpha, stained panes and the window's
      straight-alpha blit. Record fixture timings in `docs/performance-interactive.md`.
- [x] Preview fix (2026-12-05): keep requesting frames while pages load;
      connect budgeted residency WBOIT and rebuild the local window. Glass/ice/
      fluid coverage, atomic admission, eviction/revisit, and layer counters
      have regressions. `四边形大宗`: 24/24 pages, 26,032 translucent triangles.
      `000002` at 512 MiB remains budget limited: 2,756/13,824 pages, 11,068
      missing; the window now distinguishes loading, ready, and budget limited.
      Verification: GPU + diagnostics workspace suite passes 1,180 tests,
      including the private `000001` attribution baseline; strict all-target
      clippy passes with the same features.

A throwaway window for watching the residency session: `C:\Users\weizh\
AppData\Local\Temp\opencode\blockscope-view\`, a standalone crate that
depends on the workspace crates by path and on `winit 0.30` +
`softbuffer 0.4`. It opens a 1280x720 window, runs a
`PageResidencySession` with a 512 MB budget (32 pages per frame), and
blits every readback to the window. Left-drag orbits, wheel zooms,
Space pauses, R resets to auto-fit, Esc quits. The title bar shows
resident / wanted, missing, occluded, select and mesh microseconds,
recomputes, host cache MB, and a frame counter.

```text
cd C:\Users\weizh\AppData\Local\Temp\opencode\blockscope-view
cargo run --release -- <file.litematic> <client.jar> [--budget MB] [--zoom f] [--target x,y,z]
```

It lives outside git on purpose: the engine's "no winit, no GUI viewer"
boundary stands, and this is a client of the public API with the same
standing as the bench. Spec: `tasks/debug-view-spec.md` (recorded for
the design, not as a commitment to ship anything). If the temp
directory is cleared, recreate from the spec; the whole thing is one
`main.rs` and a `Cargo.toml`.

- [x] Add a `--frames N` smoke flag so a
      scripted run can open, render N frames, and exit with the title
      counters on stdout.

### What the window found (2026-12-04)

Three defects, one in the window and two in the engine. The window's was
its own: softbuffer wants one `u32` per pixel holding `0x00RRGGBB` as a
number, and the blit packed the RGBA bytes in order, so every red block
rendered blue. Fixed there with a `pack_xrgb` function and two unit
tests.

The engine's two were in `compact.wgsl` and `instanced.wgsl`, so both
interactive GPU paths were affected while the offline GPU and CPU paths
were not. A textured cutout quad is the only thing that exposes either,
and no test drew one. Fixed in `354c910` with a parity test over eight
cameras and a constant guard; details under "Two shader defects found
through the debug window" in `docs/performance-interactive.md`.

- [ ] Follow-up: the debug window was built before these fixes and its
      README-level instructions in `tasks/debug-view-spec.md` do not
      mention the R/B lesson. Worth a line in the spec's non-goals:
      a blit to a window is a format conversion, not a copy.

- [ ] Follow-up: `quad.shade` is ignored by the fallback encoder
      (`instance.rs`), so a model with `"shade": false` that lands on
      the fallback is shaded where the CPU leaves it at 1.0. Found by
      the same audit; not yet fixed.

- [ ] Follow-up: the occlusion graph's opaque-cube predicate uses
      `ColorBlockCatalog`, not the session's material snapshot
      (`cull.rs`). A page face of hoppers, repeaters, pistons or
      lanterns closes in the graph while the jar renders them as partial
      models, so pages behind it are never meshed. Affects both
      interactive paths.

- [ ] Follow-up: the fallback encoder quantizes the normal to two bits
      per axis for backface culling, so a diagonal normal can be culled
      with the wrong sign. The CPU uses the true normal.

- [ ] Documented, not fixed: the residency path draws no entity geometry
  (`PageMesher` does not read `region.entities`). Entity geometry remains deferred in
  `tasks/3d-engine-mvp-plan.md` and
  `tasks/interactive-framerate-layers-spec.md`, but a user looking at a
  scene through the window still sees no mobs, with no hint in
  the title bar. Translucency was separately fixed on 2026-12-05.
  - [x] **Residency translucent layer** (spec drafted 2026-12-04):
        `tasks/residency-translucent-layer-spec.md`. Measured on
        `四边形大宗`: 13,016 translucent quads (26,032 triangles, 7.3
        percent of the mesh) were drawn by the CPU path and dropped by
        the former residency path, which removed a red glass wall, a white
        glass panel, and the glass structure at the front. The frame
        session already has the machinery (`targets::create` builds the
        WBOIT pair, `compact_wboit_pipelines`, and
        `draw_compact_regions_wboit`), and the residency session already
        calls `targets::create`; these WBOIT targets are now used. Compact and
        fallback translucent records share the page budget and host cache,
        and the window title reports translucent triangle counts.
        - [ ] Follow-up: strict real-scene CPU coverage parity (0 missing,
              2 extra opaque edge pixels measured), and the complete
              before/after performance matrix from the spec.

Study: `tasks/page-impostor-feasibility.md`

`000001` is vertex-bound at 6.6 to 500 quads per screen pixel, so FSR-style
upscaling does not address it (recorded under "`000001`: what the images
show" in `docs/performance-interactive.md`). A page impostor (bake a
page's geometry once per view direction into a small texture, draw one
quad) cuts 49,000 quads to 1 per page and fits the card at 64x64 per
slice. It changes the image, so it is a product decision before it is an
engineering one.

- [ ] Maintainer decision: may the interactive preview show far pages as
      baked textures while the offline render never does?
- [ ] Prerequisite: a hollow private litematic with doors and windows.
      `000001`, `000003`, and `四边形大宗` cannot show detail loss: the
      first two are solid, the third renders in 1 ms and is repeating
      layers. `四边形大宗` did settle a different question: occlusion is
      inert on it at every cell size down to 2 (0%, 0%, 0%, 7% closed),
      so a finer occlusion graph is retired as a direction.
      `test-No2/故宫.litematic` is a 477-million-block world, not a
      building; too large to inspect a door in, and it raised two
      production issues of its own (below).

## The Forbidden City world: two costs the one-region fixtures hid

`test-No2/故宫.litematic`: 122 regions, 477M blocks, 729,088 pages.
Occlusion works on it (8,661 pages rejected at zoom 1); the residency
path holds a camera on it. What it exposed is cost, not correctness.
Rows in `docs/performance-interactive.md` under the world's section.

Staged timing (`parseMaterialsMs`, `mesherMs`, `sessionNewMs` in the
bench; `residency_select_us`, `residency_mesh_us`, `residency_upload_us`
in `RenderStatistics`) split the costs:

| Stage | Time |
| --- | ---: |
| parse + materials | 11.1 s |
| `PageMesher::new` | 8.8 s |
| `PageGraph::new` + arenas | 11.5 s |
| per frame: `desired_pages` over 253k pages | **2,800 ms** |
| per frame: mesh 32 pages | 20 ms |
| per frame: upload | 3 ms |

- [x] Measure where the time goes. Done; the per-frame cost is page
      selection, not meshing. The earlier guess that `PageGrid::fill`
      was 88 ms per page was wrong: meshing is 0.6 ms per page here.
- [x] **Selection cache**: `desired_pages` ran the frustum test three
      times per page and sorted 244,721 pages every frame; on a still
      camera the result was identical every frame. The selection is now
      cached against the derived camera and the auto-fit flag, with the
      membership set and the cull, and `missing_pages` is one invariant.
      Spec: `tasks/residency-selection-cache-spec.md`, plan:
      `tasks/residency-selection-cache-plan.md`.
      - [x] Task 1: `residency_select.rs`, `Selection::compute` as a
            verbatim move; four equivalence tests against the old body.
            Found: `pages` is keyed by origin, so the set holds origins.
      - [x] Task 2: `SelectionCache` hit/miss; `Camera: PartialEq`;
            eleven unit tests, seven of them on the cache.
      - [x] Task 3: session wiring; `Arc<PageCull>`; the invariant;
            `selectionRecomputes`; `desired_pages` deleted. 49 GPU
            tests unchanged.
      - [x] Task 4: three `gpu_page_residency_selection_*` tests;
            `open_scattered` passes `pages_per_frame = count`. 52 GPU
            tests.
      - [x] Task 5: Forbidden City row, same command both sides. Still
            frame select 2,870 ms to 0.01 ms (criterion was under 1);
            six-frame `loadMs` 17.5 s to 3.0 s; `000003` 836 to 688 ms
            and `000001` 1,644 to 1,843 ms, both with one recompute.
      - [ ] Follow-up: the load loop's scan over `desired` (244,721
            `contains_key` lookups, 5 to 12 ms) is outside `select_us`
            and unmeasured on a converged frame. Skip it when the
            selection was a hit and the resident set did not change.
      - [x] Split `residency.rs` below 800 lines while connecting translucency:
            cached pages/allocation, frame drawing, WBOIT, and setup now have
            separate modules.
- [ ] Boot cost before the first frame, 31 s. Three parts, each a
      separate decision: parse (11 s, inherent to a 40 MB litematic),
      `PageMesher::new` (9 s, `SceneBlockView`'s `BTreeSet` of 729k pages
      and `PaletteTables` over 122 regions), `PageGraph::new` (11.5 s,
      one pass over 477M blocks). The graph could be built off the
      frame thread while the first pages load; the page index could be
      a sorted `Vec` instead of a `BTreeSet`. Neither helps a still
      camera; both help time-to-first-frame.
- [ ] Finer occlusion graph at 8 blocks: 3 to 10 percent closed on this
      scene, 29 times the absolute count. Worth a slice only after the
      selection cache, because a 2.8 s frame is not saved by culling
      7 percent more of it.
- [ ] Spike: one `000001` page baked into 64x64 with the existing compact
      pipeline, drawn back as a textured quad, pixel-compared with the
      geometry render; then the camera turned 5 degrees without re-baking.
- [ ] If the spike passes: spec, plan, and a distance rule (impostor
      when a page's blocks project below the texel size; geometry nearer).

## Cost-attribution diagnostic: where `000001`'s interactive cost lives

Spec: `tasks/cost-attribution-diagnostic-spec.md` (revision 4).
Plan: `tasks/cost-attribution-diagnostic-plan.md`.

CPU only, behind a new `diagnostics` cargo feature, no renderer behaviour
change. Twelve hypotheses, each with the measurement that kills it. The
drop-reason waterfall (section 3) and the granularity ladder (section 2) are
the two tables that decide the next slice.

- [x] Task 1: `diagnostics` feature and `visibility/` scaffold; three feature
      combinations compile, no `pub` item outside the feature.
- [x] Task 2: `Cell` with its 24-byte layout pin, occluder grid in
      `Cell::flags`; move `opaque_full_cube_predicate` out of `cull.rs` as
      `pub(crate)`.
- [x] Task 3: coverage buffer and the visibility test, gated by the oracle.
      The gate fired once: the buffer extent came from one block's corners
      instead of the grid's AABB, which made a 6^3 scene's buffer 2x2 cells and
      produced a lattice-independent false-cull count. Fixed; the error now
      shrinks with lattice density and is zero at `CoverageOptions::VALIDATED`.
      Two spec claims were corrected with it: the conservativeness argument and
      the monotonicity invariant.
- [x] Task 4: `f64` reference and the wrong-cull differential. Zero wrong culls;
      agreement 216/216 and 19200/19200; band 66/63/48; the long box took the
      scaled EPS branch at 0.001200.
- [x] Checkpoint: foundation. Zero false culls at `CoverageOptions::VALIDATED`;
      one coarse false cull pinned as a known error; no monotonicity asserted;
      `f32` never hides what `f64` keeps; 53 GPU tests unchanged; three feature
      combinations compile.
- [x] Task 5: attribution tables; counters and face groups; loud overflow.
      Per-layer sums equal `MeshStatistics` exactly and the face-group total
      equals `statistics.quads`. A lone stone block keeps all six boundary
      faces. Both overflow guards panic rather than saturate.
- [x] Task 6: granularity ladder and drop-reason waterfall (sections 2, 3),
      with a minimal runnable example. On `000001` occlusion drops 91.2 percent
      of the quads and 4.57 percent are submitted. The ladder shows region at
      45.8M quads and 3.23 GB (does not fit), page at 10.8M, block at 4.0M with
      2,144,890 draw calls. Two defects found and fixed: quads attributed
      outside the grid, and a ladder that summed visible blocks instead of kept
      units.
- [x] Task 7: depth distribution (three labelled sequences) and per-page waste
      (three independent quantities). The first version bucketed world X and was
      corrected: at yaw 45 / elevation 30 world X is not the view direction.
      Camera-space depth is front-loaded, 1,327,627 visible quads at -67.91 down
      to zero beyond 90.55, so occlusion is a real lever but the visible set is
      not a thin shell. Sparse pages are not the problem, 9 of 881; the 2.7x
      over-submission at page granularity is whole-page submission. Percentile
      populations are stated, the 2.15 GB slack is allocator cost rather than
      reclaimable memory, and exit codes 0/1 are explicit and tested.
- [x] Checkpoint: measurement core, closed 2026-12-05. The two decisive tables
      print on `000001`; attribution matches `MeshStatistics`; H2/H3/H5/H8/H9 all
      have numbers; the attribution deviation is measured at -0.164% and recorded;
      depth is camera-space; percentile populations are stated; exit codes are
      0 or 1 and tested.
      Boundary carried into T8: the ladder's 2.69x is a submitted-quad ratio
      between page and block granularity, not a memory amplification factor, and
      T8 must not reinterpret it.
- [x] Task 8: record classes and bytes (section 6). Production `qualify` and
      the approximation differ by 11 compact quads of 87,884,623 and 660 bytes,
      in the documented direction. The planned "not applicable without --jar"
      clause is falsified: the colour catalogue produces 1,248,382 arena
      fallback quads. Submitted bytes are a bracket, not a figure, because Cell
      cannot split a quad's class from its face group. Two cross-section checks
      added and passing.
- [x] Task 9: pyramid with three independent visual rules and the strict
      `all-children-opaque` occluder rule. On `000001` coarse occluders are
      **zero at every level**: no 2^3 window of a random 23,815-state mix with
      15.4 percent unknown blocks closes. The mesh does collapse 8x per level,
      87.9M to 11.7M, 1.44M, 154k quads. The three rules spread 5.4 percent at
      level 1 and under 9 percent at levels 2 and 3, so no rule is declared the
      winner.
- [x] Task 10: memory accounting and staged timings (section 8). Logical
      capacity uses `capacity()`, process current and peak are separate, the cap
      is a cell allocation budget (384 MiB at the default) that bounds the `Cell`
      array only, and an unsupported platform prints `unavailable`. The
      accounting found a real defect: the ladder's block rung allocated a
      per-block map of about 9.4M entries; the process peak fell from 3.07 GB to
      687 MB and the peak-to-own-arrays ratio from 13.29x to 2.97x.
- [x] Task 11: census and predicate sensitivity (sections 1, 9). The census
      reproduces 0 of 2,744 walls and the production `PageGraph` agrees from a
      separate implementation. Sensitivity: cutout takes submitted quads from
      4,019,408 to 2,869,430 (-28.6%); translucent adds only 12,881 more, so the
      headroom is a cutout effect. Both relaxations are labelled counterfactual.
      The production row reproduces the ladder's block rung exactly.
- [ ] Checkpoint: all sections. Ten sections print for three cameras.
- [x] Task 12: production parity (section 10). **PASS WITH DOCUMENTED
      DEVIATION.** Record class: FP 11 of 87,884,623, FN 0, rule HOLDS; the same
      11 task 8 saw, reproduced per decision. Face group: 42 decisions, 0
      differences, HOLDS. Visibility: FP 1,198 of 2,744 marked `NOT COMPARABLE -
      GRANULARITY MISMATCH`, not a parity gate, and no claim that production
      visibility parity passes. Branch probes: 8 of 8, with stairs/slabs/fences
      rendering opaque without being occluders. The report path is verified at
      run time to use production `qualify` (80,972,247 compact quads both), and
      an independent parity proof for that path is recorded as not applicable.
- [ ] Task 13: example completion, docs rows, and this list.
- [ ] Checkpoint: complete. Full gate green; every hypothesis has a number.
- [x] Resolved: the `diagnostics` cargo feature was chosen over the env-gated
      unit-test route, so the crate's default public API stays unchanged and the
      diagnostic gets flags and structured output.

## GPU geometry-cost calibration: what the GPU actually pays

Spec: `tasks/gpu-geometry-cost-calibration-spec.md` (revision 2).
Plan: `tasks/gpu-geometry-cost-calibration-plan.md`.

Independent of the diagnostic and parallelisable with all of it. Measured
ranges at each scale, never a single coefficient.

- [ ] Task 1: GPU timestamps in `PageResidencySession`; the session reports
      CPU stage times only today.
- [ ] Task 2: draw-call counter in the residency statistics.
- [ ] Checkpoint: prerequisites. Both fields populate; no image changed.
- [ ] Task 3: draw-call probe as a `#[cfg(test)]` unit test in
      `gpu/draw_probe.rs`. It cannot live in `tests/`: an integration test is a
      separate crate and cannot reach `pub(super)` `shared_context()`.
- [ ] Task 4: bench columns for the budget and resolution sweeps.
- [ ] Checkpoint: instrumentation. `just check-gpu` green.
- [ ] Task 5: run A, B, C, D and the `000003` control; record the rows with
      their commands.
- [ ] Checkpoint: complete. "Vertex-bound" is measured, not asserted.
- [ ] Open: is a host with a larger card available? Without one, everything
      above about 9.4M submitted quads stays unmeasured.

## Residency CPU-path attribution, 2026-12-06

Measurement only; no rendering algorithm changed. Instrumentation is opt-in
(`BLOCKSCOPE_RESIDENCY_TRACE=1` counters in `residency_stream.rs`,
`residency_depth.rs`, `residency_frame.rs`; `BLOCKSCOPE_RESIDENCY_PROBES=0`
bypasses the depth probes; `gpu/upload_probe.rs` is an `#[ignore]`d unit test
pricing transfers). Render-crate GPU suite and strict all-target clippy pass.

`000001`, 1280x720, supersample one, 60 samples, GPU timestamps on:

| Component | p50 | Share of 207.6 ms |
| --- | --- | --- |
| CPU staging memcpy into wgpu staging | 105.7 ms | 50.9% |
| Depth probes, 13 per frame | 32.9 ms | 15.9% |
| - of which waiting for the GPU queue | 25.8 ms | 12.4% |
| - of which CPU tile reduction | 6.8 ms | 3.3% |
| Backlog blocking waits (22) | 15.7 ms | 7.5% |
| Cache promotion upload | 15.1 ms | 7.3% |
| Draw encode and submit (105 flushes) | 14.4 ms | 6.9% |
| Resident opaque submission | 1.2 ms | 0.6% |
| Selection and draw list | 0.7 ms | 0.3% |

- The staging rate is 1.06 GiB in 105.7 ms (about 9.3 GiB/s), matching the
  isolated probe's 9.08 GiB/s for the same 8 MiB window pattern. The isolated
  probe attributes 103.8 of 110.1 ms per GiB to the CPU copy, so the transfer
  is copy-bound rather than PCIe-bound. It cannot price pure PCIe, because the
  copy and the DMA overlap.
- A single 720p depth readback costs 0.376 ms in isolation, so the 13 probes'
  payload is about 4.9 ms of the 32.9 ms. The first probe alone is about
  17.3 ms: it waits for the resident draws and this frame's promotion uploads.
- Visibility is already consumed before upload for 11 of 12 depth bands:
  6.30 GB candidate, 4.74 GB rejected by probes, 781 MB staged. Band 0 stages
  205 MB (28% of staged bytes) with only resident-depth knowledge.
- Probes off: 612.3 ms and 3.99 GiB per frame. That run also loses the cold
  hints, so nothing is evicted or promoted (`cacheUploadUs` 0, 214 resident
  against 223); it is an upper bound for streaming everything, not a clean
  probe-cost A/B.
- Cross-process variance is about 9% (uninstrumented 226.3 ms against
  instrumented 207.6 ms), so instrumentation overhead is below the noise and
  the two runs cannot be differenced.

- [ ] Next measurement, still no production change: price `copy_buffer_to_buffer`
      from an already-mapped `MAP_WRITE` source, and multi-threaded staging into
      several windows, in `upload_probe.rs`. The first decides whether the
      105.7 ms CPU copy can be removed by keeping RAM geometry in GPU-visible
      host memory; the second decides whether it can be cut by parallel copies.
      **Measured 2026-12-06, 1 GiB per run, 8 MiB windows, 5 repeats, every
      row byte-verified:**
      - Reference `write_buffer_with`, one thread: total p50 114.8 ms, CPU
        staging copy 106.3 ms, 8.71 GiB/s.
      - Route A, host-visible `MAP_WRITE` chunks plus `copy_buffer_to_buffer`:
        total p50 88.9 ms, CPU encode 8.4 ms, GPU copy wait 81.5 ms,
        11.25 GiB/s. Chunk size (32 or 128 MiB) does not matter; `unmap` is
        5-30 us; one-time fill is 101-115 ms per GiB; `max_buffer_size` is
        4 GiB. The 12.9 GiB/s copy is at PCIe 3.0 x16 saturation, so route A
        removes the CPU copy but leaves a link floor of about 80 ms per GiB.
      - Route B, parallel staging: 1 thread 156.6 ms, 2 threads 176.8 ms with
        115-192 ms spread, 4 threads 107.5 ms, 6 threads 104.2 ms. Aggregate
        CPU copy time grows from 148 ms to 520 ms, and the best route B row is
        only 9% faster than the single-threaded reference. The one-thread row
        is 36% slower than the reference for identical work, so route B's
        absolute numbers are not comparable and its scaling is unreliable.
      - Neither route is a frame time. Route A's benefit depends on the copy
        overlapping the draws, which the 13 depth probes currently prevent
        across bands.
      - **Overlap probe (`gpu/overlap_probe.rs`, 2026-12-06):** on this card a
        host-to-device copy does **not** overlap a draw. 1 GiB copy plus a
        calibrated draw workload, five repeats, three submission structures:
        `O` from wall clock is 0.055 / -0.054 / 0.001 and from GPU timestamps
        0.043 / -0.039 / -0.015. The GPU intervals are additive: copy 80.7 ms
        plus draw 13.2 ms equals the interleaved 93.4 ms. `batch8` lowers the
        copy from 81.4 to 80.1 ms and CPU encode from 4.0 to 0.9 ms, while
        `batch1_split` raises CPU encode to 19.4 ms. Encoder-level
        `write_timestamp` returns zeros on this D3D12 configuration; pass-level
        markers work (period 1 ns).
      - Route A therefore does not change the GPU timeline: the same copies and
        draws stay serialized. It only removes CPU work (staging memcpy, the
        staging-backlog waits, most of the encode time). Its frame gain is the
        part of that CPU time currently on the critical path, which is not
        measured yet: the opaque streaming phase costs 119 ms for 781 MB
        (152 ms per GiB) against a 106 ms per GiB CPU rate and an 80 ms per GiB
        GPU rate, so the phase also carries serialization that route A would
        remove.
- [ ] Decide route A with one more measurement, still without touching the
      production path's behaviour: per-segment GPU timestamps inside the
      streaming loop (copy segment against draw segment) next to the CPU wall,
      so the CPU staging time on the critical path can be separated from the
      part that already overlaps GPU work.
      **Measured 2026-12-06** (`gpu/residency_segments.rs`, pass-level markers,
      one flush in eight, no wait inserted, read outside the frame):
      - Instrumentation cost is not detectable: probes on 196.97 ms against
        207.6 ms without segments, probes off 622.4 ms against 612.3 ms.
      - Per sampled opaque flush: CPU staging 845 us, CPU encode 84 us, GPU
        `begin` to `mid` (copy plus submit latency) 712 us, GPU `mid` to `end`
        (draw) 431 us, 7.43 MB. The GPU chain is 1,143 us against 929 us of
        CPU work, so the CPU is about 19% ahead and staging is **not** on the
        critical path. The probes-off run agrees: 1,258 us GPU against
        1,040 us CPU.
      - Consequence: the 105.7 ms of CPU staging overlaps GPU work and must not
        be added to the GPU chain. The frame is GPU-bound.
      - Copy is roughly half the streaming GPU chain (about 563 us of 1,143 us
        at the measured 12.9 GiB/s), draw about 38%, submit latency the rest.
      - Route A is therefore not justified by measurement: it removes CPU work
        that is already off the critical path.
- [ ] Priorities after the segment measurement: reduce transferred bytes
      first (copy is about 44% of the frame at 12.9 GiB/s, so every MB is
      about 0.0756 ms), then cut submission and wait overhead (backlog waits
      14.4 ms, encode 11.1 ms, about 150 us of submit latency per flush),
      then reduce draw work. Larger submission batches lowered both copy time
      and CPU encode in the overlap probe.
      **Submission and wait parameter sweep, 2026-12-06** (`BLOCKSCOPE_STREAM_WINDOWS`,
      `BLOCKSCOPE_STREAM_BACKLOG_MB`, fixed 128 MiB in-flight cap; the page
      budget still pays for one window, so residency, upload bytes and the
      image are unchanged). Nine configurations plus two repeats of the two
      best, 60 samples each, every PNG byte-identical
      (`2922F58C6D6E613EDB1A1EC529553924B2F85AFD4CA321D36576F13081147613`),
      upload bytes 1,060,599,604 and 20,149,455 quads in every run:
      - Batching **hurts** in production: 1/4/8/16 windows at the current
        32 MiB threshold give 208.2 / 232.1 / 246.7 / 254.6 ms p50. Encode time
        falls (12.8 to 6.3 ms) but every synchronization point drains a larger
        queue: probe GPU wait rises 26.3 to 33.4 ms and backlog waits 15.5 to
        53.6 ms.
      - The best configuration is the smallest batch with the largest
        threshold: 1 window, 128 MiB, 197.3 ms p50 against 208.2 ms, with
        waits 22 to 7 and wait time 15.4 to 4.8 ms. No batch size beat it at
        128 MiB (232.8 / 221.5 / 259.9 ms).
      - Three runs each: 32 MiB p50 208.0 / 208.2 / 211.1 ms, 128 MiB
        195.0 / 197.3 / 207.9 ms, so all three 128 MiB runs beat all three
        32 MiB runs, but the 128 MiB range (13 ms) is wider than the 32 MiB
        range (3 ms). Median gain is 10.9 ms p50 and 11.0 ms p95.
      - Cost: observed in-flight staging grows from 41.8 MB to 135.1 MB, one
        batch over the 128 MiB cap. That is host memory, not device memory.
      - Fence-based flow control is not worth its complexity now: at the best
        configuration the remaining blocking waits are 4.8 ms, about 2.5% of
        the frame. The larger synchronization cost is the 13 depth-probe
        drains at 27.9 ms, which fence flow control cannot reach.
- [ ] Maintainer decision: should the 128 MiB backlog threshold become the
      default? It is a parameter change with a measured 5% p50 gain on
      `000001`, a wider run-to-run range, and a deeper GPU queue that may
      matter for interactive latency.
- [x] Depth band sweep (`BLOCKSCOPE_RESIDENCY_DEPTH_BANDS`), 2 to 24 bands,
      results in `docs/depth-bands-sweep-results.md`.
      - 16 bands is the optimum in the sweep: 176.2 ms p50 against 192.0 ms at
        12 bands in the same run, and a median of 176.2 ms against 185.5 ms
        over three alternating runs each. 24 bands is worse (207.1 ms).
      - The trade is consistent: 12 to 16 bands spends 3.5 ms more on probes
        and saves 82 MB of upload; 16 to 24 bands spends 14.9 ms more and saves
        only 62 MB.
      - 16 bands is byte-identical to the 12-band default
        (`2922F58C...`). The 2 to 8 band images differ from it at one pixel of
        921,600 by one channel level, so the depth-tile culling is conservative
        to within one pixel and one level.
      - The 16-band advantage is 9.3 ms of median, about 5%, and one of the
        three 16-band runs (210.1 ms) was worse than every 12-band run.
- [x] Both defaults changed on 2026-12-06, as the maintainer approved:
      `DEPTH_BANDS` 12 to 16 and the stream backlog threshold 32 MiB to
      128 MiB. Both env knobs stay as diagnostic switches. Workspace format
      check, strict all-target clippy and the render GPU suite pass.
      - Combined verification in one measurement set, three alternating runs
        each: baseline (12 bands, 32 MiB) median 189.9 ms p50 and 217.1 ms
        p95; combination (16 bands, 128 MiB) median 185.8 ms p50 and 204.3 ms
        p95. Both export the same PNG hash.
      - The combined median gain is 4.1 ms, smaller than the sum of the two
        levers measured separately (10.9 and 9.3 ms). The p95 gain is 12.9 ms.
        Every deterministic counter favours the combination: 82 MB less upload,
        waits 22 to 6 (14.4 to 3.4 ms), flushes 105 to 104.
      - The same configuration drifted 9.6 ms between measurement sets, so the
        4.1 ms median difference is smaller than the set-to-set drift.
- [x] Block-level visibility diagnostic (`gpu/block_visibility.rs`, spec
      `tasks/block-visibility-diagnostic-spec.md`, plan
      `tasks/block-visibility-diagnostic-plan.md`). 36 cameras, 12 yaw values
      at three elevations, 64 blocks sampled per page, results in
      `docs/block-visibility-results.md`. Diagnostic cost p50 15.3 ms, p95
      24.9 ms per frame.
      - Streamed bands keep 63.3% of their quads: a **1.58x** reduction, not the
        5.2x the synthetic probe assumed.
      - Resident pages keep 35.6% (2.81x), but they are drawn first with
        nothing in front of them, so that ratio needs a reordering or the
        previous frame's tiles to be usable.
      - Band 0 keeps 99.6%: the nearest band cannot be culled.
      - Net estimate for the streamed path: about 10 ms of a 197 ms frame after
        compaction, the 12 band passes and the unmeasured page-origin cost.
- [ ] Decide whether the GPU cull and compaction work proceeds. The measured
      ratio is 1.58x on the streamed path, so the conservative variant's payoff
      is roughly 5% of the frame, not the 30% the synthetic probe suggested.
      The other open questions in `tasks/gpu-cull-compaction-spec.md` stay
      undecided until this is settled.
- [ ] Next single-variable sweep, if approved: `DEPTH_BANDS` (12 today)
      against the 128 MiB threshold. Each band costs one queue drain of about
      2.1 ms, so fewer bands trade culling for fewer drains; upload bytes must
      be recorded because they will rise.
- [ ] Compute and draw-call pricing, measured 2026-12-06 (`gpu/draw_call_probe.rs`,
      `gpu/compute_probe.rs`, both measurement-only):
      - A plain draw call costs 0.077 us of GPU time and about 0.087 us of CPU
        encoding at 10^6 draws; re-setting a dynamic-offset bind group before
        every draw costs 0.204 us GPU and 0.214 us CPU. The block-granularity
        ladder's 2,144,890 draw calls would therefore need 165-438 ms of GPU
        time and 187-459 ms of CPU encoding to replace about 76 ms of drawing,
        so block granularity is only viable as compute culling plus compaction
        into a few indirect draws.
      - Compute expansion of 16-byte source records into 32-byte records costs
        18.47 ms per GiB of output (54.1 GiB/s, five repeats, kernel verified
        against Rust). Copying the same output costs 77 ms per GiB, so
        expansion is about four times cheaper per output byte even before a
        realistic unpacking kernel is priced. Device limits: `max_buffer_size`
        4 GiB, `max_storage_buffer_binding_size` about 2 GiB,
        `max_compute_workgroups_per_dimension` 65,535.
      - The expansion figure is an upper bound on throughput: the kernel is
        trivial arithmetic. A real kernel that decodes packed fields will be
        slower, and the gain depends on the compression ratio, which is
        unmeasured. The 92-byte fallback records are the largest opportunity.
      - Full compressed residency does not obviously fit: 87.9M quads at 16
        bytes is about 1.41 GB before the expanded arena, against a 1.35 GiB
        budget.
- [ ] GPU execution time is still not separated from queue starvation: the
      frame's GPU markers (191.1 of 207.6 ms) include starvation. Timestamps
      around the copy and draw segments, or a resident-only control, are needed
      before any GPU-side occlusion design is costed.

## Code review (2026-12-06)

Full-project review. Fixed in this pass (details in `CHANGELOG.md` and git
history): the state layout's un-rebased side offsets, the missing item texture
offset, the crates.io publish list, the supervisor handshake/reaping/shutdown
responses, the case-sensitive video classification, the view-render panic that
aborted `serve`, `PageMesher` option validation, the item transformation order,
the text alignment width, the camera-centre precision bound, the multi-view
encoding mismatch, the bound-entity material data version, the bind-entity up
and chest UVs, video temp sweeping and encode timeouts, xtask option validation
and temp directories, the committed benchmark image, and the missing GPU CI job.

Still open:

- [ ] Split the files over the 800-line limit in `AGENTS.md` (`gpu/frame.rs`,
      `gpu/backend.rs`, `entity/catalog.rs`, `gpu/compact.rs`, `gpu/cull.rs`,
      `cli/serve.rs`, `visibility/pyramid.rs`, `gpu/state_table.rs`,
      `visibility/coverage.rs`, `mesh/builder.rs`). Structural only; keep it as
      a separate change so a behaviour fix is never mixed with a move.
      Rechecked 2026-12-07: 21 of 364 tracked Rust files exceed the limit
      (17 under `src`, four tests/examples). Largest: `render/tests/gpu.rs`
      2,474 lines, `cli/examples/cost_attribution.rs` 2,415,
      `gpu/frame.rs` 2,282, `gpu/backend.rs` 1,673, `entity/catalog.rs` 1,494.
      `cargo xtask check` and strict all-target GPU Clippy pass. The full gate
      required running outside the sandbox: Windows `sleeping_child` uses
      `ping`, which exits immediately with an IP driver error in the sandbox.
      The current gate checks Rust formatting, Clippy, entity versions and tests;
      it does not enforce file length or run Prettier on Markdown/JSON/YAML.
- [ ] `entity-mesh/src/snapshot.rs`: `root_transform` omits vanilla's X mirror
      while `face_u` compensates only on North/South. Confirm against a vanilla
      reference render before changing it; a blind change mirrors every entity
      world-wide and no local test can catch it.
- [ ] `material/src/model.rs`: the review claims the four chest side faces run v
      upside-down against 26.3 `ModelPart.Cube`, but flipping them changes the
      `textured-materials.png` golden and there is no local vanilla render to
      confirm which order is right. Check against a client render first; a
      revert commit records the attempt.
- [x] `supervise.rs`: retain pending hash request IDs and answer them before
      `bye`, including when the workers exit before hashing completes.
- [ ] Optional items: `state_table.rs` `fallback_bytes` counts translucent quads
      its comment says it skips; `backend.rs` leaves a readback buffer
      map-pending on early returns; `frame.rs` counts regions with no state runs
      as drawn; `cull.rs` lets a partially covering all-air region clear a
      whole page's wall mask; `supervise.rs` `route_key` ignores `--force-limits`;
      PNG/OBJ/PLY writes are not atomic; the worker validates
      options after parsing and has no panic barrier.

## Bug audit (2026-12-07)

Focused review of service lifecycle, option arithmetic and output naming.
The initial read-only audit passed the existing `serve` and `supervise`
integration suites (26 tests), but the following missing cases reproduced.
Remediation is authorized: implement the five fixes, retain regression tests
that failed before the fixes, then run `cargo xtask check`, the workspace build,
strict GPU Clippy and the GPU-enabled workspace test suite. Implementation and
focused regression checks are complete. Full validation passed:
`cargo xtask check`, `cargo build --workspace`, strict all-target GPU Clippy,
and the GPU-enabled workspace test suite. GPU adapter verification confirms
hardware execution on an NVIDIA GeForce GTX 1650 SUPER (DXGI, not software).
Real-file and real-jar opt-in tests retain their existing ignored status.

Added 13 tests: nine integration regressions and four lifecycle/limit unit
tests. The original failures were observed before fixing them; a mutation that
restores late-hash duplicate responses also fails the new regression. Shared
shutdown cleanup covers explicit shutdown, stdin EOF and worker restart failure;
exit waits for stdout results even when the OS child has already exited.
Moved the existing process/stdio helpers unchanged into `supervise/process.rs`
so `supervise.rs` is below 800 lines. Protocol and bilingual user/changelog
documentation describe the corrected behavior. The old protocol explicitly
permitted duplicate yaw overwrites; this authorized change now rejects them.

- [x] P1: `supervise.rs` handles one worker's `WorkerClosed` during shutdown
      by failing every worker's busy job. With two workers, one idle and one
      rendering a 2048x2048 CPU frame with a supplied input hash, the active
      job receives `SHUTDOWN` and then success for the same ID (three of three
      runs). Fail only the exiting worker's unresolved job and track terminal
      responses so each accepted ID is answered once.
- [x] P1: shutdown exits when all workers exit even if input hashing is still
      pending. A valid raw NBT fixture with a 16 MiB metadata byte array renders
      successfully through `serve`, but sending it to `supervise` immediately
      followed by shutdown produces only `hello` and `bye`, with no result
      (three of three runs). This confirms the pending-hash issue above.
- [x] P2: `supervise --timeout 18446744073709551615` accepts the option, then
      panics in dispatch when adding the duration to `Instant` for a render
      request (debug exit 101). Validate image/video timeouts before spawning
      workers and use checked deadline arithmetic.
- [x] P2: `supervise --memory 17592186044416` panics at MiB-to-byte multiplication
      in debug (exit 101); the unchecked multiplication wraps to zero in release.
      Reject values that cannot be represented in bytes using checked arithmetic.
- [x] P3: a successful `serve` request with `views: [45, 45]` reports two image
      outputs pointing to the same `{id}-45.png`; only one file remains. CLI
      multi-view naming uses the same angle-only scheme. Reject duplicate
      parsed angles, deduplicate explicitly, or include a view index in names.

## Offline render performance investigation (2026-12-08)

- [x] Measure and reject row-wise page filling with hoisted row/palette work.
      Preserve negative/clipped pages, overlapping regions and later-air priority;
      candidate passes 101 focused tests, Clippy, rustfmt and GPU release build.
      Four in-memory cases show local median gains, but four real CLI controls
      have overlapping end-to-end ranges and no consistent win.
      One final original-scene capture is 26.3010 s / 937.3 MiB with identical PNG
      and counters; the prior 25.1145 s was not a same-window control. Restore
      scalar filling and remove temporary source tests rather than keeping an
      unproven whole-workload optimization. Record evidence under
      `out/perf-remaining-20261227-181417/` and both performance pages.

- [x] Audit the 86-second observation against same-window bounded old/new
      controls, single-thread confirmation, pixel-heavy work, real forced spill
      and sampler on/off. Correct historical attribution: 53.8% of the CLI
      increase is unreported residual, not a measured pre-worker phase.
      No stable threefold regression reproduced; full-size-specific and extra
      CPU overhead remain unexcluded, with historical setup/load traces absent.
      All 66 initial bounded commands succeed and rendered pairs preserve PNG hashes.
      Close the attribution gap with opt-in CLI preparation timers; no rendering
      algorithm/worker change. After 18 targeted CLI tests, Clippy, rustfmt and
      GPU release pass, capture one instrumented native run: 25.1145 s /
      938.5 MiB, identical PNG and counters. Preparation explains 2202.542 ms of
      the 2211.0 ms residual; the prior 86-second anomaly is not reproduced.
      Record evidence and historical limitations under
      `out/perf-worker-slowdown-20261227-174011/` and both performance pages.

- [x] Reuse lazy resident CPU workers across bounded streaming mesh batches,
      projection/tile passes and band/translucent replay. Share same-budget
      live pools without retaining scene data or adding Send bounds to sinks.
      Keep batch sizes, ordered results, depth math and pixel output unchanged.
      All 101 targeted tests, changed-crate Clippy, rustfmt and GPU release build
      pass. Plane mesh/render stage ranges improve; total process ranges overlap.
      Original 4K: 86.1735 s / 935.8 MiB, identical PNG and counters, no established
      full-scene speedup. Record all noisy controls and provenance under
      `out/perf-workers-20261227-171136/`; bilingual performance pages updated.

- [x] Compare Choryx's Apache-2.0 meshing implementation with current hot paths.
      Prioritize an isolated persistent-worker experiment over more depth-math
      changes; bounded worker-local grid reuse and row decoding are secondary
      candidates. Preserve exact coordinates, transparent order and bounded
      delivery. No reference code/assets imported or new speedup claimed.

- [x] Measure remaining plane-depth and translucent-replay hot spots with
      independent fixed-budget controls, including dense near/far draw orders.
      Per user choice, preserve memory and pixels: retain only the camera's
      rounded-origin memo; remove all unproven depth/cache/dispatch experiments.
      Final 72 targeted tests, Clippy, rustfmt and GPU release build pass.
      Original 4K run: 28.5210 s / 931.5 MiB, identical PNG and geometry/pixel
      counters; this does not establish an end-to-end speedup. Replay-kernel
      medians improve with nonoverlapping ranges in three axis-aligned cases.
      Record rejected variants and provenance under
      `out/perf-depth-replay-20261227-144535/`; bilingual performance pages updated.

- [x] Reject ordinary backfaces before vertex decoding in CPU projection and
      GPU translucent preparation. Preserve billboard modes, degenerate
      fallbacks, Exact/Fast layer statistics and unchanged DDA world positions.
      All 54 targeted tests, native GPU Clippy, changed-file rustfmt and the
      release GPU build pass. Forty-eight actual projection-stage controls
      preserve hashes and counters. The original 4K CPU run succeeds in
      25.3463 s / 938.5 MiB with the same PNG and triangle/cull counts.
      Record overlapping microbenchmark ranges and unrelated stage drift
      rather than attributing all wall-time movement to this change.
      Evidence: `out/perf-cull-fix-20261227-141556/`; both performance pages updated.

- [x] Investigate the residual CPU gap using isolated release probes with
      Rust 1.100.1 MSVC and matched common dependency versions. Verify
      equal-work mesh hashes, eight raster cases, three repeated kernel
      controls and the bounds-only component. Correct the historical ordinary
      sign-atlas hypothesis for current pack-first resolution. Identify
      pre-cull vertex decoding, per-sample plane depth and repeated transparent
      reprojection as optimization candidates without reverting correctness.
      Record incompatible controls, cache-memory costs and the unisolated
      mesh-stage gap in both performance pages. No product renderer changes
      or repeated full 4K renders. Evidence: `out/perf-residual-20261227-135418/`.

- [x] Restore bounded CLI/service mesh streaming for base-model overhangs.
      Preserve resolved geometry, culling, later-region air, quantized positions,
      greedy snapping, render reports and PNG parity without dropping content.
      Seven bounds unit tests, three candidate tests and 37 focused CLI tests pass;
      native GPU Clippy, changed-file rustfmt and the release build pass.
      The original 4K CPU run changes from 36.1158 s / 11385.9 MiB to
      28.2456 s / 935.3 MiB with identical triangles and PNG bytes. Reject
      boundary-page-only preprocessing for the default path after its neutral
      36.1556 s result; retain pages only for greedy snapping semantics.
      Record the alternating small-input comparison, retained/rejected attempts
      and remaining official-release gap in `docs/performance.md` and its
      Chinese counterpart. Local evidence: `out/perf-stream-fix-20261227-133815/`.

- [x] Replay the historical `000001` 4096x4096, SS1, 12-thread CPU command
      on 2026-12-27 with streamed auto, nearest filtering and the same 26.2 jar.
      Build the current workspace with Rust 1.100 MSVC, release and `gpu`.
      One serial official-v0.5.2/current pair succeeds: CLI total
      20.7656 -> 36.1158 s, mesh 4.1575 -> 13.7792 s, render
      13.4942 -> 19.7477 s, peak working set 921.1 -> 11385.9 MiB.
      The input has 32 standing oak-sign palette entries, which trigger the
      current overhang gate and disable mesh streaming. Triangle counts also
      increase by 1.36%; this single pair is not isolated attribution or a
      stable slowdown estimate. No product source is changed. Commands, input
      and binary hashes, logs, PNGs, timings and palette witnesses are retained
      in ignored `out/perf-replay-20261227-132629/`.

- [x] Compare the existing local release binary with the checksum-verified
      official v0.5.2 Windows binary on private `000001` and control `000002`.
      At 1024x1024, ss2, 12 threads and streamed meshing, `000001` auto medians
      are 19.7374 -> 19.9663 s with the 26.2 jar (3 runs), and
      16.15885 -> 16.49510 s without assets (2 runs). Both select CPU; deltas
      remain within batch variation. A separate explicit-CPU batch was 9.15%
      slower, while the `000002` control was 10.99% faster. First CPU batch
      overlapped a large-file inspection and is excluded from that comparison.
      `000001` has no entities/block entities and keeps streaming; its geometry
      and layer mix differ between versions. No production code was changed.
      Evidence: ignored `out/perf-release-compare-20261208/report.txt`,
      `results.json`, scripts, PNGs and per-run stdout/stderr.
- [x] Follow up with the supplied 4K/ss1/12-thread CPU command; see the
      2026-12-08 investigation below for measured overhead and remaining work.

## Offline CPU render follow-up (2026-12-08)

- [x] Repeat `000001` at 4096x4096, ss1, 12 threads, CPU, streamed auto,
      nearest filtering and the 26.2 jar; collect process CPU time and built-in
      project/tile/resolve timings. Six official/local pairs vary from -4.66%
      to +18.81% wall time. Same-toolchain rebuilds do not show a stable 9%
      increase in CPU computation. The original 1024/ss2 case was also repeated.
- [x] Localize a real preparation overhead: standalone materials medians rise
      by 0.54 s with original binaries and 0.75 s with matched builds. Public API
      probes on the same 23,812 states attribute most of the increase to 440
      regular-sign variants: 19.2 -> 478.9 ms median cumulative resolution.
      `build_sign_model` repeatedly probes 11 absent legacy atlas paths; ZIP
      missing-name lookup falls back across the 31,709-entry jar. Entity catalog
      initialization is only 7-9 ms; a ZIP-only upgrade does not reproduce the
      slowdown. Evidence: ignored
      `out/perf-release-compare-20261208/4k-cpu/investigation.txt` and raw logs.
- [ ] Validate an optional-sign-texture existence/miss cache scoped to the
      resource source, preserving modern fallback, old sign geometry, overlays
      and missing-texture diagnostics; add focused regressions and repeat 4K.
      The isolated cache experiment was not approved and was not executed.
      Product source/dependencies remain unchanged by this investigation.

## Projection memory and DDA capability-map review (2026-12-09)

Capability map: `tasks/projection-memory-and-dda-capability-map.md`

- [x] Review module boundaries against the current renderer and local Forbidden
      City logs; confirm the triangle counts and 24-byte internal pixel buffers.
      Existing streaming/table and forced translucent-spill parity tests pass
      (3 focused tests). The 2026-12-09 review left the proposed map unchanged.
- [x] Clarify the row-band delivery scope: PNG/CLI band sink versus full-frame
      `RenderOutput` consumers, including the remaining output-buffer memory.
- [x] Define DDA coverage for entities, block entities and sign text; state
      explicit rejection/fallback behavior for unsupported content.
- [x] Define DDA parity separately from row-band byte-exact output, including
      transparency-order differences from the existing triangle rasterizer.

### V1 specification review (2026-12-11)

The checks above track specification work only. The [row-band contract](row-band-output-spec.md)
and the former ray backend specification were approved on 2026-12-11.
For implementation evidence and the outstanding private benchmark, see the V1 checklist below.

- [x] Cross-check both drafts against `2519f09`. An independent review covered
      PNG identity and allocation lifetimes, decoded record order and truncation,
      mesh and camera semantics, transparent depth precision and reproducible limits.
      The drafts include the resulting corrections and test cases.
- [x] Run 72 existing tests on Windows GNU with Rust 1.100.1 and
      `RUSTFLAGS=-C link-self-contained=yes`. All passed. The 66 CLI, mesh and
      render checks include both golden suites and forced spill. Two entity checks
      cover bounds and textured drops. Four parser checks cover duplicate,
      out-of-range, skipped and truncated block entities.
- [x] Probe the existing CLI using the synthetic sign fixture with only `Text2`.
      Auto and forced streaming produced zero red glyph pixels. Explicit
      `--backend cpu --stream-mesh off` produced 81. The DDA rejection message
      directs users to the full mesh path. The baseline detector remains unchanged.
- [x] Compare `png 0.18.1` whole-image and stream writes at 257×131, seven rows
      per write. Decoded RGBA matched. White output was 481 vs 499 bytes and
      seeded noise was 134,907 vs 135,310. Recompressing the same filtered rows
      to a temporary file without intermediate flushes reproduced both baseline
      IDAT payloads. This probe does not verify a complete banded encoder.
- [x] Confirm both V1 contracts, including the block-only DDA scope and
      explicit rejection of unsupported content. Plan row-band output first.

## 分带输出与分层 DDA V1

2026-12-11 已确认[能力边界](projection-memory-and-dda-capability-map.md)和两份规格。
两份计划、直接依赖调整与图元暂存方案均已批准。每个编号链接到对应的范围、前置任务与验证方法。
勾选表示该任务的验收证据已记录。计划编写完成不计为实现完成。

### 第一阶段　分带 PNG 输出

[分带输出计划](row-band-output-plan.md) · [规格](row-band-output-spec.md)

- [x] [RB1 行序和尺寸校验](row-band-output-plan.md#rb1-行序和尺寸校验)
- [x] [RB2 验证有界编码的文件一致性](row-band-output-plan.md#rb2-验证有界编码的文件一致性)
- [x] [RB3 文件提交与故障清理](row-band-output-plan.md#rb3-文件提交与故障清理)
- [x] **检查点 A　行序、PNG 字节与出错后的原文件保护通过**
- [x] [RB4 只为当前带分配像素](row-band-output-plan.md#rb4-只为当前带分配像素)
- [x] [CPU sample-grid rejection](../docs/cpu-sample-culling.md) — reject provable misses before binning and spooling.
- [x] Preserve counters, sort keys, supersampling, and f32 sample boundaries.
- [x] [RB5 有序暂存不透明和镂空图元](row-band-output-plan.md#rb5-有序暂存不透明和镂空图元)
- [x] 旧告示牌缺 Text1 时核对后续三行、自动渲染、CPU 分带、显式忽略及服务流式保护。
- [x] 分带重放结束后先关闭文件再清理暂存，磁盘回放测试和 wasm32 Worker 的 Clippy 检查通过。
- [x] [RB6 合并透明层与全图统计](row-band-output-plan.md#rb6-合并透明层与全图统计)
- [x] **检查点 B　表模式、逐页与溢写的图像和统计一致**
- [x] [RB7 让网格生产方能在接收失败时停止](row-band-output-plan.md#rb7-让网格生产方能在接收失败时停止)
- [x] [RB8 接入单视角 CPU 文件输出](row-band-output-plan.md#rb8-接入单视角-cpu-文件输出)
- [x] [Opt-in scene-aware selection](scene-aware-render-selection-spec.md) — preserve legacy sign text and budget CPU bands.
- [x] Document the measured profile and keep DDA execution explicit. Private benchmark evidence stays local.
- [x] **检查点 C　命令行选择、拒绝与兼容性通过**
- [x] [RB9 一致性矩阵和分配计量](row-band-output-plan.md#rb9-一致性矩阵和分配计量)
- [x] [RB10 记录性能与兼容性结果](row-band-output-plan.md#rb10-记录性能与兼容性结果)
- [x] **检查点 D　像素内存、临时存储及回归证据齐全，分带输出可独立交付**

**分带 A**　行序、文件全字节与解码、短写及 seek/flush 错误、替换失败和哨兵文件检查通过。

**分带 B**　257×131 的两种精度、四档超采样、四种带高及 1/4 线程与表模式和逐页模式一致。带高 7 强制两类暂存落盘。

**分带 C 与 RB9**　首批失败会停止后续网格生产。CLI 覆盖所有网格选项、纹理、合并实体范围、正反面文字和旧版 Text2。两组各 64 种配置的像素及统计一致。实际编码器在三种高度的堆增量峰值均为 425,088 字节。

**分带 D 验收**　2026-12-11 在 Windows GNU 运行 `cargo build --locked --workspace`、release CLI 构建及 `cargo xtask check`，1,045 项通过、0 失败、16 项保留原有忽略标记。原 golden 无改动。[三路径测量](../docs/performance.md#banded-cpu-png)记录了文件哈希、工作集、重放与暂存开销。

**DDA A 至 E**　2026-12-12 已完成内容拒绝、按容量计量、稀疏索引、与网格共享表面规则、两级跳空、分带合成和 CLI。重放覆盖裸色、纹理、斜水面、折叠面、真实交点排序、等深、闭边和投影舍入。三视角共 7,776 个像素，仅一处 CPU 次序差异，独立射线与 DDA 一致。

- [x] 对照精确光栅与独立射线，验证 65 × 65 石块轮廓及平移后的擦边射线。
- [x] 用 65 × 64 侧视图核对 3 × 2 × 1 石块的 32 个边缘像素、相邻空白和微小斜率的远处命中。
- [x] CPU 和 DDA 按同一轴向平面求深度，验证共面遮挡、真实薄层、强制溢写和分带回放。
- [x] 释放跨区段范围缓存后再归还预算，用独立堆分配计数验证构建峰值与单字节边界。

**DDA F 验收**　2026-12-12 已运行诊断版 release 对照工具、工作区构建、诊断特性 Clippy 和 `cargo xtask check`。1,067 项通过、0 失败、16 项沿用既有忽略标记。三类合成场景 12 次 DDA 对照解码像素完全一致，带实体输入四次均明确拒绝。见[性能记录](../docs/performance.md#hierarchical-dda)。本地未提供故宫原图与客户端 jar，完整故宫场景仍未验证，不据此推进 GPU 或更改默认后端。

## Complete-scene DDA candidate

- [x] Prepare retained entity, item, and sign geometry with the existing CLI pipeline.
- [x] Compose supplemental hits and block hits at the same sample.
- [x] Check visible entity pixels, empty chest geometry, CLI documentation and block-only library rejection.
- [x] Keep private evaluation data outside version control.

## DDA model footprint reuse

- [x] Compute overhanging model bounds once per region palette and reuse them across sections.
- [x] Bypass overhang indexing when all model vertices stay inside their owning cells.
- [x] Charge temporary caches to the existing DDA memory budget and preserve occupied-state overflow errors.
- [x] Exercise the cache, per-section spans and section growth together under the measured heap limit.

## V6 integration

- [x] Integrate all four reviewed branches with the shared renderer and keep DDA opt-in.
- [x] Share conservative sample rejection with supplemental DDA geometry. Cover empty bins, exact sample corners and supersampling.
- [x] Replay 20 inputs against the CPU and corrected DDA references, plus the rejected input and budget cases.
- [x] Run the workspace suite, diagnostics, GPU feature checks and WASM lint.
- [x] Verify legacy signs, ray boundaries and coplanar depth across local builds. Replay CPU/DDA differences by sample and preserve the two transparency policies.

## Adaptive viewer resolution

- [x] Keep native resolution when disabled, idle or within budget.
- [x] Scale sustained slow motion without changing framing or rebuilding the index.
- [x] Verify 4K drag and byte-identical restoration on RTX 3060 and M5; replace both viewers.

## Build cache cleanup

- [x] Run `cargo clean --target-dir D:\vscodeProj\Blockscope\target` and verify the build directory is absent or empty.

## 4K render benchmark

- [x] 4K 基準完成（5 對正式 `MX/XM/MX/XM/MX`，同私人輸入、官方 1.20.1 client JAR、預設原視角 Exact、CPU `stream-mesh=on`、3840×2160 SS2、10 threads、fresh CLI；Apple M5 10 核、32 GiB、macOS 26.6，AC 80%、無熱或效能告警，load 6.17–9.37）：X（#52 `ed5d3f1`）對 M（main `0749437`），wall 中位 3.61 對 3.78 秒、配對中位 −0.14 秒且 5/5 較快（−0.23/−0.51/−0.02/−0.14/−0.08）；排程分開看，X 的 user 與退休指令每對較低，sys 中位 2.12 對 0.92 秒（配對 +1.20 秒）、非自願切換中位 236,953 對 120,353（配對 +107,940）每對較高；記憶體分開看，最大 RSS 中位 1,311.77 對 1,390.80 MiB（配對 −73.33 MiB，4/5 較低、第 2 對 +29.38 MiB）。正式與診斷共 12 趟 PNG 與完整 JSON 逐 byte 相同，解碼像素差 0/8,294,400。獨立 spill 診斷各一趟（未納入正式計時）：X 筆數 706,044 對 M 563,226（+142,818，+25.4%），非空桶位置相同、208 桶大小不同；僅各一趟，未歸因到個別提交或 sys 增幅。

## 深層半透明

- [x] 在有界暫存內量測小圖，核對材質與變換。
- [x] 依深度鍵與提交順序逐取樣重播，用浮點區間證明可略過遠層。
- [x] 小圖與局部完整重播對照後，逐級驗證 4K SS2。9900X 兩趟 2.605／2.668 秒，無溢寫。

## 重複小模型

- [x] 量測篩選、建模與繪圖，縮減不覆蓋取樣或已被遮住的方塊。3.8 億格保留 20,650,419 格，9900X 由 104.72 秒降至 6.77 秒。
- [x] 核對 4K SS2 七張圖片及六個對照場景各兩趟耗時與記憶體；欄杆場景單緒與四緒的篩選位圖、RGBA 相同。

## Metal timestamp ordering and compact WBOIT

- [x] Check that interactive timestamps describe the previous frame and that opaque/translucent intervals do not overlap.
- [x] Check that a culled opaque pass reports zero instead of stale ticks in the arena and state layouts.
- [x] Check that residency reads fresh timings for the current frame and preserves the rendered pixels.
- [x] Check compact WBOIT with exact alpha and coverage, RGB deltas at most one, and at most 0.1% differing pixels per camera on Metal. Require byte-identical RGBA on other backends.
- [x] Run the workspace checks and repeat the timestamp checks on Metal.

Apple M5: ordering, arena culling, state culling, and residency timing each
passed 20 consecutive runs. Compact WBOIT matched exactly at two cameras;
at the third, one of 9,216 pixels differed by one blue level with the same
alpha. The remote workspace check, build, and GPU-feature Clippy passed.

## CPU still traversal

- [x] Blend each deferred sample once and project only the winning overhang.
- [x] Check work across zoom, glass depth, material edits and sparse distances.
- [x] Compare decoded pixels, time and memory, then update streaming documentation.
- [x] Charge only sampled pages and keep separated axial material changes local. Check doubling and single edits through full replacement.
- [x] Preserve duplicate field and allocation limit behavior during block array replay.
- [x] Bound face work for rays through gaps in repeated small models.
- [x] Compare decoded pixels, time and RSS with the terrain branch and audit pre-merge timings.
- [x] Keep phase candidates local across edits, shared views and cutout projections.
- [x] Evaluate interior air skipping and compare final CPU output, work, time and RSS.
- [x] Keep transparent prefix certification local to the contributing entities.
- [x] Separate opaque occlusion and its work-count regression on exp/opaque-overdraw.
- [x] Reduce exact deep entity replay cost and compare pixels, time and peak memory.
- [x] Isolate the three overdraw changes and check link order on unchanged workloads.
- [x] Verify transparent early exit and exact replay against the full CPU suite.
- [ ] Non-overlap suite wall time remains 0.36% above baseline on the first pass.
- [x] Preserve equal-depth entity passes and limit projection work during reverse traversal.
