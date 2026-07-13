use std::error::Error;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[cfg(unix)]
use serde_json::{Value, json};
#[cfg(any(unix, windows))]
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
#[cfg(unix)]
use tokio::net::UnixStream;
#[cfg(windows)]
use tokio::net::windows::named_pipe::ClientOptions;
#[cfg(any(unix, windows))]
use tokio::time::{sleep, timeout};

use crate::backend::preferences::{PlaybackPreferences, UpscalePreset, shader_paths};
use crate::backend::stream::StreamCandidate;

pub struct MpvIpc {
    socket_path: PathBuf,
}

pub fn mpv_arguments(
    socket_path: &Path,
    input_config_path: &Path,
    stream: &StreamCandidate,
    resume_seconds: Option<f64>,
    preferences: &PlaybackPreferences,
) -> Vec<String> {
    let mut arguments = vec![
        "--no-config".to_string(),
        "--force-window=immediate".to_string(),
        "--fullscreen=no".to_string(),
        "--autofit=1280x720".to_string(),
        "--geometry=50%:50%".to_string(),
        "--keepaspect-window=yes".to_string(),
        "--keepaspect=yes".to_string(),
        format!("--hwdec={}", if preferences.hardware_decoding { "auto-safe" } else { "no" }),
        "--cache=yes".to_string(),
        "--cache-pause-initial=no".to_string(),
        "--cache-on-disk=no".to_string(),
        "--demuxer-readahead-secs=5".to_string(),
        "--demuxer-max-bytes=64MiB".to_string(),
        "--autoload-files=no".to_string(),
        "--audio-file-auto=no".to_string(),
        "--sub-auto=no".to_string(),
        "--gpu-shader-cache=yes".to_string(),
        "--scale=ewa_lanczossharp".to_string(),
        "--cscale=ewa_lanczossharp".to_string(),
        "--dscale=mitchell".to_string(),
        "--ytdl=no".to_string(),
        format!("--input-ipc-server={}", socket_path.display()),
        format!("--input-conf={}", input_config_path.display()),
    ];
    arguments.extend(stream.headers.iter().map(|header| {
        if header.name.eq_ignore_ascii_case("user-agent") {
            format!("--user-agent={}", header.value)
        } else {
            format!("--http-header-fields-append={}", header.as_mpv_value())
        }
    }));
    for audio in &stream.audio {
        if let Some(url) = &audio.url {
            arguments.push(format!("--audio-file={url}"));
        }
    }
    for subtitle in &stream.subtitles {
        arguments.push(format!("--sub-file={}", subtitle.url));
    }
    if let Some(paths) = shader_paths(preferences.upscale) {
        arguments.push("--vo=gpu-next".to_string());
        arguments.extend(paths.into_iter().map(|path| format!("--glsl-shader={}", path.display())));
        match preferences.upscale {
            UpscalePreset::Off | UpscalePreset::Low => {},
            UpscalePreset::Medium => {
                arguments.push("--deband=yes".to_string());
                arguments.push("--deband-iterations=2".to_string());
            },
            UpscalePreset::High => {
                arguments.push("--deband=yes".to_string());
                arguments.push("--deband-iterations=4".to_string());
                arguments.push("--deband-threshold=32".to_string());
                arguments.push("--deband-range=24".to_string());
                arguments.push("--deband-grain=16".to_string());
                arguments.push("--correct-downscaling=yes".to_string());
                arguments.push("--linear-downscaling=yes".to_string());
                arguments.push("--sigmoid-upscaling=yes".to_string());
                arguments.push("--scale-antiring=0.8".to_string());
                arguments.push("--cscale-antiring=0.8".to_string());
                arguments.push("--interpolation=yes".to_string());
                arguments.push("--tscale=oversample".to_string());
            },
        }
    }
    if let Some(seconds) = resume_seconds.filter(|seconds| *seconds > 0.0) {
        arguments.push(format!("--start={seconds:.3}"));
    }
    arguments.push("--".to_string());
    arguments.push(stream.url.to_string());
    arguments
}

#[cfg(unix)]
pub fn unique_socket_path() -> PathBuf {
    std::env::temp_dir().join(format!("anime-tui-mpv-{}-{}.sock", std::process::id(), rand::random::<u64>()))
}

#[cfg(windows)]
pub fn unique_socket_path() -> PathBuf {
    PathBuf::from(format!(r"\\.\pipe\anime-tui-mpv-{}-{}", std::process::id(), rand::random::<u64>()))
}

