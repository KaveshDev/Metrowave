use pinyin::ToPinyin;
use wana_kana::ConvertJapanese;

const CHOSEONG_ROMAN: &[&str] = &[
    "g", "kk", "n", "d", "tt", "r", "m", "b", "pp", "s", "ss", "", "j", "jj", "ch", "k", "t", "p",
    "h",
];

const JUNGSEONG_ROMAN: &[&str] = &[
    "a", "ae", "ya", "yae", "eo", "e", "yeo", "ye", "o", "wa", "wae", "oe", "yo", "u", "wo", "we",
    "wi", "yu", "eu", "ui", "i",
];

const JONGSEONG_ROMAN: &[&str] = &[
    "", "k", "k", "k", "n", "n", "n", "t", "l", "k", "m", "p", "l", "l", "l", "l", "m", "p", "p",
    "t", "t", "ng", "t", "t", "k", "t", "p", "t",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetectedScript {
    Latin,
    Chinese,
    Japanese,
    Korean,
    Cyrillic,
}

/// Offline transliteration & romanization engine covering Mandarin, Japanese, Korean, and Cyrillic.
pub struct LyricsRomanizer;

impl LyricsRomanizer {
    pub fn detect_script(text: &str) -> DetectedScript {
        let mut has_hangul = false;
        let mut has_kana = false;
        let mut has_cjk = false;
        let mut has_cyrillic = false;

        for ch in text.chars() {
            let code = ch as u32;
            if (0xAC00..=0xD7A3).contains(&code) || (0x3131..=0x318E).contains(&code) {
                has_hangul = true;
            } else if (0x3040..=0x309F).contains(&code) || (0x30A0..=0x30FF).contains(&code) {
                has_kana = true;
            } else if (0x4E00..=0x9FFF).contains(&code) {
                has_cjk = true;
            } else if (0x0400..=0x04FF).contains(&code) {
                has_cyrillic = true;
            }
        }

        if has_hangul {
            DetectedScript::Korean
        } else if has_kana {
            DetectedScript::Japanese
        } else if has_cjk {
            DetectedScript::Chinese
        } else if has_cyrillic {
            DetectedScript::Cyrillic
        } else {
            DetectedScript::Latin
        }
    }

    pub fn needs_romanization(text: &str) -> bool {
        Self::detect_script(text) != DetectedScript::Latin
    }

    /// Converts Mandarin Chinese characters to space-separated tone-marked Pinyin (`"你好" -> "nǐ hǎo"`).
    pub fn romanize_mandarin(text: &str) -> String {
        let mut tokens = Vec::new();
        let mut ascii_buf = String::new();
        for ch in text.chars() {
            if let Some(py) = ch.to_pinyin() {
                if !ascii_buf.is_empty() {
                    tokens.push(ascii_buf.trim().to_string());
                    ascii_buf.clear();
                }
                tokens.push(py.with_tone().to_string());
            } else if ch.is_whitespace() {
                if !ascii_buf.is_empty() {
                    tokens.push(ascii_buf.trim().to_string());
                    ascii_buf.clear();
                }
            } else {
                ascii_buf.push(ch);
            }
        }
        if !ascii_buf.trim().is_empty() {
            tokens.push(ascii_buf.trim().to_string());
        }
        tokens
            .into_iter()
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// Converts Hangul syllables to Revised Romanization.
    pub fn romanize_korean(text: &str) -> String {
        let mut out = String::with_capacity(text.len() * 2);
        for ch in text.chars() {
            let code = ch as u32;
            if (0xAC00..=0xD7A3).contains(&code) {
                let s_idx = code - 0xAC00;
                let cho = (s_idx / (21 * 28)) as usize;
                let jung = ((s_idx % (21 * 28)) / 28) as usize;
                let jong = (s_idx % 28) as usize;
                out.push_str(CHOSEONG_ROMAN[cho]);
                out.push_str(JUNGSEONG_ROMAN[jung]);
                out.push_str(JONGSEONG_ROMAN[jong]);
            } else {
                out.push(ch);
            }
        }
        out
    }

    /// Converts Japanese Hiragana/Katakana to Romaji (and preserves spaces naturally).
    pub fn romanize_japanese(text: &str) -> String {
        text.to_romaji()
    }

    /// Converts Russian/Ukrainian Cyrillic characters to standard Latin transliteration.
    pub fn romanize_cyrillic(text: &str) -> String {
        let mut out = String::with_capacity(text.len() * 2);
        for ch in text.chars() {
            let mapped = match ch {
                'а' => "a",
                'А' => "A",
                'б' => "b",
                'Б' => "B",
                'в' => "v",
                'В' => "V",
                'г' => "g",
                'Г' => "G",
                'д' => "d",
                'Д' => "D",
                'е' => "e",
                'Е' => "E",
                'ё' => "yo",
                'Ё' => "Yo",
                'ж' => "zh",
                'Ж' => "Zh",
                'з' => "z",
                'З' => "Z",
                'и' => "i",
                'И' => "I",
                'й' => "y",
                'Й' => "Y",
                'к' => "k",
                'К' => "K",
                'л' => "l",
                'Л' => "L",
                'м' => "m",
                'М' => "M",
                'н' => "n",
                'Н' => "N",
                'о' => "o",
                'О' => "O",
                'п' => "p",
                'П' => "P",
                'р' => "r",
                'Р' => "R",
                'с' => "s",
                'С' => "S",
                'т' => "t",
                'Т' => "T",
                'у' => "u",
                'У' => "U",
                'ф' => "f",
                'Ф' => "F",
                'х' => "kh",
                'Х' => "Kh",
                'ц' => "ts",
                'Ц' => "Ts",
                'ч' => "ch",
                'Ч' => "Ch",
                'ш' => "sh",
                'Ш' => "Sh",
                'щ' => "shch",
                'Щ' => "Shch",
                'ы' => "y",
                'Ы' => "Y",
                'э' => "e",
                'Э' => "E",
                'ю' => "yu",
                'Ю' => "Yu",
                'я' => "ya",
                'Я' => "Ya",
                'ъ' | 'ь' | 'Ъ' | 'Ь' => "",
                _ => {
                    out.push(ch);
                    continue;
                }
            };
            out.push_str(mapped);
        }
        out
    }

    /// Automatically detects script and returns romanized text (or unchanged if already Latin).
    pub fn auto_romanize(text: &str) -> Option<String> {
        match Self::detect_script(text) {
            DetectedScript::Chinese => Some(Self::romanize_mandarin(text)),
            DetectedScript::Korean => Some(Self::romanize_korean(text)),
            DetectedScript::Japanese => Some(Self::romanize_japanese(text)),
            DetectedScript::Cyrillic => Some(Self::romanize_cyrillic(text)),
            DetectedScript::Latin => None,
        }
    }
}
