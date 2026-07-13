use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, RwLock};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::config::get_config_directory_path;

const FILE_NAME: &str = "preferences.toml";

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InterfaceLanguage {
    #[default]
    Portuguese,
    English,
}

impl InterfaceLanguage {
    pub fn label(self) -> &'static str {
        match self {
            Self::Portuguese => "Português (Brasil)",
            Self::English => "English",
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::Portuguese => Self::English,
            Self::English => Self::Portuguese,
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioPreference {
    #[default]
    PtBrAutomatic,
    PtBrDubbed,
    PtBrSubbed,
    EnglishAutomatic,
    EnglishDubbed,
    EnglishSubbed,
}

impl AudioPreference {
    pub fn label(self, language: InterfaceLanguage) -> &'static str {
        match (self, language) {
            (Self::PtBrAutomatic, InterfaceLanguage::Portuguese) => "PT-BR automático",
            (Self::PtBrDubbed, InterfaceLanguage::Portuguese) => "PT-BR dublado",
            (Self::PtBrSubbed, InterfaceLanguage::Portuguese) => "PT-BR legendado",
            (Self::EnglishAutomatic, InterfaceLanguage::Portuguese) => "Inglês automático",
            (Self::EnglishDubbed, InterfaceLanguage::Portuguese) => "Inglês dublado",
            (Self::EnglishSubbed, InterfaceLanguage::Portuguese) => "Inglês legendado",
            (Self::PtBrAutomatic, InterfaceLanguage::English) => "Brazilian Portuguese (auto)",
            (Self::PtBrDubbed, InterfaceLanguage::English) => "Brazilian Portuguese dub",
            (Self::PtBrSubbed, InterfaceLanguage::English) => "Brazilian Portuguese subtitles",
            (Self::EnglishAutomatic, InterfaceLanguage::English) => "English (auto)",
            (Self::EnglishDubbed, InterfaceLanguage::English) => "English dub",
            (Self::EnglishSubbed, InterfaceLanguage::English) => "English subtitles",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::PtBrAutomatic => Self::PtBrDubbed,
            Self::PtBrDubbed => Self::PtBrSubbed,
            Self::PtBrSubbed => Self::EnglishAutomatic,
            Self::EnglishAutomatic => Self::EnglishDubbed,
            Self::EnglishDubbed => Self::EnglishSubbed,
            Self::EnglishSubbed => Self::PtBrAutomatic,
        }
    }

    pub fn previous(self) -> Self {
        match self {
            Self::PtBrAutomatic => Self::EnglishSubbed,
            Self::PtBrDubbed => Self::PtBrAutomatic,
            Self::PtBrSubbed => Self::PtBrDubbed,
            Self::EnglishAutomatic => Self::PtBrSubbed,
            Self::EnglishDubbed => Self::EnglishAutomatic,
            Self::EnglishSubbed => Self::EnglishDubbed,
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpscalePreset {
    #[default]
    Off,
    Low,
    Medium,
    High,
}

impl UpscalePreset {
    pub fn label(self, language: InterfaceLanguage) -> &'static str {
        match (self, language) {
            (Self::Off, InterfaceLanguage::Portuguese) => "Desligado",
            (Self::Low, InterfaceLanguage::Portuguese) => "PC fraco — Anime4K leve",
            (Self::Medium, InterfaceLanguage::Portuguese) => "PC médio — ArtCNN C4F16",
            (Self::High, InterfaceLanguage::Portuguese) => "PC forte — ArtCNN C4F32",
            (Self::Off, InterfaceLanguage::English) => "Off",
            (Self::Low, InterfaceLanguage::English) => "Low-end PC — lightweight Anime4K",
            (Self::Medium, InterfaceLanguage::English) => "Mid-range PC — ArtCNN C4F16",
            (Self::High, InterfaceLanguage::English) => "High-end PC — ArtCNN C4F32",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::Low,
            Self::Low => Self::Medium,
            Self::Medium => Self::High,
            Self::High => Self::Off,
        }
    }

    pub fn previous(self) -> Self {
        match self {
            Self::Off => Self::High,
            Self::Low => Self::Off,
            Self::Medium => Self::Low,
            Self::High => Self::Medium,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlaybackPreferences {
    pub interface_language: InterfaceLanguage,
    pub audio_preference: AudioPreference,
    pub upscale: UpscalePreset,
    pub hardware_decoding: bool,
    pub auto_play_next: bool,
}

impl Default for PlaybackPreferences {
    fn default() -> Self {
        Self {
            interface_language: InterfaceLanguage::Portuguese,
            audio_preference: AudioPreference::PtBrAutomatic,
            upscale: UpscalePreset::Off,
            hardware_decoding: true,
            auto_play_next: false,
        }
    }
}

static PREFERENCES: LazyLock<RwLock<PlaybackPreferences>> =
    LazyLock::new(|| RwLock::new(load_from_path(&preferences_path()).unwrap_or_default()));

pub fn get() -> PlaybackPreferences {
    PREFERENCES.read().map(|value| value.clone()).unwrap_or_default()
}

pub fn replace(preferences: PlaybackPreferences) -> Result<(), Box<dyn Error>> {
    save_to_path(&preferences_path(), &preferences)?;
    if let Ok(mut current) = PREFERENCES.write() {
        *current = preferences;
    }
    Ok(())
}

pub fn text<'a>(portuguese: &'a str, english: &'a str) -> &'a str {
    match get().interface_language {
        InterfaceLanguage::Portuguese => portuguese,
        InterfaceLanguage::English => english,
    }
}

pub fn preferences_path() -> PathBuf {
    get_config_directory_path().join(FILE_NAME)
}

fn load_from_path(path: &Path) -> Result<PlaybackPreferences, Box<dyn Error>> {
    Ok(toml::from_str(&fs::read_to_string(path)?)?)
}

fn save_to_path(path: &Path, preferences: &PlaybackPreferences) -> Result<(), Box<dyn Error>> {
    let parent = path.parent().ok_or("invalid preferences path")?;
    fs::create_dir_all(parent)?;
    let temporary = path.with_extension("toml.tmp");
    fs::write(&temporary, toml::to_string_pretty(preferences)?)?;
    fs::rename(temporary, path)?;
    Ok(())
}

#[derive(Clone, Copy)]
struct ShaderAsset {
    file_name: &'static str,
    content: &'static str,
    sha256: &'static str,
}

const ANIME4K_CLAMP: ShaderAsset = ShaderAsset {
    file_name: "Anime4K_Clamp_Highlights.glsl",
    content: include_str!("../../shaders/Anime4K_Clamp_Highlights.glsl"),
    sha256: "a2a9bf7fbc1d75d09660ca2e701e4d7fb0cf5457b94da47e1825032fa2b3671a",
};
const ANIME4K_RESTORE_S: ShaderAsset = ShaderAsset {
    file_name: "Anime4K_Restore_CNN_S.glsl",
    content: include_str!("../../shaders/Anime4K_Restore_CNN_S.glsl"),
    sha256: "97c24dc370ab300c108bfaa09db7f175aeff343674842c299cf3940a3d330427",
};
const ANIME4K_UPSCALE_S: ShaderAsset = ShaderAsset {
    file_name: "Anime4K_Upscale_CNN_x2_S.glsl",
    content: include_str!("../../shaders/Anime4K_Upscale_CNN_x2_S.glsl"),
    sha256: "4c53ec2e287908f7ee7bcb266b0170421626d663576468b7d7dafc62962649a4",
};
const ARTCNN_C4F16: ShaderAsset = ShaderAsset {
    file_name: "ArtCNN_C4F16.glsl",
    content: include_str!("../../shaders/ArtCNN_C4F16.glsl"),
    sha256: "03d0b3d31cb82c898a94a46663021a3e8f02c5a21d69c5cfdf0208de4bfd453e",
};
const ARTCNN_C4F32: ShaderAsset = ShaderAsset {
    file_name: "ArtCNN_C4F32.glsl",
    content: include_str!("../../shaders/ArtCNN_C4F32.glsl"),
    sha256: "f773bce6cf5fe7e5e5d599a695edd40df5cd7a20c3d08c4d164d07591d5bead3",
};

fn assets_for(preset: UpscalePreset) -> &'static [ShaderAsset] {
    match preset {
        UpscalePreset::Off => &[],
        UpscalePreset::Low => &[ANIME4K_CLAMP, ANIME4K_RESTORE_S, ANIME4K_UPSCALE_S],
        UpscalePreset::Medium => &[ANIME4K_CLAMP, ARTCNN_C4F16],
        UpscalePreset::High => &[ANIME4K_CLAMP, ANIME4K_RESTORE_S, ARTCNN_C4F32, ANIME4K_UPSCALE_S],
    }
}

pub fn shader_directory() -> PathBuf {
    get_config_directory_path().join("shaders")
}

fn digest(content: &[u8]) -> String {
    format!("{:x}", Sha256::digest(content))
}

fn ensure_local_shader(directory: &Path, asset: &ShaderAsset) -> Result<(), Box<dyn Error + Send + Sync>> {
    if digest(asset.content.as_bytes()) != asset.sha256 {
        return Err(format!("embedded shader {} failed SHA-256 validation", asset.file_name).into());
    }
    let path = directory.join(asset.file_name);
    let current_is_valid = fs::read(&path).is_ok_and(|content| digest(&content) == asset.sha256);
    if !current_is_valid {
        fs::create_dir_all(directory)?;
        fs::write(&path, asset.content)?;
    }
    Ok(())
}

pub fn shader_paths(preset: UpscalePreset) -> Option<Vec<PathBuf>> {
    let assets = assets_for(preset);
    if assets.is_empty() {
        return None;
    }
    let bundled = Path::new(env!("CARGO_MANIFEST_DIR")).join("shaders");
    if assets
        .iter()
        .all(|asset| fs::read(bundled.join(asset.file_name)).is_ok_and(|content| digest(&content) == asset.sha256))
    {
        return Some(assets.iter().map(|asset| bundled.join(asset.file_name)).collect());
    }
    // Installed binaries cannot rely on the source tree existing. In that
    // case the already embedded, checksum-pinned assets are extracted locally;
    // no network request is made.
    let directory = shader_directory();
    for asset in assets {
        ensure_local_shader(&directory, asset).ok()?;
    }
    let paths = assets.iter().map(|asset| directory.join(asset.file_name)).collect::<Vec<_>>();
    Some(paths)
}

pub fn expected_shader_paths(preset: UpscalePreset) -> Vec<PathBuf> {
    shader_paths(preset).unwrap_or_default()
}

pub async fn install_shaders(preset: UpscalePreset) -> Result<(), Box<dyn Error + Send + Sync>> {
    if preset == UpscalePreset::Off {
        return Ok(());
    }
    let directory = shader_directory();
    fs::create_dir_all(&directory)?;
    for asset in assets_for(preset) {
        ensure_local_shader(&directory, asset)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferences_round_trip_and_keep_safe_defaults() {
        let directory = std::env::temp_dir().join(format!("anime-tui-preferences-{}", rand::random::<u64>()));
        let path = directory.join(FILE_NAME);
        let expected = PlaybackPreferences {
            interface_language: InterfaceLanguage::English,
            audio_preference: AudioPreference::EnglishSubbed,
            upscale: UpscalePreset::High,
            hardware_decoding: false,
            auto_play_next: true,
        };

        save_to_path(&path, &expected).unwrap();
        assert_eq!(expected, load_from_path(&path).unwrap());
        fs::remove_dir_all(directory).ok();
    }

    #[test]
    fn upscale_is_off_until_the_user_enables_it() {
        assert_eq!(UpscalePreset::Off, PlaybackPreferences::default().upscale);
        assert!(assets_for(UpscalePreset::Off).is_empty());
    }

    #[test]
    fn embedded_shaders_match_their_pinned_checksums() {
        for preset in [UpscalePreset::Low, UpscalePreset::Medium, UpscalePreset::High] {
            for asset in assets_for(preset) {
                assert_eq!(asset.sha256, digest(asset.content.as_bytes()), "{}", asset.file_name);
            }
        }
    }

    #[test]
    fn high_profile_uses_the_bundled_multi_shader_pipeline() {
        let paths = shader_paths(UpscalePreset::High).expect("high profile must have bundled shaders");

        assert_eq!(4, paths.len());
        assert!(paths.iter().all(|path| path.starts_with(env!("CARGO_MANIFEST_DIR"))));
    }
}
