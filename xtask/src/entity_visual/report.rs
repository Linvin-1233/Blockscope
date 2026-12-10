use super::escape;
use serde_json::Value;
use std::fmt::Write;

pub(super) fn html(report: &Value) -> String {
    let mut html = String::from(
        r#"<!doctype html><html lang="zh-CN"><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>Blockscope 实体渲染验收</title><style>
body{font:16px/1.6 system-ui,sans-serif;background:#f4f6f8;color:#18212b;margin:0;padding:24px}
main{max-width:1600px;margin:auto}h1,h2{line-height:1.3}section{background:white;border:1px solid #ccd4dc;
border-radius:8px;padding:20px;margin:24px 0}.notice{border-left:4px solid #ba7900;padding:12px;background:#fff2cf}
.views{display:grid;grid-template-columns:repeat(auto-fit,minmax(280px,1fr));gap:16px}figure{margin:0}
img{width:100%;height:auto;background:repeating-conic-gradient(#dce2e8 0 25%,#fff 0 50%) 0/24px 24px;
border:1px solid #ccd4dc}table{border-collapse:collapse;width:100%;font-size:14px}td,th{padding:6px 10px;
border-bottom:1px solid #dde3e9;text-align:left;overflow-wrap:anywhere}pre{white-space:pre-wrap;
overflow-wrap:anywhere}.error{color:#a5162a}a{color:#1654ad}figcaption{font-size:14px}
</style><main><h1>实体渲染验收报告</h1>
<p class="notice">本报告是待验收的候选输出。回归一致仅表示画面没有变化；
尚缺原版客户端参考截图和人工对照，不会设置 reviewed=true。形状、文字、材质与姿态需要逐项核对。</p>
<p>固定 CPU / exact / flat-v1 / 透明背景 / 单线程；yaw 0、90、180、270、45°，elevation 20°。
相机自动适配各场景，多视角总览不能证明每个实体均无遮挡可见。
<a href="report.json">完整证据 JSON</a></p>"#,
    );
    let _ = write!(
        html,
        "<p>执行失败或审计/回归差异：{}</p>",
        report["failures"]
    );
    for case in report["cases"].as_array().into_iter().flatten() {
        let id = escape(case["id"].as_str().unwrap_or("invalid-case"));
        let file = escape(case["file"].as_str().unwrap_or(""));
        let _ = write!(html, "<section><h2>{file}</h2>");
        if let Some(error) = case["error"].as_str() {
            let _ = write!(
                html,
                "<pre class=\"error\">{}</pre></section>",
                escape(error)
            );
            continue;
        }
        let _ = write!(
            html,
            "<p>实体 {}；方块实体 {}。数据版本 {}。审计：{}；回归：{}。</p>",
            case["entities"],
            case["blockEntities"],
            case["context"]["case"]["dataVersion"],
            escape(case["auditStatus"].as_str().unwrap_or("")),
            escape(case["regression"].as_str().unwrap_or(""))
        );
        let _ = write!(
            html,
            "<p><a href=\"{id}/inspect.json\">场景清单</a> · \
            <a href=\"{id}/audit.json\">实体/变体/贴图审计</a> · \
            <a href=\"{id}/render.json\">渲染统计</a> · \
            <a href=\"{id}/render.stderr.txt\">诊断日志</a></p>"
        );
        html.push_str("<div class=\"views\">");
        for view in case["views"].as_array().into_iter().flatten() {
            let yaw = view["yaw"].as_u64().unwrap_or(0);
            let _ = write!(
                html,
                "<figure><a href=\"{id}/view-{yaw}.png\"><img loading=\"lazy\" \
                src=\"{id}/view-{yaw}.png\" alt=\"yaw {yaw} 当前输出\"></a>\
                <figcaption>yaw {yaw}°，可见像素 {}</figcaption>",
                view["visiblePixels"]
            );
            if !view["comparison"].is_null() {
                let _ = write!(
                    html,
                    "<details><summary>前次候选：{} 个像素变化</summary>\
                    <img loading=\"lazy\" src=\"{id}/baseline-{yaw}.png\" alt=\"前次候选\">",
                    view["comparison"]["changedPixels"]
                );
                if view["comparison"]["changedPixels"].as_u64().unwrap_or(0) > 0 {
                    let _ = write!(
                        html,
                        "<img loading=\"lazy\" src=\"{id}/diff-{yaw}.png\" alt=\"变化像素\">"
                    );
                }
                html.push_str("</details>");
            }
            html.push_str("</figure>");
        }
        html.push_str(
            "</div><details><summary>覆盖清单与已观测变体</summary><table>\
            <tr><th>实体 ID</th><th>数量</th><th>变体</th></tr>",
        );
        if let Some(ids) = case["audit"]["ids"].as_object() {
            for (name, entry) in ids {
                let _ = write!(
                    html,
                    "<tr><td>{}</td><td>{}</td><td>{}</td></tr>",
                    escape(name),
                    entry["count"],
                    escape(&entry["variants"].to_string())
                );
            }
        }
        html.push_str("</table></details><details><summary>审计缺口与未消费 NBT</summary><pre>");
        for key in [
            "unknown",
            "version_fallback",
            "variant_fallback",
            "uncovered_selectors",
            "unhandled_keys",
            "missing_textures",
        ] {
            let _ = writeln!(html, "{key}: {}", escape(&case["audit"][key].to_string()));
        }
        html.push_str("</pre></details></section>");
    }
    html.push_str("</main></html>");
    html
}
