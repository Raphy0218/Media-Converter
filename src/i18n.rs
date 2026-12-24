//! UIローカライズ（v0.5.0）
//! - 対応言語: System Language + 20言語（日本語含む）
//! - 文字列テーブルは assets/i18n/<code>.json を埋め込み、キー k0001〜 で引く
//! - レポートJSONのキー・分類コード（LOSSLESS等）は英語コードのまま維持し、
//!   表示ラベル・メッセージだけをローカライズする
//! - 既定は日本語（CLI/自己テストの従来挙動を維持）。GUI起動時に設定ファイル
//!   （exe隣 media-converter-settings.json）またはシステム言語で切り替える

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    Ja,
    En,
    ZhHans,
    ZhHant,
    Ko,
    Es,
    Fr,
    De,
    Pt,
    It,
    Ru,
    Ar,
    Hi,
    Id,
    Vi,
    Th,
    Tr,
    Pl,
    Nl,
    Sv,
}

/// セレクタ表示順（System Language の次に日本語、以降は主要言語順）
pub const LANGS: &[Lang] = &[
    Lang::Ja,
    Lang::En,
    Lang::ZhHans,
    Lang::ZhHant,
    Lang::Ko,
    Lang::Es,
    Lang::Fr,
    Lang::De,
    Lang::Pt,
    Lang::It,
    Lang::Ru,
    Lang::Ar,
    Lang::Hi,
    Lang::Id,
    Lang::Vi,
    Lang::Th,
    Lang::Tr,
    Lang::Pl,
    Lang::Nl,
    Lang::Sv,
];

impl Lang {
    pub fn code(&self) -> &'static str {
        match self {
            Lang::Ja => "ja",
            Lang::En => "en",
            Lang::ZhHans => "zh-Hans",
            Lang::ZhHant => "zh-Hant",
            Lang::Ko => "ko",
            Lang::Es => "es",
            Lang::Fr => "fr",
            Lang::De => "de",
            Lang::Pt => "pt",
            Lang::It => "it",
            Lang::Ru => "ru",
            Lang::Ar => "ar",
            Lang::Hi => "hi",
            Lang::Id => "id",
            Lang::Vi => "vi",
            Lang::Th => "th",
            Lang::Tr => "tr",
            Lang::Pl => "pl",
            Lang::Nl => "nl",
            Lang::Sv => "sv",
        }
    }
    /// 言語名はその言語自身の表記で
    pub fn native_name(&self) -> &'static str {
        match self {
            Lang::Ja => "日本語",
            Lang::En => "English",
            Lang::ZhHans => "简体中文",
            Lang::ZhHant => "繁體中文",
            Lang::Ko => "한국어",
            Lang::Es => "Español",
            Lang::Fr => "Français",
            Lang::De => "Deutsch",
            Lang::Pt => "Português",
            Lang::It => "Italiano",
            Lang::Ru => "Русский",
            Lang::Ar => "العربية",
            Lang::Hi => "हिन्दी",
            Lang::Id => "Bahasa Indonesia",
            Lang::Vi => "Tiếng Việt",
            Lang::Th => "ไทย",
            Lang::Tr => "Türkçe",
            Lang::Pl => "Polski",
            Lang::Nl => "Nederlands",
            Lang::Sv => "Svenska",
        }
    }
    pub fn from_code(code: &str) -> Option<Lang> {
        let c = code.trim().replace('_', "-").to_lowercase();
        LANGS.iter().copied().find(|l| l.code().to_lowercase() == c).or_else(|| {
            // zh-CN / zh-TW 等の地域コードも受ける
            match c.as_str() {
                "zh-cn" | "zh-sg" | "zh" => Some(Lang::ZhHans),
                "zh-tw" | "zh-hk" | "zh-mo" => Some(Lang::ZhHant),
                _ => {
                    let primary = c.split('-').next().unwrap_or("");
                    LANGS.iter().copied().find(|l| l.code() == primary)
                }
            }
        })
    }
    fn table_json(&self) -> &'static str {
        match self {
            Lang::Ja => include_str!("../assets/i18n/ja.json"),
            Lang::En => include_str!("../assets/i18n/en.json"),
            Lang::ZhHans => include_str!("../assets/i18n/zh-Hans.json"),
            Lang::ZhHant => include_str!("../assets/i18n/zh-Hant.json"),
            Lang::Ko => include_str!("../assets/i18n/ko.json"),
            Lang::Es => include_str!("../assets/i18n/es.json"),
            Lang::Fr => include_str!("../assets/i18n/fr.json"),
            Lang::De => include_str!("../assets/i18n/de.json"),
            Lang::Pt => include_str!("../assets/i18n/pt.json"),
            Lang::It => include_str!("../assets/i18n/it.json"),
            Lang::Ru => include_str!("../assets/i18n/ru.json"),
            Lang::Ar => include_str!("../assets/i18n/ar.json"),
            Lang::Hi => include_str!("../assets/i18n/hi.json"),
            Lang::Id => include_str!("../assets/i18n/id.json"),
            Lang::Vi => include_str!("../assets/i18n/vi.json"),
            Lang::Th => include_str!("../assets/i18n/th.json"),
            Lang::Tr => include_str!("../assets/i18n/tr.json"),
            Lang::Pl => include_str!("../assets/i18n/pl.json"),
            Lang::Nl => include_str!("../assets/i18n/nl.json"),
            Lang::Sv => include_str!("../assets/i18n/sv.json"),
        }
    }
    fn table(&self) -> &'static HashMap<String, &'static str> {
        static TABLES: OnceLock<Vec<HashMap<String, &'static str>>> = OnceLock::new();
        let tables = TABLES.get_or_init(|| {
            LANGS
                .iter()
                .map(|lang| {
                    let parsed: HashMap<String, String> =
                        serde_json::from_str(lang.table_json()).unwrap_or_default();
                    parsed
                        .into_iter()
                        .map(|(k, v)| (k, &*Box::leak(v.into_boxed_str())))
                        .collect()
                })
                .collect()
        });
        let idx = LANGS.iter().position(|l| l == self).unwrap_or(0);
        &tables[idx]
    }
}

