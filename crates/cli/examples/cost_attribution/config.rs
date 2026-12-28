/// The camera this driver reports on. The resolution sweep and the camera
/// sweep are later work; one fixed camera keeps the output comparable.
/// The sections the report can produce, in report order.
const SECTIONS: [&str; 12] = [
    "census",
    "waterfall",
    "ladder",
    "records",
    "pyramid",
    "depth",
    "waste",
    "memory",
    "sensitivity",
    "parity",
    "rules",
    "attribution",
];

/// Parsed and validated configuration. No computation lives here.
#[derive(Debug)]
pub(super) struct Config {
    pub(super) file: String,
    /// `None` means every section.
    pub(super) sections: Option<std::collections::BTreeSet<&'static str>>,
    pub(super) max_cells: usize,
    pub(super) json: bool,
}

impl Config {
    pub(super) fn parse(args: &[String]) -> Result<Self, String> {
        let mut file: Option<String> = None;
        let mut sections = std::collections::BTreeSet::new();
        let mut max_cells = blockscope_render::DEFAULT_MAX_CELLS;
        let mut json = false;
        let mut index = 0;
        while index < args.len() {
            let argument = &args[index];
            match argument.as_str() {
                "--section" => {
                    let value = args
                        .get(index + 1)
                        .ok_or_else(|| "--section needs a value".to_string())?;
                    for name in value.split(',') {
                        let name = name.trim();
                        let matched =
                            SECTIONS
                                .iter()
                                .find(|known| **known == name)
                                .ok_or_else(|| {
                                    format!(
                                        "unknown section {name:?}; known sections are {SECTIONS:?}"
                                    )
                                })?;
                        sections.insert(*matched);
                    }
                    index += 2;
                }
                "--max-cells" => {
                    let value = args
                        .get(index + 1)
                        .ok_or_else(|| "--max-cells needs a value".to_string())?;
                    max_cells = value
                        .parse::<usize>()
                        .map_err(|error| format!("--max-cells: {error}"))?;
                    if max_cells == 0 {
                        return Err("--max-cells must be positive".to_string());
                    }
                    index += 2;
                }
                "--json" => {
                    json = true;
                    index += 1;
                }
                other if other.starts_with("--") => {
                    return Err(format!("unknown argument {other:?}"));
                }
                other => {
                    if file.is_some() {
                        return Err(format!("unexpected second path {other:?}"));
                    }
                    file = Some(other.to_string());
                    index += 1;
                }
            }
        }
        Ok(Self {
            file: file.ok_or_else(|| {
                "usage: cost_attribution <file.litematic> [--section a,b] [--max-cells N]"
                    .to_string()
            })?,
            max_cells,
            json,
            sections: (!sections.is_empty()).then_some(sections),
        })
    }

    /// Whether a section is in scope. This controls execution and printing only:
    /// it never changes a section's numbers.
    pub(super) fn wants(&self, section: &str) -> bool {
        match &self.sections {
            None => true,
            Some(sections) => sections.contains(section),
        }
    }
}

/// The camera this driver reports on. The camera and resolution sweeps are a
/// later slice; one fixed camera keeps these rows comparable between runs.
pub(super) const YAW: f32 = 45.0;

pub(super) const ELEVATION: f32 = 30.0;

pub(super) const WIDTH: u32 = 1280;

pub(super) const HEIGHT: u32 = 720;

/// Triangles per second the reference card sustains, from
/// `tasks/3d-interactive-engine-feasibility.md`. An order of magnitude, not a
/// promise: the residency rows in `docs/performance-interactive.md` are not
/// linear in quads.
pub(super) const TRIANGLES_PER_SECOND: f64 = 300e6;

/// The 4 GB reference card's working set.
pub(super) const WORKING_SET_BYTES: u64 = 2_358 * 1024 * 1024;

/// Coarse pyramid levels to build. Level 1 is 2 blocks per cell.
pub(super) const PYRAMID_LEVELS: u32 = 3;
