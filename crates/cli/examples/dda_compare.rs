//! Compare three fresh CLI processes, with the same inputs and separate output files.
#[path = "../tests/support/fixture.rs"]
pub mod support;

use clap::Parser;
use serde_json::{Value, json};
use std::{
    error::Error,
    fs,
    io::{BufReader, Cursor},
    path::{Path, PathBuf},
    process::Command,
    time::Instant,
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

#[derive(Parser)]
struct Args {
    #[arg(long)]
    bin: PathBuf,
    #[arg(long, conflicts_with = "input", required_unless_present = "input")]
    synthetic: bool,
    #[arg(long)]
    input: Option<PathBuf>,
    #[arg(long, requires = "input")]
    jar: Option<PathBuf>,
    #[arg(long,default_value_t=128,value_parser=clap::value_parser!(u32).range(64..=4096))]
    size: u32,
    #[arg(long, default_value_t = 4)]
    threads: u32,
    #[arg(long)]
    force_limits: bool,
    #[arg(long)]
    ignore_block_entity_nbt: bool,
}

fn synthetic(name: &str) -> Vec<u8> {
    use support::*;
    let (size, states, entities) = match name {
        "sparse" => ([65, 1, 1], vec![1, 0, 1], vec![]),
        "dense" => ([8, 8, 8], vec![0x5555_5555_5555_5555; 16], vec![]),
        "transparent" => ([8, 2, 8], vec![0x1b1b_1b1b_1b1b_1b1b; 4], vec![]),
        // With no solid block, a nonzero alpha proves the pig contributed pixels.
        "entity" => (
            [1; 3],
            vec![0],
            vec![entity("minecraft:pig", [0.5, 0., 0.5], [0., 0.])],
        ),
        _ => unreachable!("unknown synthetic case"),
    };
    let volume = size.iter().product::<i32>() as i64;
    let blocks = match name {
        "sparse" => 2,
        "transparent" => 96,
        "entity" => 0,
        _ => volume,
    };
    let palette = [
        "minecraft:air",
        "minecraft:stone",
        "minecraft:glass",
        "minecraft:water",
    ]
    .map(palette_entry);
    let r = region_with_palette_and_lists(
        name,
        [0; 3],
        size,
        None,
        &palette,
        &states,
        &RegionLists {
            entities,
            ..Default::default()
        },
    );
    litematic(
        7,
        None,
        3700,
        &metadata(name, size, 1, volume, blocks),
        &[r],
    )
}

fn rgba(png: &[u8]) -> Result<Vec<u8>> {
    let mut reader = png::Decoder::new(BufReader::new(Cursor::new(png))).read_info()?;
    let mut out = vec![0; reader.output_buffer_size().ok_or("PNG is too large")?];
    let frame = reader.next_frame(&mut out)?;
    if frame.color_type != png::ColorType::Rgba || frame.bit_depth != png::BitDepth::Eight {
        return Err("expected RGBA8".into());
    }
    out.truncate(frame.buffer_size());
    Ok(out)
}
fn differences(a: &[u8], b: &[u8], width: usize) -> Result<Value> {
    if a.len() != b.len() || a.is_empty() || width == 0 || !a.len().is_multiple_of(4 * width) {
        return Err("image sizes differ".into());
    }
    let mut max = [0u8; 4];
    let mut worst = [0; 2];
    let mut coverage = 0;
    let mut changed = 0;
    for (i, (x, y)) in a
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0)
        .enumerate()
    {
        coverage += usize::from((x[3] == 0) != (y[3] == 0));
        changed += usize::from(x != y);
        for c in 0..4 {
            let d = x[c].abs_diff(y[c]);
            if d > *max.iter().max().unwrap() {
                worst = [i % width, i / width];
            }
            max[c] = max[c].max(d);
        }
    }
    Ok(
        json!({"changed":changed,"fraction":changed as f64/(a.len()/4) as f64,"coverage":coverage,"maxDelta":max,"worst":worst}),
    )
}

