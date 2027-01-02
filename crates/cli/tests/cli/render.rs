use super::*;

#[test]
fn local_supersampling_reaches_32768_without_disabling_other_limits() {
    let missing = "missing.litematic";
    for flags in [
        vec!["--size", "8k", "--stream-mesh", "off"],
        vec!["--size", "16k"],
        vec!["--size", "32k", "--views", "45,225"],
        vec!["--size", "32768", "--ss", "4"],
        vec!["--width", "8192", "--height", "8192", "--ss", "4"],
        vec!["--size", "4096"],
        vec!["--size", "4096", "--ss", "4"],
    ] {
        let result = run(&[&[missing][..], &flags].concat());
        assert_eq!(result.status.code(), Some(2));
        let err = String::from_utf8_lossy(&result.stderr);
        assert!(err.contains("IO_ERROR"), "{err}");
    }
    for extra in [["--stream-mesh", "off"], ["--backend", "gpu"]] {
        let result = run(&[missing, "--size", "4096", extra[0], extra[1]]);
        let err = String::from_utf8_lossy(&result.stderr);
        assert!(
            err.contains("OUTPUT_TOO_LARGE") && err.contains("--supersample 1"),
            "{err}"
        );
    }
    for mode in ["--quantize-mesh", "--backend=gpu", "--terminal"] {
        let result = run(&[missing, "--size", "32k", mode, "--force-limits"]);
        let err = String::from_utf8_lossy(&result.stderr);
        assert!(
            err.contains("OUTPUT_TOO_LARGE") && err.contains("CPU"),
            "{err}"
        );
    }
    let result = run(&[missing, "--size", "32769", "--force-limits"]);
    let err = String::from_utf8_lossy(&result.stderr);
    assert!(
        err.contains("32769x32769") && err.contains("33") && err.contains("32768"),
        "{err}"
    );
    let help = run(&["-h"]);
    let text = String::from_utf8_lossy(&help.stdout);
    assert!(text.contains("--supersample") && text.contains("--ss") && text.contains("smoother"));
}

#[test]
fn render_rejects_too_many_views_before_reading_the_file() {
    let views = std::iter::repeat_n("45", 65).collect::<Vec<_>>().join(",");
    let output = run(&["missing.litematic", "--views", &views]);

    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("INVALID_RENDER_OPTIONS: views must contain at most"),
        "{stderr}"
    );
}

#[test]
fn streamed_mesh_matches_full_render() {
    let file = write_fixture(&basic_fixture());
    let path = file.path().to_str().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let normal_path = dir.path().join("normal.png");
    let streamed_path = dir.path().join("streamed.png");

    let normal = run(&[
        path,
        "--output",
        normal_path.to_str().unwrap(),
        "--width",
        "64",
        "--height",
        "64",
        "--stream-mesh=off",
    ]);
    let streamed = run(&[
        path,
        "--output",
        streamed_path.to_str().unwrap(),
        "--width",
        "64",
        "--height",
        "64",
        "--stream-mesh",
    ]);

    assert!(normal.status.success());
    assert!(streamed.status.success());
    assert_eq!(
        fs::read(&normal_path).unwrap(),
        fs::read(&streamed_path).unwrap()
    );
}

