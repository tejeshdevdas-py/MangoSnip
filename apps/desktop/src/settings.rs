use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
#[derive(Serialize, Deserialize, Default, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Binding {
    #[default]
    Default,
    Alternative,
    Custom,
    Off,
}
pub fn label(b: Binding) -> &'static str {
    match b {
        Binding::Default if cfg!(target_os = "macos") => "Shift + Cmd + 9",
        Binding::Default => "Print Screen",
        Binding::Alternative => "Ctrl + Shift + F9",
        Binding::Custom => "Ctrl + Shift + 5",
        Binding::Off => "Off",
    }
}
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub binding: Binding,
    pub directory: Option<PathBuf>,
    pub format: crate::output::Format,
    pub server: Option<String>,
}
impl Settings {
    pub fn origin(&self) -> &str {
        self.server.as_deref().unwrap_or(client::DEFAULT_ORIGIN)
    }
    pub fn read(dir: &Path) -> Self {
        std::fs::read(dir.join("settings.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }
    pub fn store(&self, dir: &Path) -> std::io::Result<()> {
        use std::io::Write;
        let mut temp = tempfile::NamedTempFile::new_in(dir)?;
        temp.write_all(&serde_json::to_vec_pretty(self)?)?;
        temp.persist(dir.join("settings.json"))?;
        Ok(())
    }
    pub fn folder(&self) -> Option<PathBuf> {
        self.directory.clone().or_else(|| {
            directories::UserDirs::new().and_then(|dirs| dirs.document_dir().map(Path::to_owned))
        })
    }
}
