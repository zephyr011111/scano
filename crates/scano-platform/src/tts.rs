use crate::PlatformError;
use std::sync::{
    OnceLock,
    atomic::{AtomicU64, Ordering},
};
#[cfg(any(target_os = "linux", windows))]
use tokio::process::Command;
use tokio::sync::Notify;

static TTS_GEN: AtomicU64 = AtomicU64::new(0);
static TTS_CANCEL: OnceLock<Notify> = OnceLock::new();

fn cancel_notify() -> &'static Notify {
    TTS_CANCEL.get_or_init(Notify::new)
}

/// Immediately stop any active TTS playback across platforms (no overlapping audio).
pub async fn stop() {
    TTS_GEN.fetch_add(1, Ordering::SeqCst);
    cancel_notify().notify_waiters();
    #[cfg(target_os = "linux")]
    {
        // speech-dispatcher queues audio in a background daemon; cancel all active utterances.
        let _ = Command::new("spd-say").arg("-C").status().await;
    }
}

/// Use the primary language subtag for system voices.
fn normalize_lang(lang: &str) -> String {
    let code = lang.trim().split(['-', '_']).next().unwrap_or_default();
    if (2..=3).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_alphabetic()) {
        code.to_ascii_lowercase()
    } else {
        "en".into()
    }
}

#[cfg(any(target_os = "linux", windows))]
async fn run_cancellable(
    mut cmd: Command,
    token: u64,
) -> Result<Option<std::process::ExitStatus>, std::io::Error> {
    let mut child = cmd.kill_on_drop(true).spawn()?;
    let notify = cancel_notify();
    loop {
        if TTS_GEN.load(Ordering::SeqCst) != token {
            let _ = child.kill().await;
            return Ok(None);
        }
        tokio::select! {
            res = child.wait() => return res.map(Some),
            _ = notify.notified() => {
                if TTS_GEN.load(Ordering::SeqCst) != token {
                    let _ = child.kill().await;
                    return Ok(None);
                }
            }
        }
    }
}

pub async fn speak_text(text: &str, lang: &str) -> Result<(), PlatformError> {
    if text.trim().is_empty() {
        return Ok(());
    }
    stop().await;
    let token = TTS_GEN.load(Ordering::SeqCst);
    let lang = normalize_lang(lang);

    #[cfg(target_os = "linux")]
    {
        // Pass `-w` to `spd-say` so it blocks until finished (allowing clean toggle & cancel).
        let candidates: [(&str, &[&str]); 2] = [
            ("spd-say", &["-w", "-l", lang.as_str(), "--", text]),
            ("espeak-ng", &["-v", lang.as_str(), "--", text]),
        ];
        for (program, args) in candidates {
            let mut cmd = Command::new(program);
            cmd.args(args);
            match run_cancellable(cmd, token).await {
                Ok(None) => return Ok(()),
                Ok(Some(status)) if status.success() => return Ok(()),
                Ok(Some(status)) => return Err(PlatformError::Tts(format!("{program}: {status}"))),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(PlatformError::Tts(format!("{program}: {e}"))),
            }
        }
        Err(PlatformError::Tts(
            "no system TTS command found (install speech-dispatcher or espeak-ng)".into(),
        ))
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Keep user input entirely outside the PowerShell source.
        let mut cmd = Command::new("powershell");
        cmd.creation_flags(0x0800_0000)
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                r#"
                $ErrorActionPreference = 'Stop'
                Add-Type -AssemblyName System.Speech
                $s = New-Object System.Speech.Synthesis.SpeechSynthesizer
                try {
                    foreach ($v in $s.GetInstalledVoices()) {
                        if ($v.Enabled -and $v.VoiceInfo.Culture.TwoLetterISOLanguageName -eq $env:SCANO_LANG) {
                            $s.SelectVoice($v.VoiceInfo.Name)
                            break
                        }
                    }
                    $s.Speak($env:SCANO_TEXT)
                } finally { $s.Dispose() }
            "#,
            ])
            .env("SCANO_TEXT", text)
            .env("SCANO_LANG", lang);
        match run_cancellable(cmd, token)
            .await
            .map_err(|e| PlatformError::Tts(e.to_string()))?
        {
            None => Ok(()),
            Some(status) if status.success() => Ok(()),
            Some(status) => Err(PlatformError::Tts(format!("powershell: {status}"))),
        }
    }

    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = (lang, token);
        Err(PlatformError::Unsupported)
    }
}

