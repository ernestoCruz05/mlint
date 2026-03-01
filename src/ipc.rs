use serde::Deserialize;
// huh, abandoned since its silly, but useful for testing
#[derive(Debug, Deserialize)]
#[serde(tag = "type")]
pub enum IpcMessage {
    #[serde(rename = "show_error")]
    ShowError { message: String },
    #[serde(rename = "clear_error")]
    ClearError,
}
