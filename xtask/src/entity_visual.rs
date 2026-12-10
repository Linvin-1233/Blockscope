//! Local evidence and pixel regression checks; never approves model correctness.

mod image;
mod report;

use crate::args::Args;
use crate::error::{Error, Result};
use crate::process;
use blockscope_scene::sha256;
use image::{compare_pixels, read_png, write_png};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const YAWS: [u32; 5] = [0, 90, 180, 270, 45];

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Corpus {
    schema_version: u32,
    cases: Vec<Case>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Case {
    id: String,
    file: String,
    jar: String,
    data_version: i32,
    entities: u64,
    block_entities: u64,
}

fn parse_corpus(input: &str) -> Result<Corpus> {
    let corpus: Corpus = serde_json::from_str(input)?;
    if corpus.schema_version != 1 || corpus.cases.is_empty() {
        return Err(Error::message(
            "expected a non-empty schemaVersion 1 corpus",
        ));
    }
    let mut ids = BTreeSet::new();
    let mut files = BTreeSet::new();
    for case in &corpus.cases {
        if case.id.is_empty()
            || !case
                .id
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
            || !ids.insert(&case.id)
            || !files.insert(&case.file)
            || !local_name(&case.file)
            || !case.file.ends_with(".litematic")
            || !local_name(&case.jar)
            || !case.jar.ends_with(".jar")
            || case.data_version <= 0
        {
            return Err(Error::message(format!(
                "invalid or duplicate corpus case: {}",
                case.id
            )));
        }
    }
    Ok(corpus)
}

fn local_name(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', ':'])
}

fn check_context(actual: &Value, expected: &Value) -> Result<()> {
    if !actual.is_object() || actual != expected {
        return Err(Error::message(
            "baseline context differs (input, jar, corpus or camera settings)",
        ));
    }
    Ok(())
}

pub fn run(args: &Args) -> Result<()> {
    for name in ["fixtures", "jars", "output", "size", "cases", "baseline"] {
        if args.flag(name) && args.option(name).is_none() {
            return Err(Error::message(format!("missing value for --{name}")));
        }
    }
    let root = process::root();
    let corpus_text = match args.option("cases") {
        Some(path) => fs::read_to_string(path)?,
        None => include_str!("../data/entity_visual_cases.json").to_owned(),
    };
    let corpus = parse_corpus(&corpus_text)?;
    let binary = fs::canonicalize(args.require_option("bin")?)?;
    let fixtures = args
        .option("fixtures")
        .map_or_else(|| root.join("fixtures/private/entity_test"), PathBuf::from);
    let jars = args
        .option("jars")
        .map_or_else(|| root.join("fixtures/private/texture"), PathBuf::from);
    let size: u32 = args
        .option("size")
        .unwrap_or("1024")
        .parse()
        .map_err(|_| Error::message("--size must be an integer from 64 to 4096"))?;
    if !(64..=4096).contains(&size) {
        return Err(Error::message("--size must be an integer from 64 to 4096"));
    }
    let baseline = args.option("baseline").map(PathBuf::from);
    let previous = baseline
        .as_ref()
        .map(|directory| -> Result<Value> {
            let report: Value = serde_json::from_slice(&fs::read(directory.join("report.json"))?)?;
            validate_baseline(&report, &corpus)?;
            Ok(report)
        })
        .transpose()?;
    let output = args
        .option("output")
        .map_or_else(|| root.join("renders/entity-review"), PathBuf::from);
    if output.exists() && fs::read_dir(&output)?.next().is_some() {
        return Err(Error::message(
            "--output must be empty; preserve the previous report and use a new directory",
        ));
    }
    // Validate every named asset before starting an expensive stress render.
    for case in &corpus.cases {
        for path in [fixtures.join(&case.file), jars.join(&case.jar)] {
            if !path.is_file() {
                return Err(Error::message(format!(
                    "missing corpus input: {}",
                    path.display()
                )));
            }
        }
    }
    fs::create_dir_all(&output)?;
    let settings = json!({"size":size,"yaws":YAWS,"elevation":20,"supersample":1,
        "backend":"cpu","precision":"exact","lighting":"flat-v1","background":"transparent",
        "threads":1,"streamMesh":"off"});
    let version = process::output(Command::new(&binary).arg("--version"))?;
    if !version.status.success() {
        return Err(Error::Status(version.status));
    }
    let mut report = json!({
        "schemaVersion":1, "visualApproval":"pending-original-reference",
        "settings":settings, "corpusHash":sha256(corpus_text.as_bytes()).to_hex(),
        "auditToolSha256":sha256(&fs::read(std::env::current_exe()?)?).to_hex(),
        "binary":{"path":binary,"sha256":sha256(&fs::read(&binary)?).to_hex(),
            "version":String::from_utf8_lossy(&version.stdout).trim()},
        "cases":[]
    });
    let mut failures = 0;
    let runner = CaseRunner {
        binary: &binary,
        fixtures: &fixtures,
        jars: &jars,
        settings: &settings,
        baseline: baseline.as_deref(),
        previous: previous.as_ref(),
    };
    for case in &corpus.cases {
        println!("entity visual report: {}", case.id);
        let directory = output.join(&case.id);
        fs::create_dir(&directory)?;
        let result = runner.run(case, &directory);
        let entry = match result {
            Ok(entry) => {
                failures +=
                    usize::from(entry["regression"] == "changed" || entry["auditStatus"] == "gaps");
                entry
            }
            Err(error) => {
                failures += 1;
                eprintln!("{}: {error}", case.id);
                json!({"id":case.id,"file":case.file,"error":error.to_string()})
            }
        };
        report["cases"].as_array_mut().unwrap().push(entry);
        fs::write(
            output.join("report.json"),
            serde_json::to_vec_pretty(&report)?,
        )?;
    }
    report["failures"] = json!(failures);
    fs::write(
        output.join("report.json"),
        serde_json::to_vec_pretty(&report)?,
    )?;
    fs::write(output.join("index.html"), report::html(&report))?;
    println!("Report: {}", output.join("index.html").display());
    if failures > 0 {
        return Err(Error::message(format!(
            "{failures} cases failed audit/render/regression checks; see report"
        )));
    }
    Ok(())
}

fn validate_baseline(report: &Value, corpus: &Corpus) -> Result<()> {
    let cases = report["cases"]
        .as_array()
        .ok_or_else(|| Error::message("baseline has no cases"))?;
    if report["schemaVersion"] != 1 || cases.len() != corpus.cases.len() {
        return Err(Error::message("baseline schema or corpus differs"));
    }
    for case in &corpus.cases {
        let entries: Vec<_> = cases
            .iter()
            .filter(|entry| entry["id"] == case.id)
            .collect();
        if entries.len() != 1
            || entries[0].get("error").is_some()
            || entries[0]["views"].as_array().is_none_or(|views| {
                views.len() != YAWS.len()
                    || YAWS
                        .iter()
                        .any(|yaw| views.iter().filter(|view| view["yaw"] == *yaw).count() != 1)
            })
        {
            return Err(Error::message(format!(
                "baseline lacks complete evidence for {}",
                case.id
            )));
        }
    }
    Ok(())
}

struct CaseRunner<'a> {
    binary: &'a Path,
    fixtures: &'a Path,
    jars: &'a Path,
    settings: &'a Value,
    baseline: Option<&'a Path>,
    previous: Option<&'a Value>,
}