#[cfg(target_os = "linux")]
pub async fn play_audio_bytes(mp3_bytes: &[u8]) -> Result<(), PlatformError> {
    use tokio::io::AsyncWriteExt;

    stop().await;
    let token = TTS_GEN.load(Ordering::SeqCst);

    let (file, path) = tempfile::Builder::new().suffix(".mp3").tempfile()?.into_parts();
    let mut file = tokio::fs::File::from_std(file);
    file.write_all(mp3_bytes).await?;
    file.flush().await?;
    drop(file);

    // Keep the TempPath alive through every attempt, including failed decodes.
    let players: [(&str, &[&str]); 4] = [
        ("ffplay", &["-nodisp", "-autoexit", "-loglevel", "quiet"]),
        ("mpg123", &["-q"]),
        ("paplay", &[]),
        ("pw-play", &[]),
    ];
    let mut failure = "no system audio player found".to_owned();
    for (program, args) in players {
        let mut cmd = Command::new(program);
        cmd.args(args).arg(&path);
        match run_cancellable(cmd, token).await {
            Ok(None) => return Ok(()),
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(status)) => failure = format!("{program}: {status}"),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => failure = format!("{program}: {e}"),
        }
    }
    Err(PlatformError::Tts(failure))
}

#[cfg(windows)]
pub async fn play_audio_bytes(mp3_bytes: &[u8]) -> Result<(), PlatformError> {
    use std::os::windows::process::CommandExt;
    use tokio::io::AsyncWriteExt;

    stop().await;
    let token = TTS_GEN.load(Ordering::SeqCst);

    let (file, path) = tempfile::Builder::new().suffix(".mp3").tempfile()?.into_parts();
    let mut file = tokio::fs::File::from_std(file);
    file.write_all(mp3_bytes).await?;
    file.flush().await?;
    drop(file);

    let mut cmd = Command::new("powershell");
    cmd.creation_flags(0x0800_0000)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-STA",
            "-Command",
            r#"
            Add-Type -AssemblyName presentationCore
            $p = New-Object System.Windows.Media.MediaPlayer
            $p.Open([Uri]::new($env:SCANO_AUDIO))
            $p.Play()
            $waited = 0
            while (-not $p.NaturalDuration.HasTimeSpan -and $waited -lt 5000) {
                Start-Sleep -Milliseconds 50
                $waited += 50
            }
            if ($p.NaturalDuration.HasTimeSpan) {
                $ms = [int][Math]::Ceiling($p.NaturalDuration.TimeSpan.TotalMilliseconds) + 150
                Start-Sleep -Milliseconds $ms
            }
            $p.Close()
            "#,
        ])
        .env("SCANO_AUDIO", path.as_os_str());
    match run_cancellable(cmd, token)
        .await
        .map_err(|e| PlatformError::Tts(e.to_string()))?
    {
        None => Ok(()),
        Some(status) if status.success() => Ok(()),
        Some(status) => Err(PlatformError::Tts(format!("powershell audio: {status}"))),
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
pub async fn play_audio_bytes(_mp3_bytes: &[u8]) -> Result<(), PlatformError> {
    Err(PlatformError::Unsupported)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_language_tags() {
        assert_eq!(normalize_lang(" EN-us "), "en");
        assert_eq!(normalize_lang("zh_Hans_CN"), "zh");
        assert_eq!(normalize_lang("JA"), "ja");
        assert_eq!(normalize_lang(""), "en");
        assert_eq!(normalize_lang("1234"), "en");
    }

    #[tokio::test]
    async fn empty_text_skips_synthesis() {
        for text in ["", " \n\t"] {
            assert!(speak_text(text, "zh").await.is_ok());
        }
    }
}
