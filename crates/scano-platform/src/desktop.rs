use crate::PlatformError;
use std::path::Path;

pub fn open_path_in_system(path: &Path) -> Result<(), PlatformError> {
    #[cfg(any(target_os = "linux", windows))]
    {
        #[cfg(target_os = "linux")]
        let opener = "xdg-open";
        #[cfg(windows)]
        let opener = "explorer";
        let mut child = std::process::Command::new(opener).arg(std::path::absolute(path)?).spawn()?;
        std::thread::Builder::new().spawn(move || { let _ = child.wait(); })?;
        Ok(())
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    Err(PlatformError::Unsupported)
}
