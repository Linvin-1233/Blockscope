use super::{
    gif_encode_args, gif_palette_args, mp4_args, remove_stale_output_temps,
    remove_stale_output_temps_before,
};
use crate::encoder::VideoSettings;
use crate::ffmpeg::{Encoder, Quality, ResolvedEncoder, VideoFormat};
use std::path::Path;
use std::time::{Duration, SystemTime};

fn settings(format: VideoFormat, transparent: bool, looped: bool) -> VideoSettings {
    VideoSettings {
        width: 64,
        height: 32,
        fps: 24,
        format,
        quality: Quality::Medium,
        encoder: Encoder::Software,
        looped,
        transparent,
        threads: 8,
    }
}

fn strings(args: &[std::ffi::OsString]) -> Vec<String> {
    args.iter()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect()
}

fn resolved(encoder: Encoder) -> ResolvedEncoder {
    ResolvedEncoder::new(encoder, encoder.ffmpeg_name().unwrap_or("gif"))
}

#[test]
fn mp4_args_encode_rgba_to_h264_with_faststart() {
    let args = mp4_args(
        &settings(VideoFormat::Mp4, false, true),
        resolved(Encoder::Software),
        Path::new("out.mp4"),
    );
    let text = strings(&args);
    assert!(text.windows(2).any(|pair| pair == ["-c:v", "libx264"]));
    assert!(text.windows(2).any(|pair| pair == ["-pix_fmt", "yuv420p"]));
    assert!(
        text.windows(2)
            .any(|pair| pair == ["-movflags", "+faststart"])
    );
    assert!(text.windows(2).any(|pair| pair == ["-framerate", "24"]));
    assert!(text.windows(2).any(|pair| pair == ["-crf", "23"]));
    assert!(text.windows(2).any(|pair| pair == ["-threads", "2"]));
}

#[test]
fn hardware_encoders_use_their_own_quality_flags() {
    let nvenc = strings(&mp4_args(
        &settings(VideoFormat::Mp4, false, true),
        resolved(Encoder::Nvenc),
        Path::new("out.mp4"),
    ));
    assert!(nvenc.windows(2).any(|pair| pair == ["-c:v", "h264_nvenc"]));
    assert!(nvenc.windows(2).any(|pair| pair == ["-cq", "28"]));
    assert!(!nvenc.windows(2).any(|pair| pair == ["-crf", "23"]));
    assert!(!nvenc.iter().any(|arg| arg == "-threads"));

    let qsv = strings(&mp4_args(
        &settings(VideoFormat::Mp4, false, true),
        resolved(Encoder::Qsv),
        Path::new("out.mp4"),
    ));
    assert!(qsv.windows(2).any(|pair| pair == ["-global_quality", "23"]));

    let amf = strings(&mp4_args(
        &settings(VideoFormat::Mp4, false, true),
        resolved(Encoder::Amf),
        Path::new("out.mp4"),
    ));
    assert!(amf.windows(2).any(|pair| pair == ["-quality", "balanced"]));
    assert!(amf.windows(2).any(|pair| pair == ["-qp_i", "23"]));

    let videotoolbox = strings(&mp4_args(
        &settings(VideoFormat::Mp4, false, true),
        resolved(Encoder::VideoToolbox),
        Path::new("out.mp4"),
    ));
    assert!(videotoolbox.windows(2).any(|pair| pair == ["-q:v", "65"]));

    let vaapi = strings(&mp4_args(
        &settings(VideoFormat::Mp4, false, true),
        resolved(Encoder::Vaapi),
        Path::new("out.mp4"),
    ));
    assert!(
        vaapi
            .windows(2)
            .any(|pair| pair == ["-vaapi_device", "/dev/dri/renderD128"])
    );
    assert!(
        vaapi
            .windows(2)
            .any(|pair| pair == ["-vf", "format=nv12,hwupload"])
    );
    assert!(!vaapi.windows(2).any(|pair| pair == ["-pix_fmt", "yuv420p"]));
}

