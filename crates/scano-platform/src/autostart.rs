use crate::PlatformError;
use std::path::{Path, PathBuf};

pub fn autostart_entry_path() -> Option<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        let absolute_env = |key| std::env::var_os(key).map(PathBuf::from).filter(|p| p.is_absolute());
        let config = absolute_env("XDG_CONFIG_HOME").or_else(|| absolute_env("HOME").map(|p| p.join(".config")))?;
        Some(config.join("autostart/scano.desktop"))
    }
    #[cfg(not(target_os = "linux"))]
    None
}

#[cfg(windows)]
const RUN: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

pub fn is_autostart_enabled() -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        return std::process::Command::new("reg")
            .args(["query", RUN, "/v", "Scano"])
            .creation_flags(0x0800_0000)
            .output()
            .is_ok_and(|o| o.status.success());
    }
    #[cfg(not(windows))]
    autostart_entry_path().is_some_and(|path| entry_enabled(&path))
}

#[cfg(not(windows))]
fn entry_enabled(path: &Path) -> bool {
    std::fs::read_to_string(path).is_ok_and(|data| {
        data.lines().any(|line| line.starts_with("Exec=")) &&
        !data.lines().any(|line| matches!(line.trim(), "Hidden=true" | "X-GNOME-Autostart-enabled=false"))
    })
}

pub fn set_autostart(enabled: bool, exec_path: &Path) -> Result<(), PlatformError> {
    #[cfg(target_os = "linux")]
    {
        let entry = autostart_entry_path().ok_or(PlatformError::Unsupported)?;
        set_in_dir(entry.parent().ok_or(PlatformError::Unsupported)?, enabled, exec_path)
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut reg = std::process::Command::new("reg");
        reg.creation_flags(0x0800_0000);
        if enabled {
            let mut value = std::ffi::OsString::from("\"");
            value.push(std::path::absolute(exec_path)?);
            value.push("\" daemon");
            reg.args(["add", RUN, "/v", "Scano", "/t", "REG_SZ", "/d"]).arg(value);
        } else if is_autostart_enabled() {
            reg.args(["delete", RUN, "/v", "Scano"]);
        } else {
            return Ok(());
        }
        let result = reg.arg("/f").output()?;
        if !result.status.success() {
            return Err(std::io::Error::other(String::from_utf8_lossy(&result.stderr).into_owned()).into());
        }
        Ok(())
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    Err(PlatformError::Unsupported)
}

#[cfg(target_os = "linux")]
fn set_in_dir(dir: &Path, enabled: bool, exec_path: &Path) -> Result<(), PlatformError> {
    use std::{fs, io::{Error, ErrorKind, Write}};
    let entry = dir.join("scano.desktop");
    if !enabled {
        return match fs::remove_file(entry) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.into()),
        };
    }
    let path = std::path::absolute(exec_path)?;
    let path = path.to_str().filter(|s| !s.chars().any(char::is_control))
        .ok_or_else(|| Error::new(ErrorKind::InvalidInput, "invalid desktop executable path"))?;
    // Desktop string escapes are decoded before Exec quoting and field codes.
    let mut exec = String::new();
    for ch in path.chars() {
        match ch {
            '\\' => exec.push_str(r"\\\\"),
            '"' | '$' | '`' => { exec.push_str(r"\\"); exec.push(ch); }
            '%' => exec.push_str("%%"),
            _ => exec.push(ch),
        }
    }
    fs::create_dir_all(dir)?;
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    writeln!(file, "[Desktop Entry]\nType=Application\nName=Scano\nExec=\"{exec}\" daemon\nX-GNOME-Autostart-enabled=true")?;
    file.persist(entry).map_err(|e| e.error)?;
    Ok(())
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn toggles_without_residue() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("autostart");
        let entry = dir.join("scano.desktop");
        let exe = Path::new("/opt/My App/scano");
        assert!(!entry_enabled(&entry));
        set_in_dir(&dir, true, exe).unwrap();
        assert!(entry_enabled(&entry));
        assert_eq!(std::fs::read_to_string(&entry).unwrap(), "[Desktop Entry]\nType=Application\nName=Scano\nExec=\"/opt/My App/scano\" daemon\nX-GNOME-Autostart-enabled=true\n");
        for _ in 0..2 { set_in_dir(&dir, false, exe).unwrap(); }
        assert!(!entry_enabled(&entry));
        assert_eq!(dir.read_dir().unwrap().count(), 0);
    }
}
