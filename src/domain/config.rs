use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::domain::entry::SortField;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum IconStyle {
    #[default]
    Unicode,
    Nerd,
    Ascii,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bookmark {
    pub name: String,
    pub path: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default)]
    pub show_hidden: bool,
    #[serde(default)]
    pub sort_field: SortField,
    #[serde(default)]
    pub sort_reverse: bool,
    #[serde(default = "default_dirs_first")]
    pub dirs_first: bool,
    #[serde(default)]
    pub editor: Option<String>,
    #[serde(default = "default_mouse")]
    pub mouse: bool,
    #[serde(default)]
    pub icons: IconStyle,
    #[serde(default)]
    pub bookmarks: Vec<Bookmark>,
}

fn default_theme() -> String {
    "Tokyo Night".to_string()
}

fn default_dirs_first() -> bool {
    true
}

fn default_mouse() -> bool {
    true
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            theme: default_theme(),
            show_hidden: false,
            sort_field: SortField::Name,
            sort_reverse: false,
            dirs_first: true,
            editor: None,
            mouse: true,
            icons: IconStyle::Unicode,
            bookmarks: Vec::new(),
        }
    }
}