#[cfg(feature = "gpu")]
#[test]
fn gpu_streamed_mesh_matches_gpu_full_render() {
    let file = write_fixture(&basic_fixture());
    let path = file.path().to_str().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let full_path = dir.path().join("gpu-full.png");

    let full = run(&[
        path,
        "--output",
        full_path.to_str().unwrap(),
        "--width",
        "64",
        "--height",
        "64",
        "--backend",
        "gpu",
        "--stream-mesh=off",
    ]);
    if !full.status.success()
        && String::from_utf8_lossy(&full.stderr).contains("BACKEND_UNAVAILABLE")
    {
        eprintln!("skipping GPU streaming CLI test: no adapter");
        return;
    }
    assert!(
        full.status.success(),
        "gpu full render failed: {}",
        String::from_utf8_lossy(&full.stderr)
    );

    for mode in ["on", "auto"] {
        let output_path = dir.path().join(format!("gpu-streamed-{mode}.png"));
        let streamed = run(&[
            path,
            "--output",
            output_path.to_str().unwrap(),
            "--width",
            "64",
            "--height",
            "64",
            "--backend",
            "gpu",
            &format!("--stream-mesh={mode}"),
        ]);
        assert!(
            streamed.status.success(),
            "gpu streamed ({mode}) render failed: {}",
            String::from_utf8_lossy(&streamed.stderr)
        );
        assert_eq!(
            fs::read(&full_path).unwrap(),
            fs::read(&output_path).unwrap()
        );
    }
}

#[test]
fn default_mesh_streaming_matches_full_render() {
    let file = write_fixture(&basic_fixture());
    let path = file.path().to_str().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let full_path = dir.path().join("full.png");
    let default_path = dir.path().join("default.png");

    let full = run(&[
        path,
        "--output",
        full_path.to_str().unwrap(),
        "--width",
        "64",
        "--height",
        "64",
        "--stream-mesh=off",
    ]);
    let default = run(&[
        path,
        "--output",
        default_path.to_str().unwrap(),
        "--width",
        "64",
        "--height",
        "64",
    ]);

    assert!(full.status.success());
    assert!(default.status.success());
    assert_eq!(
        fs::read(&full_path).unwrap(),
        fs::read(&default_path).unwrap()
    );
}

#[test]
fn render_writes_png() {
    let file = write_fixture(&basic_fixture());
    let path = file.path().to_str().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let output_path = dir.path().join("render.png");

    let output = run(&[
        path,
        "--verbose",
        "--output",
        output_path.to_str().unwrap(),
        "--width",
        "64",
        "--height",
        "64",
    ]);

    assert!(output.status.success());
    let bytes = fs::read(&output_path).unwrap();
    assert!(bytes.starts_with(&[0x89, b'P', b'N', b'G']));

    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("output:"));
    assert!(stdout.contains("triangles:"));
}

#[test]
fn render_accepts_fast_precision() {
    let file = write_fixture(&basic_fixture());
    let path = file.path().to_str().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let output_path = dir.path().join("fast.png");

    let output = run(&[
        path,
        "--output",
        output_path.to_str().unwrap(),
        "--width",
        "64",
        "--height",
        "64",
        "--precision",
        "fast",
    ]);

    assert!(output.status.success());
    let bytes = fs::read(&output_path).unwrap();
    assert!(bytes.starts_with(&[0x89, b'P', b'N', b'G']));
}

#[test]
fn render_rejects_unknown_precision() {
    let file = write_fixture(&basic_fixture());
    let path = file.path().to_str().unwrap();

    let output = run(&[path, "--precision", "bogus"]);

    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("INVALID_RENDER_OPTIONS: unknown precision 'bogus'"),
        "{stderr}"
    );
}

#[test]
fn parallel_views_match_sequential_outputs() {
    let file = write_fixture(&basic_fixture());
    let path = file.path().to_str().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let parallel_path = dir.path().join("parallel.png");
    let single_45 = dir.path().join("single-45.png");
    let single_225 = dir.path().join("single-225.png");

    let parallel = run(&[
        path,
        "--output",
        parallel_path.to_str().unwrap(),
        "--views",
        "45,225",
        "--width",
        "64",
        "--height",
        "64",
        "--threads",
        "2",
    ]);
    let sequential_45 = run(&[
        path,
        "--output",
        single_45.to_str().unwrap(),
        "--yaw",
        "45",
        "--width",
        "64",
        "--height",
        "64",
        "--threads",
        "2",
    ]);
    let sequential_225 = run(&[
        path,
        "--output",
        single_225.to_str().unwrap(),
        "--yaw",
        "225",
        "--width",
        "64",
        "--height",
        "64",
        "--threads",
        "2",
    ]);

    assert!(parallel.status.success());
    assert!(sequential_45.status.success());
    assert!(sequential_225.status.success());
    assert_eq!(
        fs::read(dir.path().join("parallel-45.png")).unwrap(),
        fs::read(&single_45).unwrap()
    );
    assert_eq!(
        fs::read(dir.path().join("parallel-225.png")).unwrap(),
        fs::read(&single_225).unwrap()
    );
}

