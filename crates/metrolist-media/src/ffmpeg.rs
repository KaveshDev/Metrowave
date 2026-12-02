use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use crate::error::{MediaError, Result};

/// Lazy FFmpeg locator & subprocess bridge. Never spawned for normal audio playback or at startup.
#[derive(Debug, Clone)]
pub struct FfmpegRunner {
    pub ffmpeg_exe: PathBuf,
}

impl FfmpegRunner {
    pub fn discover() -> Result<Self> {
        if let Ok(explicit) = std::env::var("METROLIST_FFMPEG_PATH") {
            let p = PathBuf::from(explicit);
            if p.is_file() {
                return Ok(Self { ffmpeg_exe: p });
            }
        }
        if let Ok(exe) = std::env::current_exe()
            && let Some(dir) = exe.parent()
        {
            for candidate in [dir.join("ffmpeg.exe"), dir.join("bin").join("ffmpeg.exe")] {
                if candidate.is_file() {
                    return Ok(Self {
                        ffmpeg_exe: candidate,
                    });
                }
            }
        }
        let check = Command::new("ffmpeg")
            .arg("-version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        if check.is_ok_and(|s| s.success()) {
            return Ok(Self {
                ffmpeg_exe: PathBuf::from("ffmpeg"),
            });
        }
        Err(MediaError::Ffmpeg(
            "FFmpeg executable not found (install ffmpeg or set METROLIST_FFMPEG_PATH)".into(),
        ))
    }

    pub fn spawn_rgba_video_stream(
        &self,
        source: &str,
        width: u32,
        height: u32,
        looping: bool,
        start_secs: f64,
    ) -> Result<FfmpegVideoPipe> {
        let mut cmd = Command::new(&self.ffmpeg_exe);
        cmd.args(["-hide_banner", "-loglevel", "error"]);
        if start_secs > 0.0 {
            cmd.args(["-ss", &format!("{start_secs:.3}")]);
        }
        if looping {
            cmd.args(["-stream_loop", "-1"]);
        }
        let scale = format!(
            "scale={width}:{height}:force_original_aspect_ratio=decrease,pad={width}:{height}:(ow-iw)/2:(oh-ih)/2"
        );
        cmd.args([
            "-i", source, "-an", "-vf", &scale, "-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null());

        let child = cmd.spawn()?;
        Ok(FfmpegVideoPipe {
            child,
            frame_bytes: (width as usize) * (height as usize) * 4,
            width,
            height,
        })
    }

    pub fn transcode_audio(&self, input: &Path, output: &Path, format: &str) -> Result<()> {
        let codec = match format.to_ascii_lowercase().as_str() {
            "mp3" => &["-c:a", "libmp3lame", "-b:a", "320k"][..],
            "flac" => &["-c:a", "flac"][..],
            "m4a" | "aac" => &["-c:a", "aac", "-b:a", "256k"][..],
            "ogg" | "opus" => &["-c:a", "libopus", "-b:a", "192k"][..],
            _ => &["-c:a", "copy"][..],
        };
        let status = Command::new(&self.ffmpeg_exe)
            .arg("-y")
            .arg("-i")
            .arg(input)
            .args(codec)
            .arg(output)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()?;
        if !status.success() {
            return Err(MediaError::Ffmpeg(format!(
                "FFmpeg transcode exited with {status}"
            )));
        }
        Ok(())
    }
}

pub struct FfmpegVideoPipe {
    child: Child,
    frame_bytes: usize,
    pub width: u32,
    pub height: u32,
}

impl FfmpegVideoPipe {
    pub fn next_rgba_frame(&mut self) -> Result<Option<Vec<u8>>> {
        let Some(ref mut stdout) = self.child.stdout else {
            return Ok(None);
        };
        let mut buf = vec![0u8; self.frame_bytes];
        let mut read = 0usize;
        while read < buf.len() {
            match stdout.read(&mut buf[read..]) {
                Ok(0) => return Ok(None),
                Ok(n) => read += n,
                Err(e) => return Err(MediaError::Io(e)),
            }
        }
        Ok(Some(buf))
    }
}

impl Drop for FfmpegVideoPipe {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