fn compare(args: &Args, name: &str, path: &Path) -> Result<()> {
    let binary = fs::canonicalize(&args.bin)?;
    let mut times: [Vec<f64>; 3] = Default::default();
    let mut peaks: [Vec<u64>; 3] = Default::default();
    let modes = ["cpu", "band", "dda"];
    let mut first: [Option<Vec<u8>>; 3] = Default::default();
    for round in 0..4 {
        let dir = tempfile::tempdir()?;
        let mut images: [Option<Vec<u8>>; 3] = Default::default();
        for j in 0..3 {
            let i = (j + round) % 3;
            let mode = modes[i];
            let output = dir.path().join(format!("{mode}.png"));
            let mut cmd = Command::new(&binary);
            cmd.env("BLOCKSCOPE_STREAM_TIMING", "1")
                .env("BLOCKSCOPE_COMPARE", "1")
                .arg("render")
                .arg(path)
                .arg("--output")
                .arg(&output)
                .args([
                    "--json",
                    "--backend",
                    if i == 2 { "dda" } else { "cpu" },
                    "--width",
                    &args.size.to_string(),
                    "--height",
                    &args.size.to_string(),
                    "--supersample",
                    "1",
                    "--threads",
                    &args.threads.to_string(),
                ]);
            if i != 0 {
                cmd.args(["--band-rows", "64"]);
            }
            if let Some(jar) = &args.jar {
                cmd.arg("--client-jar").arg(jar);
            }
            if args.force_limits {
                cmd.arg("--force-limits");
            }
            if args.ignore_block_entity_nbt {
                cmd.arg("--ignore-block-entity-nbt");
            }
            let start = Instant::now();
            let result = cmd.output()?;
            let elapsed = start.elapsed().as_secs_f64();
            let stderr = String::from_utf8_lossy(&result.stderr);
            if !result.status.success() {
                if args.synthetic
                    || i != 2
                    || result.status.code() != Some(2)
                    || !stderr.contains("DDA_UNSUPPORTED_CONTENT")
                    || output.exists()
                    || !result.stdout.is_empty()
                {
                    return Err(format!("{name} {mode}: {stderr}").into());
                }
                println!(
                    "{}",
                    json!({"case":name,"mode":mode,"round":round,"rejected":stderr.trim()})
                );
                continue;
            }
            let stats: Value = serde_json::from_slice(&result.stdout)?;
            if stats["backendUsed"] != if i == 2 { "dda" } else { "cpu" } {
                return Err("incorrect effective backend".into());
            }
            let data = fs::read(&output)?;
            if name == "entity" {
                if i == 2 && stats["supplementalGeometry"] != true {
                    return Err("DDA did not report the pig geometry".into());
                }
                if !rgba(&data)?.as_chunks::<4>().0.iter().any(|p| p[3] != 0) {
                    return Err(format!("{mode} rendered no visible entity pixels").into());
                }
            }
            if let Some(initial) = &first[i] {
                if initial != &data {
                    return Err("nondeterministic PNG".into());
                }
            } else {
                first[i] = Some(data.clone());
            }
            let timing: Value = serde_json::from_str(
                stderr
                    .lines()
                    .find_map(|l| l.strip_prefix("comparison "))
                    .ok_or("build CLI with diagnostics")?,
            )?;
            if round > 0 {
                times[i].push(elapsed * 1000.);
                if let Some(p) = timing["peakBytes"].as_u64() {
                    peaks[i].push(p);
                }
            }
            println!(
                "{}",
                json!({"case":name,"mode":mode,"round":round,"wallMs":elapsed*1000.,"pixelsPerSec":f64::from(args.size).powi(2)/elapsed,"pngBytes":data.len(),"timing":timing,"stderr":stderr.trim(),"stats":stats})
            );
            images[i] = Some(data);
        }
        if images[0] != images[1] {
            return Err("banded file mismatch".into());
        }
        if let (Some(cpu), Some(dda)) = (&images[0], &images[2]) {
            let diff = differences(&rgba(cpu)?, &rgba(dda)?, args.size as usize)?;
            println!("{}", json!({"case":name,"round":round,"diff":diff}));
        }
    }
    for i in 0..3 {
        if times[i].is_empty() {
            continue;
        }
        if times[i].len() != 3 {
            return Err("inconsistent admission during repeats".into());
        }
        times[i].sort_by(f64::total_cmp);
        peaks[i].sort_unstable();
        println!(
            "{}",
            json!({"case":name,"mode":modes[i],"medianMs":times[i][1],"medianPeakBytes":if peaks[i].len()==3{Some(peaks[i][1])}else{None}})
        );
    }
    Ok(())
}
fn main() -> Result<()> {
    let args = Args::parse();
    println!(
        "{}",
        json!({"os":std::env::consts::OS,"arch":std::env::consts::ARCH,"argv":std::env::args_os().map(|s|s.to_string_lossy().into_owned()).collect::<Vec<_>>()})
    );
    if let Some(path) = &args.input {
        return compare(&args, "local", path);
    }
    let dir = tempfile::tempdir()?;
    for name in ["sparse", "dense", "transparent", "entity"] {
        let path = dir.path().join(format!("{name}.litematic"));
        fs::write(&path, synthetic(name))?;
        compare(&args, name, &path)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compare_counts_pixels_once_and_marks_coverage() {
        let report = differences(
            &[0, 0, 0, 0, 1, 2, 3, 255],
            &[8, 8, 8, 128, 1, 3, 3, 255],
            2,
        )
        .unwrap();
        assert_eq!(report["changed"], 2);
        assert_eq!(report["coverage"], 1);
        assert_eq!(report["maxDelta"], serde_json::json!([8, 8, 8, 128]));
        assert_eq!(report["worst"], serde_json::json!([0, 0]));
        assert!(differences(&[0; 4], &[0; 8], 1).is_err());
    }
}