pub fn unique_input_config_path() -> PathBuf {
    std::env::temp_dir().join(format!("anime-tui-mpv-input-{}-{}.conf", std::process::id(), rand::random::<u64>()))
}

impl MpvIpc {
    pub fn new(socket_path: impl Into<PathBuf>) -> Self {
        Self {
            socket_path: socket_path.into(),
        }
    }

    #[cfg(any(unix, windows))]
    async fn query_value<S>(mut stream: S, property: &str, request_id: u64) -> Result<Value, Box<dyn Error + Send + Sync>>
    where
        S: AsyncRead + AsyncWrite + Unpin,
    {
        let command = json!({"command": ["get_property", property], "request_id": request_id}).to_string();
        stream.write_all(command.as_bytes()).await?;
        stream.write_all(b"\n").await?;

        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        loop {
            line.clear();
            let bytes_read = timeout(Duration::from_secs(2), reader.read_line(&mut line)).await??;
            if bytes_read == 0 {
                return Err("mpv closed the IPC connection".into());
            }
            let response: Value = serde_json::from_str(line.trim())?;
            if response.get("request_id").and_then(Value::as_u64) == Some(request_id) {
                if response.get("error").and_then(Value::as_str) != Some("success") {
                    return Err(format!("mpv rejected property {property}: {response}").into());
                }
                return Ok(response.get("data").cloned().unwrap_or(Value::Null));
            }
        }
    }

    #[cfg(unix)]
    async fn get_number_property(&self, property: &str, request_id: u64) -> Result<f64, Box<dyn Error + Send + Sync>> {
        Self::query_value(UnixStream::connect(&self.socket_path).await?, property, request_id)
            .await?
            .as_f64()
            .ok_or_else(|| format!("mpv property {property} is not numeric").into())
    }

    #[cfg(windows)]
    async fn get_number_property(&self, property: &str, request_id: u64) -> Result<f64, Box<dyn Error + Send + Sync>> {
        let mut attempts = 0_u8;
        let stream = loop {
            match ClientOptions::new().open(&self.socket_path) {
                Ok(stream) => break stream,
                Err(_error) if attempts < 20 => {
                    attempts += 1;
                    sleep(Duration::from_millis(100)).await;
                },
                Err(error) => return Err(error.into()),
            }
        };
        Self::query_value(stream, property, request_id)
            .await?
            .as_f64()
            .ok_or_else(|| format!("mpv property {property} is not numeric").into())
    }

    #[cfg(unix)]
    async fn get_value_property(&self, property: &str, request_id: u64) -> Result<Value, Box<dyn Error + Send + Sync>> {
        Self::query_value(UnixStream::connect(&self.socket_path).await?, property, request_id).await
    }

    #[cfg(windows)]
    async fn get_value_property(&self, property: &str, request_id: u64) -> Result<Value, Box<dyn Error + Send + Sync>> {
        let mut attempts = 0_u8;
        let stream = loop {
            match ClientOptions::new().open(&self.socket_path) {
                Ok(stream) => break stream,
                Err(_error) if attempts < 20 => {
                    attempts += 1;
                    sleep(Duration::from_millis(100)).await;
                },
                Err(error) => return Err(error.into()),
            }
        };
        Self::query_value(stream, property, request_id).await
    }

    #[cfg(any(unix, windows))]
    pub async fn get_loaded_shader_count(&self) -> Result<usize, Box<dyn Error + Send + Sync>> {
        let value = self.get_value_property("glsl-shaders", 3).await?;
        Ok(value.as_array().map_or(0, Vec::len))
    }

    #[cfg(any(unix, windows))]
    pub async fn get_time_pos(&self) -> Result<f64, Box<dyn Error + Send + Sync>> {
        self.get_number_property("time-pos", 1).await
    }

    #[cfg(any(unix, windows))]
    pub async fn get_percent_pos(&self) -> Result<f64, Box<dyn Error + Send + Sync>> {
        self.get_number_property("percent-pos", 2).await
    }