#[test]
fn render_multi_view_writes_two_files() {
    let file = write_fixture(&basic_fixture());
    let path = file.path().to_str().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let output_path = dir.path().join("render.png");

    let output = run(&[
        path,
        "--output",
        output_path.to_str().unwrap(),
        "--views",
        "45,225",
        "--width",
        "64",
        "--height",
        "64",
        "--supersample",
        "1",
    ]);

    assert!(output.status.success());
    assert!(dir.path().join("render-45.png").exists());
    assert!(dir.path().join("render-225.png").exists());
}

#[cfg(feature = "gpu")]
#[test]
fn gpu_multi_view_matches_sequential_views() {
    let file = write_fixture(&basic_fixture());
    let path = file.path().to_str().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let batched_path = dir.path().join("batched.png");
    let batched = run(&[
        path,
        "--output",
        batched_path.to_str().unwrap(),
        "--width",
        "64",
        "--height",
        "64",
        "--backend",
        "gpu",
        "--views",
        "45,225",
    ]);
    if !batched.status.success()
        && String::from_utf8_lossy(&batched.stderr).contains("BACKEND_UNAVAILABLE")
    {
        eprintln!("skipping GPU multi-view CLI test: no adapter");
        return;
    }
    assert!(
        batched.status.success(),
        "gpu multi-view failed: {}",
        String::from_utf8_lossy(&batched.stderr)
    );

    for yaw in ["45", "225"] {
        let single_path = dir.path().join(format!("single-{yaw}.png"));
        let single = run(&[
            path,
            "--output",
            single_path.to_str().unwrap(),
            "--width",
            "64",
            "--height",
            "64",
            "--backend",
            "gpu",
            "--yaw",
            yaw,
        ]);
        assert!(single.status.success());
        let batched_view = dir.path().join(format!("batched-{yaw}.png"));
        assert_eq!(
            fs::read(&single_path).unwrap(),
            fs::read(&batched_view).unwrap()
        );
    }
}

#[test]
fn render_json_parses() {
    let file = write_fixture(&basic_fixture());
    let path = file.path().to_str().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let output_path = dir.path().join("render.png");

    let output = run(&[
        path,
        "--output",
        output_path.to_str().unwrap(),
        "--width",
        "64",
        "--height",
        "64",
        "--json",
    ]);

    assert!(output.status.success());
    let stats: RenderStatistics = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(stats.width, 64);
    assert_eq!(stats.height, 64);
    assert_eq!(stats.supersample, 2);
    assert_eq!(stats.internal_width, 128);
    assert!(stats.triangles > 0);
    assert_eq!(
        stats.backend_used,
        blockscope_render::RenderBackend::Cpu,
        "auto must keep a small reference scene on the CPU"
    );
}

#[test]
fn render_rejects_invalid_options() {
    let file = write_fixture(&basic_fixture());
    let path = file.path().to_str().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let output_path = dir.path().join("render.png");

    let output = run(&[
        path,
        "--output",
        output_path.to_str().unwrap(),
        "--background",
        "not-a-color",
    ]);
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("INVALID_RENDER_OPTIONS")
    );

    let output = run(&[
        path,
        "--output",
        output_path.to_str().unwrap(),
        "--lighting",
        "unknown",
    ]);
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("INVALID_RENDER_OPTIONS")
    );

    let output = run(&[
        path,
        "--output",
        output_path.to_str().unwrap(),
        "--texture-filter",
        "magic",
    ]);
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("INVALID_RENDER_OPTIONS")
    );
}

