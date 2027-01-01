use super::{RenderArgs, TerminalOptions};
use crate::ui::{self, ACCENT, BOLD, WARNING};
use blockscope_entity_mesh::SceneRenderReport;
use blockscope_scene::{DiagnosticCode, Scene};
use std::fmt::Write;
use std::path::Path;
use std::time::Instant;

// The scene may be dropped on another thread while the last PNG is encoded.
pub(super) struct Summary {
    size: [u64; 3],
    blocks: u64,
    entities: u64,
    block_entities: u64,
    pub started: Instant,
    loaded: Instant,
    pub draw: Instant,
    pub save: Option<Instant>,
}

impl Summary {
    pub fn loaded(scene: &Scene, started: Instant) -> Self {
        let loaded = Instant::now();
        Self {
            size: scene.bounds.size(),
            blocks: scene.statistics.non_air,
            entities: scene.statistics.entities,
            block_entities: scene.statistics.block_entities,
            started,
            loaded,
            draw: loaded,
            save: None,
        }
    }

    pub fn print<'a>(
        &self,
        args: &RenderArgs,
        paths: impl Iterator<Item = &'a Path>,
        terminal: Option<&TerminalOptions>,
        textures: &str,
        end: Instant,
    ) {
        if args.quiet {
            if !args.no_file {
                for path in paths {
                    println!("{}", path.display());
                }
            }
            return;
        }
        let mut outputs = Vec::new();
        if !args.no_file {
            for path in paths {
                let size = path
                    .metadata()
                    .map(|m| format!(", {}", bytes(m.len())))
                    .unwrap_or_default();
                outputs.push((path.display().to_string(), size));
            }
        } else {
            let name = terminal.map_or_else(
                || "No file".into(),
                |t| format!("output: terminal ({})", t.protocol.name()),
            );
            outputs.push((name, String::new()));
        }
        let width = outputs
            .iter()
            .map(|(s, _)| console::measure_text_width(s))
            .max()
            .unwrap_or_default()
            .max("Schematic".len());
        let mut text = String::new();
        for (name, bytes) in outputs {
            let pad = width - console::measure_text_width(&name);
            writeln!(
                text,
                "{ACCENT}{name}{ACCENT:#}{:pad$}  {}x{}{bytes}",
                "", args.width, args.height
            )
            .unwrap();
        }
        let [x, y, z] = self.size;
        let blocks = count(self.blocks, "block", "blocks");
        let entities = count(self.entities, "entity", "entities");
        let tiles = if self.block_entities == 0 {
            String::new()
        } else {
            format!(
                ", {}",
                count(self.block_entities, "block entity", "block entities")
            )
        };
        writeln!(
            text,
            "{BOLD}{:<width$}{BOLD:#}  {x}x{y}x{z}, {blocks}, {entities}{tiles}",
            "Schematic"
        )
        .unwrap();
        writeln!(text, "{BOLD}{:<width$}{BOLD:#}  {textures}", "Textures").unwrap();
        let ms = |from: Instant, to: Instant| (to - from).as_secs_f64() * 1000.;
        let total = ms(self.started, end);
        let load = ms(self.started, self.loaded);
        let prepare = ms(self.loaded, self.draw);
        let drawing = if let Some(save) = self.save {
            format!("draw {:.1}, save {:.1}", ms(self.draw, save), ms(save, end))
        } else {
            let phase = if args.no_file { "draw" } else { "draw + save" };
            format!("{phase} {:.1}", ms(self.draw, end))
        };
        write!(text,
            "{BOLD}{:<width$}{BOLD:#}  {total:.1} ms (load {load:.1}, prepare {prepare:.1}, {drawing})",
            "Time"
        ).unwrap();
        if let Some(peak) = peak_rss_bytes() {
            write!(
                text,
                "\n{BOLD}{:<width$}{BOLD:#}  {:.1} MB peak",
                "Memory",
                peak as f64 / 1_000_000.
            )
            .unwrap();
        }
        ui::outln!("{text}");
    }
}

