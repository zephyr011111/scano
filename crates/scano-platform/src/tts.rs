use crate::PlatformError;
#[cfg(any(target_os = "linux", windows))]
use tokio::process::Command;

/// Use the primary language subtag for system voices.
fn normalize_lang(lang: &str) -> String {
    let code = lang.trim().split(['-', '_']).next().unwrap_or_default();
    if (2..=3).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_alphabetic()) {
        code.to_ascii_lowercase()
    } else {
        "en".into()
    }
}

pub async fn speak_text(text: &str, lang: &str) -> Result<(), PlatformError> {
    if text.trim().is_empty() {
        return Ok(());
    }
    let lang = normalize_lang(lang);

    #[cfg(target_os = "linux")]
    {
        for (program, flag) in [("spd-say", "-l"), ("espeak-ng", "-v")] {
            match Command::new(program)
                .args([flag, lang.as_str(), "--", text])
                .kill_on_drop(true)
                .status()
                .await
            {
                Ok(status) if status.success() => return Ok(()),
                Ok(status) => return Err(PlatformError::Tts(format!("{program}: {status}"))),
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
        let status = Command::new("powershell")
            .creation_flags(0x0800_0000)
            .args(["-NoProfile", "-NonInteractive", "-Command", r#"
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
            "#])
            .env("SCANO_TEXT", text)
            .env("SCANO_LANG", lang)
            .kill_on_drop(true)
            .status()
            .await
            .map_err(|e| PlatformError::Tts(e.to_string()))?;
        if status.success() {
            Ok(())
        } else {
            Err(PlatformError::Tts(format!("powershell: {status}")))
        }
    }

    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = lang;
        Err(PlatformError::Unsupported)
    }
}

#[cfg(target_os = "linux")]
pub async fn play_audio_bytes(mp3_bytes: &[u8]) -> Result<(), PlatformError> {
    use tokio::io::AsyncWriteExt;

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
        match Command::new(program)
            .args(args)
            .arg(&path)
            .kill_on_drop(true)
            .status()
            .await
        {
            Ok(status) if status.success() => return Ok(()),
            Ok(status) => failure = format!("{program}: {status}"),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => failure = format!("{program}: {e}"),
        }
    }
    Err(PlatformError::Tts(failure))
}

#[cfg(not(target_os = "linux"))]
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
        assert_eq!(normalize_lang("--help"), "en");
    }

    #[tokio::test]
    async fn empty_text_skips_synthesis() {
        for text in ["", " \n\t"] {
            assert!(speak_text(text, "zh").await.is_ok());
        }
    }
}