static CURRENT: AtomicUsize = AtomicUsize::new(0); // 既定: 日本語（LANGS[0]）

pub fn current() -> Lang {
    LANGS[CURRENT.load(Ordering::SeqCst).min(LANGS.len() - 1)]
}

pub fn set_current(lang: Lang) {
    if let Some(idx) = LANGS.iter().position(|l| *l == lang) {
        CURRENT.store(idx, Ordering::SeqCst);
    }
}

/// キーから表示文字列を引く。欠落時は English → 日本語 → キー自体の順にフォールバック。
pub fn t(key: &'static str) -> &'static str {
    lookup(current(), key)
}

pub fn lookup(lang: Lang, key: &'static str) -> &'static str {
    if let Some(v) = lang.table().get(key) {
        return v;
    }
    if lang != Lang::En {
        if let Some(v) = Lang::En.table().get(key) {
            return v;
        }
    }
    if lang != Lang::Ja {
        if let Some(v) = Lang::Ja.table().get(key) {
            return v;
        }
    }
    key
}

/// テンプレート（{} プレースホルダ）に引数を順に埋め込む。
pub fn tf(key: &'static str, args: &[String]) -> String {
    fill(t(key), args)
}

pub fn fill(template: &str, args: &[String]) -> String {
    let mut out = String::with_capacity(template.len() + 32);
    let mut rest = template;
    let mut i = 0;
    while let Some(pos) = rest.find("{}") {
        out.push_str(&rest[..pos]);
        if i < args.len() {
            out.push_str(&args[i]);
            i += 1;
        }
        rest = &rest[pos + 2..];
    }
    out.push_str(rest);
    out
}

/// Windowsの表示言語を検出する（追加依存なしで kernel32 を直接呼ぶ）。
/// 未対応言語は English へフォールバック。
pub fn system_language() -> Lang {
    #[cfg(windows)]
    {
        extern "system" {
            fn GetUserDefaultUILanguage() -> u16;
        }
        let langid = unsafe { GetUserDefaultUILanguage() };
        return lang_from_langid(langid);
    }
    #[cfg(not(windows))]
    {
        for var in ["LC_ALL", "LC_MESSAGES", "LANG"] {
            if let Ok(v) = std::env::var(var) {
                let code = v.split('.').next().unwrap_or("");
                if let Some(lang) = Lang::from_code(code) {
                    return lang;
                }
            }
        }
        Lang::En
    }
}

pub fn lang_from_langid(langid: u16) -> Lang {
    // 中国語はサブ言語で簡体/繁体を分ける
    match langid {
        0x0804 | 0x1004 => return Lang::ZhHans, // zh-CN, zh-SG
        0x0404 | 0x0C04 | 0x1404 => return Lang::ZhHant, // zh-TW, zh-HK, zh-MO
        _ => {}
    }
    match langid & 0x3FF {
        0x11 => Lang::Ja,
        0x09 => Lang::En,
        0x04 => Lang::ZhHans,
        0x12 => Lang::Ko,
        0x0A => Lang::Es,
        0x0C => Lang::Fr,
        0x07 => Lang::De,
        0x16 => Lang::Pt,
        0x10 => Lang::It,
        0x19 => Lang::Ru,
        0x01 => Lang::Ar,
        0x39 => Lang::Hi,
        0x21 => Lang::Id,
        0x2A => Lang::Vi,
        0x1E => Lang::Th,
        0x1F => Lang::Tr,
        0x15 => Lang::Pl,
        0x13 => Lang::Nl,
        0x1D => Lang::Sv,
        _ => Lang::En,
    }
}

// ---------- 設定ファイル（exe隣、編集可能JSON） ----------
pub fn settings_path() -> std::path::PathBuf {
    let exe = std::env::current_exe().unwrap_or_default();
    let dir = exe
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    dir.join("media-converter-settings.json")
}

/// 保存された言語選択を読む。"system" または言語コード。無ければ None。
pub fn load_language_setting() -> Option<String> {
    let text = std::fs::read_to_string(settings_path()).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    value
        .get("language")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
}

pub fn save_language_setting(choice: &str) {
    let path = settings_path();
    // 既存の他キーを保持して language だけ更新する
    let mut root = std::fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .filter(|v| v.is_object())
        .unwrap_or_else(|| serde_json::json!({}));
    root["language"] = serde_json::Value::String(choice.to_string());
    if let Ok(text) = serde_json::to_string_pretty(&root) {
        let _ = std::fs::write(&path, text + "\n");
    }
}

/// 選択文字列（"system" / コード）を実際の表示言語へ解決する。
pub fn resolve_choice(choice: &str) -> Lang {
    if choice.eq_ignore_ascii_case("system") {
        system_language()
    } else {
        Lang::from_code(choice).unwrap_or(Lang::En)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_languages_have_all_keys_and_placeholders() {
        let ja: HashMap<String, String> =
            serde_json::from_str(Lang::Ja.table_json()).unwrap();
        assert!(ja.len() >= 400, "ja keys: {}", ja.len());
        for lang in LANGS {
            let table: HashMap<String, String> =
                serde_json::from_str(lang.table_json())
                    .unwrap_or_else(|e| panic!("{}: {e}", lang.code()));
            assert_eq!(
                table.len(),
                ja.len(),
                "{}: key count {} != ja {}",
                lang.code(),
                table.len(),
                ja.len()
            );
            for (key, ja_text) in &ja {
                let text = table
                    .get(key)
                    .unwrap_or_else(|| panic!("{}: missing {key}", lang.code()));
                assert!(!text.is_empty(), "{}: empty {key}", lang.code());
                assert_eq!(
                    text.matches("{}").count(),
                    ja_text.matches("{}").count(),
                    "{}: placeholder count mismatch {key}: {text:?} vs {ja_text:?}",
                    lang.code()
                );
            }
        }
    }

    #[test]
    fn language_and_system_language_stay_english() {
        for lang in LANGS {
            assert_eq!(lookup(*lang, "k0442"), "Language", "{}", lang.code());
            assert_eq!(
                lookup(*lang, "k0443"),
                "System Language",
                "{}",
                lang.code()
            );
        }
    }

    #[test]
    fn langid_mapping() {
        assert_eq!(lang_from_langid(0x0411), Lang::Ja);
        assert_eq!(lang_from_langid(0x0409), Lang::En);
        assert_eq!(lang_from_langid(0x0804), Lang::ZhHans);
        assert_eq!(lang_from_langid(0x0404), Lang::ZhHant);
        assert_eq!(lang_from_langid(0x0412), Lang::Ko);
        assert_eq!(lang_from_langid(0x0C0A), Lang::Es);
        assert_eq!(lang_from_langid(0x0401), Lang::Ar);
        assert_eq!(lang_from_langid(0x041E), Lang::Th);
        // 未対応（例: フィンランド語 0x040B）は English
        assert_eq!(lang_from_langid(0x040B), Lang::En);
    }

    #[test]
    fn fill_placeholders() {
        assert_eq!(
            fill("{} → {} bytes", &["10".into(), "20".into()]),
            "10 → 20 bytes"
        );
        assert_eq!(fill("no placeholder", &[]), "no placeholder");
    }

    #[test]
    fn code_roundtrip() {
        for lang in LANGS {
            assert_eq!(Lang::from_code(lang.code()), Some(*lang));
        }
        assert_eq!(Lang::from_code("zh-CN"), Some(Lang::ZhHans));
        assert_eq!(Lang::from_code("zh-TW"), Some(Lang::ZhHant));
        assert_eq!(Lang::from_code("en-US"), Some(Lang::En));
    }
}
