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
    pub text: crate::text::Preferences,
    pub binding: Binding,
    pub directory: Option<PathBuf>,
    pub format: crate::output::Format,
    pub server: Option<String>,
    pub manual_updates_only: bool,
}
impl Settings {
    pub fn origin(&self) -> &str {
        self.server.as_deref().unwrap_or(client::DEFAULT_ORIGIN)
    }
    fn load(dir: &Path) -> Option<Self> {
        std::fs::read(dir.join("settings.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
    }
    pub fn read(dir: &Path) -> Self {
        Self::load(dir).unwrap_or_default()
    }
    pub fn import_if_missing(previous: &Path, dir: &Path) -> std::io::Result<()> {
        let destination = dir.join("settings.json");
        if !destination.try_exists()?
            && let Some(settings) = Self::load(previous)
        {
            settings.stage(dir)?.persist_noclobber(destination)?;
        }
        Ok(())
    }
    fn stage(&self, dir: &Path) -> std::io::Result<tempfile::NamedTempFile> {
        use std::io::Write;
        let mut temp = tempfile::NamedTempFile::new_in(dir)?;
        temp.write_all(&serde_json::to_vec_pretty(self)?)?;
        Ok(temp)
    }
    pub fn store(&self, dir: &Path) -> std::io::Result<()> {
        self.stage(dir)?.persist(dir.join("settings.json"))?;
        Ok(())
    }
    pub fn folder(&self) -> Option<PathBuf> {
        self.directory.clone().or_else(|| {
            directories::UserDirs::new().and_then(|dirs| dirs.document_dir().map(Path::to_owned))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::output::Format;

    #[test]
    fn existing_settings_keep_their_shortcut_and_remember_new_text_preferences() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("settings.json"), br#"{"binding":"Custom"}"#).unwrap();
        let mut settings = Settings::read(dir.path());
        assert_eq!(settings.binding, Binding::Custom);
        assert!(!settings.manual_updates_only);
        assert_eq!(settings.text, crate::text::Preferences::default());
        settings.text.font = "Hack".into();
        settings.text.size = 46;
        settings.manual_updates_only = true;
        settings.store(dir.path()).unwrap();
        assert_eq!(Settings::read(dir.path()).text, settings.text);
        assert!(Settings::read(dir.path()).manual_updates_only);
    }

    #[test]
    fn upgrade_imports_preferences_once_without_touching_the_previous_profile() {
        let previous = tempfile::tempdir().unwrap();
        let current = tempfile::tempdir().unwrap();
        let previous = previous.path();
        let current = current.path();
        let file = previous.join("settings.json");
        let settings = Settings {
            text: Default::default(),
            binding: Binding::Custom,
            directory: Some(previous.join("captures")),
            format: Format::Jpeg,
            server: Some("https://shots.example.test".into()),
            manual_updates_only: false,
        };
        settings.store(previous).unwrap();
        let original = std::fs::read(&file).unwrap();
        std::fs::write(previous.join("capture"), []).unwrap();

        Settings::import_if_missing(previous, current).unwrap();
        let imported = Settings::read(current);
        assert_eq!(imported.binding, settings.binding);
        assert_eq!(imported.directory, settings.directory);
        assert_eq!(imported.format, settings.format);
        assert_eq!(imported.server, settings.server);
        assert!(!current.join("capture").exists());

        Settings::default().store(current).unwrap();
        Settings::import_if_missing(previous, current).unwrap();
        assert_eq!(Settings::read(current).binding, Binding::Default);
        assert_eq!(std::fs::read(&file).unwrap(), original);
    }
}
