use crate::design::Palette;
use rune::Color;
use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

#[derive(Serialize, Deserialize, Debug)]
#[serde(default)]
pub(crate) struct Layout {
    pub sidebar_width: f32,
    pub collapsed: bool,
    pub recent_sites: Vec<String>,
    pub favorites: std::collections::BTreeSet<String>,
    pub folded_projects: std::collections::BTreeSet<String>,
    pub requests_height: f32,
    pub detail_width: f32,
    pub row_count: usize,
    pub filter: usize,
    pub motion: bool,
    pub graph_grid: bool,
    pub theme: usize,
    pub font_size: usize,
    pub font_family: usize,
    pub mono_family: usize,
    pub dense: bool,
    pub window: Option<crate::placement::Frame>,
    pub shortcuts: [String; 4],
    pub settings_size: [f32; 2],
}
impl Default for Layout {
    fn default() -> Self {
        Self {
            sidebar_width: 268.,
            collapsed: false,
            recent_sites: Vec::new(),
            favorites: Default::default(),
            folded_projects: Default::default(),
            requests_height: 0.,
            detail_width: 396.,
            row_count: 30,
            filter: 0,
            motion: true,
            graph_grid: true,
            theme: 0,
            font_size: 13,
            font_family: 0,
            mono_family: 0,
            dense: false,
            window: None,
            shortcuts: ["⌘K".into(), "⌘,".into(), "⇧⌘M".into(), "⌘B".into()],
            settings_size: [830., 580.],
        }
    }
}

impl Layout {
    pub fn load() -> Self {
        let saved = branchquay::home()
            .ok()
            .and_then(|dir| fs::read(dir.join("desktop.json")).ok())
            .and_then(|bytes| serde_json::from_slice::<Self>(&bytes).ok());
        let mut layout = saved.unwrap_or_default();
        layout.recent_sites.truncate(8);
        layout.row_count = layout.row_count.clamp(1, 300);
        layout.filter = layout.filter.min(10);
        layout.font_size = layout.font_size.clamp(10, 20);
        layout.font_family = layout.font_family.min(crate::design::UI_FONTS.len() - 1);
        layout.mono_family = layout.mono_family.min(crate::design::CODE_FONTS.len() - 1);
        layout
    }
    pub fn save(&self, dir: &Path) -> Result<(), String> {
        let mut file = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
        serde_json::to_writer_pretty(&mut file, self).map_err(|e| e.to_string())?;
        file.persist(dir.join("desktop.json"))
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    pub fn colors(&self, system_dark: bool) -> Palette {
        let dark = match self.theme {
            1 | 3 | 5 | 8 => false,
            2 | 4 | 6 | 7 | 9 => true,
            _ => system_dark,
        };
        let mut palette = Palette::new(dark);
        if self.theme == 3 {
            palette.bg = Color::srgb(0xf7f5fb);
            palette.accent = Color::srgb(0x7053c1);
            palette.soft = Color::srgb(0xeae5fb);
        }
        if self.theme == 4 {
            palette.bg = Color::srgb(0x101724);
            palette.card = Color::srgb(0x182336);
            palette.field = Color::srgb(0x263650);
            palette.sidebar = Color::srgb(0x202d42);
            palette.line = Color::srgb(0x33435b);
        }
        match self.theme {
            5 => {
                palette.accent = Color::srgb(0x007a84);
                palette.soft = Color::srgb(0xd6eeef);
                palette.bg = Color::srgb(0xf2f8f8);
                palette.sidebar = Color::srgb(0xe3f0f0);
            }
            6 => {
                palette.bg = Color::srgb(0x2e3440);
                palette.card = Color::srgb(0x3b4252);
                palette.field = Color::srgb(0x434c5e);
                palette.accent = Color::srgb(0x88c0d0);
                palette.green = Color::srgb(0xa3be8c);
                palette.red = Color::srgb(0xf28e95);
                palette.sidebar = Color::srgb(0x333c4d);
                palette.line = Color::srgb(0x4c566a);
            }
            7 => {
                palette.bg = Color::srgb(0x222223);
                palette.accent = Color::srgb(0xd5bdeb);
                palette.card = Color::srgb(0x2e2d31);
                palette.field = Color::srgb(0x39383c);
                palette.soft = Color::srgb(0x4a3c57);
            }
            8 => {
                palette.bg = Color::srgb(0xf9f6ec);
                palette.card = Color::srgb(0xfffdf6);
                palette.field = palette.card;
                palette.soft = Color::srgb(0xf3e8cf);
                palette.sidebar = Color::srgb(0xf0eadd);
                palette.line = Color::srgb(0xe5dcc5);
                palette.accent = Color::srgb(0x96530d);
            }
            9 => {
                palette.bg = Color::BLACK;
                palette.ink = Color::WHITE;
                palette.card = Color::srgb(0x080808);
                palette.accent = Color::srgb(0x87dfff);
                palette.red = Color::srgb(0xff7582);
                palette.green = Color::srgb(0x67f7a7);
                palette.muted = Color::srgb(0xf0f0f0);
                palette.line = Color::srgb(0xa1a1a1);
            }
            _ => {}
        }
        palette
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preferences_default_missing_fields_and_save_panel_dimensions() {
        let mut config: Layout = serde_json::from_str(r#"{"collapsed":true}"#).unwrap();
        assert_eq!(config.row_count, 30);
        config.font_family = 1;
        config.mono_family = 2;
        config.dense = true;
        config.sidebar_width = 341.;
        config.requests_height = 246.;
        let dir = tempfile::tempdir().unwrap();
        config.save(dir.path()).unwrap();
        let saved: Layout =
            serde_json::from_slice(&fs::read(dir.path().join("desktop.json")).unwrap()).unwrap();
        assert!(saved.collapsed);
        assert_eq!(saved.font_family, 1);
        assert_eq!(saved.mono_family, 2);
        assert!(saved.dense);
        assert_eq!(saved.sidebar_width, 341.);
        assert_eq!(saved.requests_height, 246.);
    }
}
