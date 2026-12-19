#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Language {
    #[default]
    English,
    Korean,
    Japanese,
}
impl Language {
    pub fn load() -> Self {
        let preference = branchquay::home()
            .ok()
            .and_then(|dir| std::fs::read_to_string(dir.join("desktop-language")).ok());
        let code = preference
            .or_else(|| {
                std::process::Command::new("/usr/bin/defaults")
                    .args(["read", "-g", "AppleLanguages"])
                    .output()
                    .ok()
                    .and_then(|v| String::from_utf8(v.stdout).ok())
                    .and_then(|s| {
                        s.split(|c: char| !c.is_ascii_alphabetic())
                            .find(|s| !s.is_empty())
                            .map(str::to_owned)
                    })
            })
            .unwrap_or_default();
        match code.trim() {
            "ko" => Self::Korean,
            "ja" => Self::Japanese,
            _ => Self::English,
        }
    }
    pub fn save(&self) -> Result<(), String> {
        let code = match self {
            Self::English => "en",
            Self::Korean => "ko",
            Self::Japanese => "ja",
        };
        std::fs::write(
            branchquay::home()
                .map_err(|e| e.to_string())?
                .join("desktop-language"),
            code,
        )
        .map_err(|e| e.to_string())
    }
    pub fn translate(self, en: &'static str, ko: &'static str, ja: &'static str) -> &'static str {
        match self {
            Self::English => en,
            Self::Korean => ko,
            Self::Japanese => ja,
        }
    }
}