    #[cfg(any(unix, windows))]
    pub async fn track_progress<F>(&self, mut callback: F) -> bool
    where
        F: FnMut(f64, Option<f64>) + Send + 'static,
    {
        let mut failures = 0_u8;
        let mut received_progress = false;
        loop {
            let position = match self.get_time_pos().await {
                Ok(position) => {
                    failures = 0;
                    position
                },
                Err(_) => {
                    failures += 1;
                    if failures >= 30 {
                        break;
                    }
                    sleep(Duration::from_millis(500)).await;
                    continue;
                },
            };
            received_progress = true;
            callback(position, self.get_percent_pos().await.ok());
            sleep(Duration::from_millis(500)).await;
        }
        received_progress
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn mpv_arguments_enable_video_and_preserve_the_episode_url() {
        let stream = StreamCandidate {
            provider: "test".to_string(),
            host: "example.test".to_string(),
            url: "https://example.test/episode/1".parse().unwrap(),
            quality: Some("1080p".to_string()),
            audio: vec![],
            subtitles: vec![],
            headers: vec![
                crate::backend::stream::HttpHeader::new("Referer", "https://provider.test/").unwrap(),
                crate::backend::stream::HttpHeader::new("User-Agent", "anime-tui-test-agent").unwrap(),
            ],
            expires_at: None,
        };
        let args = mpv_arguments(
            Path::new("/tmp/anime-tui-test.sock"),
            Path::new("/tmp/anime-tui-input.conf"),
            &stream,
            Some(42.5),
            &PlaybackPreferences::default(),
        );

        assert!(!args.iter().any(|arg| arg == "--no-video"));
        assert!(args.iter().any(|arg| arg == "--force-window=immediate"));
        assert!(args.iter().any(|arg| arg == "--no-config"));
        assert!(args.iter().any(|arg| arg == "--fullscreen=no"));
        assert!(args.iter().any(|arg| arg == "--autofit=1280x720"));
        assert!(args.iter().any(|arg| arg == "--geometry=50%:50%"));
        assert!(!args.iter().any(|arg| arg.contains("animefire")));
        assert!(
            args.iter()
                .any(|arg| arg == "--http-header-fields-append=Referer: https://provider.test/")
        );
        assert!(args.iter().any(|arg| arg == "--user-agent=anime-tui-test-agent"));
        assert!(args.iter().any(|arg| arg == "--scale=ewa_lanczossharp"));
        assert!(args.iter().any(|arg| arg == "--start=42.500"));
        assert_eq!(Some(&"https://example.test/episode/1".to_string()), args.last());
    }

    #[tokio::test]
    #[ignore = "requires ffmpeg, MPV and a working GPU backend"]
    async fn high_profile_loads_the_complete_bundled_shader_pipeline() {
        let id = rand::random::<u64>();
        let video_path = std::env::temp_dir().join(format!("anime-tui-upscale-{id}.mp4"));
        let socket_path = std::env::temp_dir().join(format!("anime-tui-upscale-{id}.sock"));
        let input_path = std::env::temp_dir().join(format!("anime-tui-upscale-{id}.conf"));
        let ffmpeg = tokio::process::Command::new("ffmpeg")
            .args(["-loglevel", "error", "-f", "lavfi", "-i", "testsrc2=size=640x360:rate=24", "-t", "4", "-y"])
            .arg(&video_path)
            .status()
            .await
            .expect("ffmpeg must be installed");
        assert!(ffmpeg.success());
        std::fs::write(&input_path, "").unwrap();
        let stream = StreamCandidate {
            provider: "upscale-probe".to_string(),
            host: "local".to_string(),
            url: reqwest::Url::from_file_path(&video_path).unwrap(),
            quality: Some("360p".to_string()),
            audio: vec![],
            subtitles: vec![],
            headers: vec![],
            expires_at: None,
        };
        let preferences = PlaybackPreferences {
            upscale: UpscalePreset::High,
            ..PlaybackPreferences::default()
        };
        let mut arguments = mpv_arguments(&socket_path, &input_path, &stream, None, &preferences);
        arguments.insert(arguments.len() - 2, "--loop-file=inf".to_string());
        let mut child = tokio::process::Command::new("mpv")
            .args(arguments)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("mpv must be installed");
        for _ in 0..40 {
            if socket_path.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let shaders = MpvIpc::new(&socket_path)
            .get_loaded_shader_count()
            .await
            .expect("MPV IPC must report shaders");
        child.kill().await.ok();
        std::fs::remove_file(video_path).ok();
        std::fs::remove_file(socket_path).ok();
        std::fs::remove_file(input_path).ok();

        assert_eq!(4, shaders);
    }
}