impl CaseRunner<'_> {
    fn run(&self, case: &Case, directory: &Path) -> Result<Value> {
        let Self {
            binary,
            fixtures,
            jars,
            settings,
            baseline,
            previous,
        } = *self;
        let fixture = fs::canonicalize(fixtures.join(&case.file))?;
        let jar = fs::canonicalize(jars.join(&case.jar))?;
        let context = json!({"case":case,"inputHash":sha256(&fs::read(&fixture)?).to_hex(),
        "jarHash":sha256(&fs::read(&jar)?).to_hex(),"settings":settings});
        let previous_case = previous
            .and_then(|report| report["cases"].as_array())
            .and_then(|cases| cases.iter().find(|entry| entry["id"] == case.id));
        if let Some(expected) = previous_case {
            check_context(&context, &expected["context"])?;
        }
        let inspect = command_json(
            binary,
            &[
                "inspect".into(),
                fixture.to_string_lossy().into_owned(),
                "--compact".into(),
                "--force-limits".into(),
            ],
            directory,
            "inspect",
        )?;
        validate_inspect(case, &inspect)?;
        let audit = serde_json::to_value(crate::fixture_audit::build_report(
            &fixture.to_string_lossy(),
            true,
            None,
            Some(&jar.to_string_lossy()),
        )?)?;
        fs::write(
            directory.join("audit.json"),
            serde_json::to_vec_pretty(&audit)?,
        )?;
        let size = settings["size"].to_string();
        command_json(
            binary,
            &[
                "render".into(),
                fixture.to_string_lossy().into_owned(),
                "--force-limits".into(),
                "--client-jar".into(),
                jar.to_string_lossy().into_owned(),
                "--output".into(),
                directory.join("view.png").to_string_lossy().into_owned(),
                "--views".into(),
                "0,90,180,270,45".into(),
                "--elevation".into(),
                "20".into(),
                "--width".into(),
                size.clone(),
                "--height".into(),
                size,
                "--supersample".into(),
                "1".into(),
                "--backend".into(),
                "cpu".into(),
                "--precision".into(),
                "exact".into(),
                "--lighting".into(),
                "flat-v1".into(),
                "--background".into(),
                "transparent".into(),
                "--threads".into(),
                "1".into(),
                "--stream-mesh".into(),
                "off".into(),
                "--json".into(),
            ],
            directory,
            "render",
        )?;
        let mut views = Vec::new();
        let mut changed = false;
        for yaw in YAWS {
            let name = format!("view-{yaw}.png");
            let image = read_png(&directory.join(&name))?;
            let visible = image
                .pixels
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|pixel| pixel[3] != 0)
                .count();
            if image.width != settings["size"].as_u64().unwrap() as u32
                || image.height != image.width
                || visible == 0
            {
                return Err(Error::message(format!(
                    "blank or wrong-sized image: {name}"
                )));
            }
            let mut view = json!({"yaw":yaw,"image":name,"visiblePixels":visible,
            "pixelHash":sha256(&image.pixels).to_hex()});
            if let (Some(baseline), Some(previous_case)) = (baseline, previous_case) {
                let expected = read_png(&baseline.join(&case.id).join(&name))?;
                let previous_views = previous_case["views"].as_array().unwrap();
                let evidence = previous_views
                    .iter()
                    .find(|view| view["yaw"] == yaw)
                    .ok_or_else(|| Error::message("baseline camera evidence missing"))?;
                if evidence["pixelHash"] != sha256(&expected.pixels).to_hex() {
                    return Err(Error::message(
                        "baseline PNG differs from recorded pixel hash",
                    ));
                }
                let diff = compare_pixels(&expected, &image)?;
                changed |= diff.changed_pixels != 0;
                if diff.changed_pixels != 0 {
                    write_png(&directory.join(format!("diff-{yaw}.png")), &diff.image)?;
                }
                write_png(&directory.join(format!("baseline-{yaw}.png")), &expected)?;
                view["comparison"] = serde_json::to_value(diff)?;
            }
            views.push(view);
        }
        let gaps = [
            "unknown",
            "version_fallback",
            "variant_fallback",
            "uncovered_selectors",
            "missing_textures",
        ]
        .iter()
        .any(|key| {
            audit[key]
                .as_object()
                .is_none_or(|entries| !entries.is_empty())
        });
        Ok(
            json!({"id":case.id,"file":case.file,"context":context,"audit":audit,"views":views,
        "entities":case.entities,"blockEntities":case.block_entities,
        "auditStatus":if gaps {"gaps"} else {"passed"},
        "regression":if changed {"changed"} else if baseline.is_some() {"identical"} else {"not-compared"},
        "visualApproval":"pending-original-reference",
        "blockEntityDetails":if case.block_entities > 0 {"incomplete"} else {"not-applicable"}}),
        )
    }
}

fn validate_inspect(case: &Case, inspect: &Value) -> Result<()> {
    if inspect["metadata"]["minecraftDataVersion"] != case.data_version
        || inspect["statistics"]["entities"] != case.entities
        || inspect["statistics"]["blockEntities"] != case.block_entities
    {
        return Err(Error::message(
            "fixture data version or entity counts differ from the corpus contract",
        ));
    }
    Ok(())
}

fn command_json(binary: &Path, args: &[String], directory: &Path, stage: &str) -> Result<Value> {
    fs::write(
        directory.join(format!("{stage}-command.json")),
        serde_json::to_vec_pretty(args)?,
    )?;
    let output = process::output(Command::new(binary).args(args))?;
    fs::write(
        directory.join(format!("{stage}.stderr.txt")),
        &output.stderr,
    )?;
    fs::write(directory.join(format!("{stage}.json")), &output.stdout)?;
    if !output.status.success() {
        return Err(Error::message(format!(
            "{stage} failed ({}): {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        )));
    }
    serde_json::from_slice(&output.stdout).map_err(Error::from)
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

#[cfg(test)]
mod tests;
