use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum IpcCommand {
    CaptureTranslate,
    CaptureOcr,
    ToggleTextPopup,
    OpenSettings,
    Quit,
}

impl IpcCommand {
    pub fn to_json_line(self) -> serde_json::Result<String> {
        Ok(serde_json::to_string(&self)? + "\n")
    }

    pub fn from_json_line(line: &str) -> serde_json::Result<Self> {
        serde_json::from_str(line)
    }
}

#[test]
fn command_frames() {
    use IpcCommand::*;
    for command in [CaptureTranslate, CaptureOcr, ToggleTextPopup, OpenSettings, Quit] {
        let frame = command.to_json_line().unwrap();
        assert!(frame.ends_with('\n'));
        assert_eq!(IpcCommand::from_json_line(&frame).unwrap(), command);
        assert!(IpcCommand::from_json_line(&frame.repeat(2)).is_err());
    }
}