fn count(n: u64, singular: &str, plural: &str) -> String {
    let mut digits = n.to_string();
    let mut i = digits.len();
    while i > 3 {
        i -= 3;
        digits.insert(i, ',');
    }
    let unit = if n == 1 { singular } else { plural };
    format!("{digits} {unit}")
}

fn bytes(n: u64) -> String {
    match n {
        0..1000 => format!("{n} B"),
        1000..1_000_000 => format!("{:.1} KB", n as f64 / 1000.),
        _ => format!("{:.1} MB", n as f64 / 1_000_000.),
    }
}

pub(super) fn warn_skipped_block_entities(scene: &Scene) {
    let total: u64 = scene
        .diagnostics
        .iter()
        .filter_map(|d| match d.code {
            DiagnosticCode::MissingBlockEntityPosition { skipped } => Some(skipped as u64),
            _ => None,
        })
        .sum();
    if total > 0 {
        ui::errln!(
            "{WARNING}warning:{WARNING:#} skipped {} with missing or invalid positions",
            count(total, "block entity", "block entities")
        );
    }
}

pub(super) fn warnings(report: &SceneRenderReport, verbose: bool) -> Result<(), super::CliError> {
    let r = &report.resources;
    let mut issues = Vec::new();
    if verbose {
        crate::print_content_diagnostics(report)?;
    } else {
        let mut text = 0;
        let mut skins = 0;
        let mut other = 0;
        for diagnostic in &report.diagnostics {
            match diagnostic.code {
                blockscope_entity_mesh::MISSING_TEXT => text += 1,
                "ENTITY_MESH_UNAVAILABLE_PROFILE" => skins += 1,
                "BLOCK_ENTITY_NBT_IGNORED" => issues.push(diagnostic.message.clone()),
                _ => other += 1,
            }
        }
        if text > 0 {
            issues.push(count(
                text,
                "text resource warning",
                "text resource warnings",
            ));
        }
        if skins > 0 {
            issues.push(count(
                skins,
                "unavailable player skin",
                "unavailable player skins",
            ));
        }
        if other > 0 {
            issues.push(count(other, "render warning", "render warnings"));
        }
    }
    for (source, models, textures) in [
        (
            "blocks",
            r.materials.missing_models,
            r.materials.missing_textures,
        ),
        (
            "entities",
            report.entities.missing_models,
            if r.entities.missing_textures > 0 {
                r.entities.missing_textures
            } else {
                report.entities.missing_textures
            },
        ),
        ("items", r.items.missing_models, r.items.missing_textures),
        ("text", 0, r.text.missing_textures),
    ] {
        if models != 0 {
            issues.push(format!(
                "{} ({source})",
                count(models, "missing model", "missing models")
            ));
        }
        if textures != 0 {
            issues.push(format!(
                "{} ({source})",
                count(textures, "missing texture", "missing textures")
            ));
        }
    }
    if issues.is_empty() {
        return Ok(());
    }
    let hint = if verbose {
        ""
    } else {
        "; use --verbose for details"
    };
    ui::errln!("{WARNING}warning:{WARNING:#} {}{hint}", issues.join(", "));
    if verbose {
        for path in &r.missing_texture_paths {
            ui::errln!("missing texture: {path}");
        }
    }
    Ok(())
}

#[cfg(not(windows))]
use crate::commands::bench::peak_rss_bytes;

#[cfg(windows)]
fn peak_rss_bytes() -> Option<u64> {
    use windows_sys::Win32::System::{
        ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
        Threading::GetCurrentProcess,
    };
    let size = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    let mut counters = PROCESS_MEMORY_COUNTERS {
        cb: size,
        ..Default::default()
    };
    // SAFETY: the current process pseudo-handle is valid and the buffer matches cb.
    let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, size) };
    (ok != 0).then_some(counters.PeakWorkingSetSize as u64)
}
