use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Locale {
    #[default]
    Tr,
    En,
}

impl Locale {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "tr" | "tr-tr" | "turkish" | "türkçe" => Some(Self::Tr),
            "en" | "en-us" | "en-gb" | "english" => Some(Self::En),
            _ => None,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::Tr => "tr",
            Self::En => "en",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Tr => "Türkçe",
            Self::En => "English",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConversionMode {
    #[default]
    Editable,
    VisualPreservation,
}

impl ConversionMode {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "editable" | "duzenlenebilir" | "düzenlenebilir" => Some(Self::Editable),
            "visual" | "visual-preservation" | "visual_preservation" | "gorsel" | "görsel" => {
                Some(Self::VisualPreservation)
            }
            _ => None,
        }
    }

    pub fn label(self, locale: Locale) -> &'static str {
        match (self, locale) {
            (Self::Editable, Locale::Tr) => "Düzenlenebilir",
            (Self::Editable, Locale::En) => "Editable",
            (Self::VisualPreservation, Locale::Tr) => "Görsel Koruma",
            (Self::VisualPreservation, Locale::En) => "Visual Preservation",
        }
    }

    pub fn description(self, locale: Locale) -> &'static str {
        match (self, locale) {
            (Self::Editable, Locale::Tr) => {
                "Metin, tablo, kenarlık ve görselleri yerel UDF öğeleri olarak korur."
            }
            (Self::Editable, Locale::En) => {
                "Preserves text, tables, borders, and images as native UDF elements."
            }
            (Self::VisualPreservation, Locale::Tr) => {
                "Sayfaları yüksek çözünürlüklü görseller olarak gömer. Metin düzenlenebilirliği ve aranabilirliği kaybolur; göndermeden önce resmi UYAP Editör'de kontrol edin."
            }
            (Self::VisualPreservation, Locale::En) => {
                "Embeds rendered pages as high-resolution images. Text editability and searchability are lost; verify in official UYAP Editor before filing."
            }
        }
    }
}
