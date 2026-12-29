# CPU 可跳過被遮蔽的方塊與面

Date: 2026-12-29
Source: user

PNG 逐 byte 保持一致時，跳過的隱藏幾何可以不計入 `pixelsTested`、`pixelsWritten`、三角形、剔除面與面數上限。實際建出的幾何仍受資源上限約束，統計不得隨執行緒時序變動。