#[test]
fn render_rejects_unknown_backend() {
    let output = run(&["missing.litematic", "--backend", "quantum"]);
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("INVALID_RENDER_OPTIONS: unknown backend 'quantum'"),
        "{stderr}"
    );
}

#[cfg(feature = "gpu")]
#[test]
fn render_gpu_backend_matches_cpu_pixels() {
    let file = write_fixture(&basic_fixture());
    let path = file.path().to_str().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let cpu_path = dir.path().join("cpu.png");
    let gpu_path = dir.path().join("gpu.png");

    let cpu = run(&[
        path,
        "--output",
        cpu_path.to_str().unwrap(),
        "--width",
        "64",
        "--height",
        "64",
        "--backend",
        "cpu",
    ]);
    assert!(cpu.status.success());

    let gpu = run(&[
        path,
        "--output",
        gpu_path.to_str().unwrap(),
        "--verbose",
        "--width",
        "64",
        "--height",
        "64",
        "--backend",
        "gpu",
    ]);
    if !gpu.status.success() {
        let stderr = String::from_utf8(gpu.stderr).unwrap();
        if stderr.contains("BACKEND_UNAVAILABLE") {
            eprintln!("skipping GPU CLI test: {stderr}");
            return;
        }
        panic!("GPU render failed: {stderr}");
    }
    let stdout = String::from_utf8(gpu.stdout).unwrap();
    assert!(stdout.contains("backend: gpu"), "{stdout}");

    let decode = |path: &std::path::Path| {
        let file = std::fs::File::open(path).unwrap();
        let decoder = png::Decoder::new(std::io::BufReader::new(file));
        let mut reader = decoder.read_info().unwrap();
        let size = reader.output_buffer_size().expect("png output size");
        let mut bytes: Vec<u8> = vec![0; size];
        let info = reader.next_frame(&mut bytes).unwrap();
        bytes.truncate(info.buffer_size());
        bytes
    };
    let cpu_pixels = decode(&cpu_path);
    let gpu_pixels = decode(&gpu_path);
    assert_eq!(cpu_pixels.len(), gpu_pixels.len());
    let max_delta = cpu_pixels
        .iter()
        .zip(&gpu_pixels)
        .map(|(left, right)| left.abs_diff(*right))
        .max()
        .unwrap_or(0);
    assert!(max_delta <= 2, "max channel delta {max_delta}");
}

#[test]
fn render_gpu_backend_requires_a_gpu_build() {
    let file = write_fixture(&basic_fixture());
    let path = file.path().to_str().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let output_path = dir.path().join("gpu.png");
    let output = run(&[
        path,
        "--output",
        output_path.to_str().unwrap(),
        "--width",
        "64",
        "--height",
        "64",
        "--backend",
        "gpu",
    ]);

    if cfg!(feature = "gpu") {
        // A GPU build may legitimately render; the unavailable path is covered
        // by the parity test on hosts without an adapter.
        return;
    }
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("BACKEND_UNAVAILABLE"), "{stderr}");
    assert!(!output_path.exists());
}

#[test]
fn render_allows_streaming_with_a_gpu_backend() {
    let file = write_fixture(&basic_fixture());
    let dir = tempfile::tempdir().unwrap();
    let output_path = dir.path().join("gpu-streamed.png");
    let output = run(&[
        file.path().to_str().unwrap(),
        "--output",
        output_path.to_str().unwrap(),
        "--backend",
        "gpu",
        "--stream-mesh",
    ]);
    let stderr = String::from_utf8(output.stderr).unwrap();
    if output.status.success() {
        assert!(output_path.exists());
    } else {
        assert!(stderr.contains("BACKEND_UNAVAILABLE"), "{stderr}");
        assert!(
            !stderr.contains("GPU backends do not support --stream-mesh"),
            "{stderr}"
        );
        assert!(!output_path.exists());
    }
}
