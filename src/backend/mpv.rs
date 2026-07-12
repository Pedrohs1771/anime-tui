use std::error::Error;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[cfg(unix)]
use serde_json::{Value, json};
#[cfg(unix)]
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
#[cfg(unix)]
use tokio::net::UnixStream;
#[cfg(unix)]
use tokio::time::{sleep, timeout};

pub struct MpvIpc {
    socket_path: PathBuf,
}

pub fn mpv_arguments(socket_path: &Path, video_url: &str, resume_seconds: Option<f64>) -> Vec<String> {
    let mut arguments = vec![
        "--force-window=immediate".to_string(),
        "--fullscreen=no".to_string(),
        "--autofit=1280x720".to_string(),
        "--geometry=50%:50%".to_string(),
        "--keepaspect-window=yes".to_string(),
        "--hwdec=auto-safe".to_string(),
        "--scale=ewa_lanczossharp".to_string(),
        "--cscale=ewa_lanczossharp".to_string(),
        "--dscale=mitchell".to_string(),
        "--ytdl=no".to_string(),
        "--referrer=https://animefire.io/".to_string(),
        "--http-header-fields=Origin: https://animefire.io".to_string(),
        format!("--input-ipc-server={}", socket_path.display()),
    ];
    if let Some(seconds) = resume_seconds.filter(|seconds| *seconds > 0.0) {
        arguments.push(format!("--start={seconds:.3}"));
    }
    arguments.push("--".to_string());
    arguments.push(video_url.to_string());
    arguments
}

pub fn unique_socket_path() -> PathBuf {
    std::env::temp_dir().join(format!("anime-tui-mpv-{}-{}.sock", std::process::id(), rand::random::<u64>()))
}

impl MpvIpc {
    pub fn new(socket_path: impl Into<PathBuf>) -> Self {
        Self {
            socket_path: socket_path.into(),
        }
    }

    #[cfg(unix)]
    async fn get_number_property(&self, property: &str, request_id: u64) -> Result<f64, Box<dyn Error + Send + Sync>> {
        let mut stream = UnixStream::connect(&self.socket_path).await?;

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
            if response.get("request_id").and_then(Value::as_u64) == Some(request_id)
                && let Some(position) = response.get("data").and_then(Value::as_f64)
            {
                return Ok(position);
            }
        }
    }

    #[cfg(unix)]
    pub async fn get_time_pos(&self) -> Result<f64, Box<dyn Error + Send + Sync>> {
        self.get_number_property("time-pos", 1).await
    }

    #[cfg(unix)]
    pub async fn get_percent_pos(&self) -> Result<f64, Box<dyn Error + Send + Sync>> {
        self.get_number_property("percent-pos", 2).await
    }

    #[cfg(unix)]
    pub async fn track_progress<F>(&self, mut callback: F)
    where
        F: FnMut(f64, Option<f64>) + Send + 'static,
    {
        let mut failures = 0_u8;
        loop {
            let position = match self.get_time_pos().await {
                Ok(position) => {
                    failures = 0;
                    position
                },
                Err(_) => {
                    failures += 1;
                    if failures >= 10 {
                        break;
                    }
                    sleep(Duration::from_millis(500)).await;
                    continue;
                },
            };
            callback(position, self.get_percent_pos().await.ok());
            sleep(Duration::from_millis(500)).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn mpv_arguments_enable_video_and_preserve_the_episode_url() {
        let args = mpv_arguments(Path::new("/tmp/anime-tui-test.sock"), "https://example.test/episode/1", Some(42.5));

        assert!(!args.iter().any(|arg| arg == "--no-video"));
        assert!(args.iter().any(|arg| arg == "--force-window=immediate"));
        assert!(args.iter().any(|arg| arg == "--fullscreen=no"));
        assert!(args.iter().any(|arg| arg == "--autofit=1280x720"));
        assert!(args.iter().any(|arg| arg == "--geometry=50%:50%"));
        assert!(args.iter().any(|arg| arg == "--referrer=https://animefire.io/"));
        assert!(args.iter().any(|arg| arg == "--http-header-fields=Origin: https://animefire.io"));
        assert!(args.iter().any(|arg| arg == "--scale=ewa_lanczossharp"));
        assert!(args.iter().any(|arg| arg == "--start=42.500"));
        assert_eq!(Some(&"https://example.test/episode/1".to_string()), args.last());
    }
}