#[test]
fn gif_args_reserve_transparency_and_use_loop_flag() {
    let settings = settings(VideoFormat::Gif, true, true);
    let palette = gif_palette_args(
        &settings,
        Path::new("frames.rgba"),
        Path::new("palette.png"),
    );
    assert!(
        palette
            .iter()
            .any(|arg| arg.to_string_lossy().contains("reserve_transparent=1"))
    );
    let encode = gif_encode_args(
        &settings,
        Path::new("frames.rgba"),
        Path::new("palette.png"),
        Path::new("out.gif"),
    );
    let text: Vec<String> = encode
        .iter()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    assert!(text.windows(2).any(|pair| pair == ["-loop", "0"]));
    assert!(text.iter().any(|arg| arg.contains("alpha_threshold=128")));
}

#[test]
fn stale_output_temps_for_the_same_stem_are_removed() {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("clip.mp4");
    let stale = dir.path().join(".clip.blockscope-42-0.mp4");
    let stale_gif = dir.path().join(".clip.blockscope-42-1.gif");
    let unrelated = dir.path().join(".other.blockscope-42-0.mp4");
    let old = SystemTime::now() - Duration::from_secs(2 * 60 * 60);
    for path in [&stale, &stale_gif, &unrelated] {
        let file = std::fs::File::create(path).unwrap();
        file.set_modified(old).unwrap();
    }

    remove_stale_output_temps_before(&output, "mp4", SystemTime::now());
    assert!(!stale.exists());
    assert!(stale_gif.exists());
    assert!(unrelated.exists());

    remove_stale_output_temps_before(&output, "gif", SystemTime::now());
    assert!(!stale_gif.exists());
}

#[test]
fn a_running_jobs_fresh_temp_file_is_never_removed() {
    // Two jobs for the same stem must not delete each other's temp file,
    // even though the final output path is still unsupported concurrently.
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("clip.mp4");
    let live = dir.path().join(".clip.blockscope-43-0.mp4");
    std::fs::write(&live, b"x").unwrap();

    remove_stale_output_temps(&output, "mp4");
    assert!(live.exists());
}

#[test]
fn validation_rejects_odd_mp4_and_transparent_mp4() {
    let mut settings = settings(VideoFormat::Mp4, false, true);
    settings.width = 65;
    assert!(settings.validate().is_err());
    settings.width = 64;
    settings.transparent = true;
    assert!(settings.validate().is_err());
}

fn quick_child() -> std::process::Child {
    #[cfg(windows)]
    let mut command = {
        let mut command = std::process::Command::new("cmd");
        command.args(["/c", "exit", "0"]);
        command
    };
    #[cfg(not(windows))]
    let mut command = std::process::Command::new("true");
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap()
}

fn sleeping_child() -> std::process::Child {
    #[cfg(windows)]
    let mut command = {
        let mut command = std::process::Command::new("cmd");
        command.args(["/c", "ping", "-n", "60", "127.0.0.1"]);
        command
    };
    #[cfg(not(windows))]
    let mut command = {
        let mut command = std::process::Command::new("sleep");
        command.arg("60");
        command
    };
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap()
}

#[test]
fn wait_with_timeout_returns_a_finished_child() {
    let mut child = quick_child();
    let status = super::wait_with_timeout(&mut child, Duration::from_secs(10)).unwrap();
    assert!(status.success());
}

#[test]
fn wait_with_timeout_kills_a_stalled_child() {
    let mut child = sleeping_child();
    let error = super::wait_with_timeout(&mut child, Duration::from_millis(150)).unwrap_err();
    assert!(
        error.to_string().contains("did not finish"),
        "unexpected error: {error}"
    );
}

#[test]
fn the_watchdog_kills_a_child_that_stops_consuming_frames() {
    use std::sync::Arc;

    let (watchdog, thread) =
        super::EncodeWatchdog::start(sleeping_child(), Duration::from_millis(100));
    std::thread::sleep(Duration::from_millis(700));
    assert!(
        watchdog.was_killed(),
        "the idle child must be killed by the watchdog"
    );
    assert!(
        watchdog.take_child().is_none(),
        "the child handle is reaped"
    );
    watchdog.stop();
    let _ = thread.join();
    let _: Arc<super::EncodeWatchdog> = watchdog;
}
