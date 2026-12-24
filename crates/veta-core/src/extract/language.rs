//! Language names. Books use "en" or "en-US" where video files use "eng", and one filter should
//! find both.

/// ISO 639-1, 639-2 (both forms where they differ) and the name in English.
const LANGUAGES: [(&str, &str, &str, &str); 48] = [
    ("ar", "ara", "ara", "Arabic"),
    ("bg", "bul", "bul", "Bulgarian"),
    ("bn", "ben", "ben", "Bengali"),
    ("ca", "cat", "cat", "Catalan"),
    ("cs", "ces", "cze", "Czech"),
    ("da", "dan", "dan", "Danish"),
    ("de", "deu", "ger", "German"),
    ("el", "ell", "gre", "Greek"),
    ("en", "eng", "eng", "English"),
    ("es", "spa", "spa", "Spanish"),
    ("et", "est", "est", "Estonian"),
    ("eu", "eus", "baq", "Basque"),
    ("fa", "fas", "per", "Persian"),
    ("fi", "fin", "fin", "Finnish"),
    ("fr", "fra", "fre", "French"),
    ("gl", "glg", "glg", "Galician"),
    ("he", "heb", "heb", "Hebrew"),
    ("hi", "hin", "hin", "Hindi"),
    ("hr", "hrv", "hrv", "Croatian"),
    ("hu", "hun", "hun", "Hungarian"),
    ("hy", "hye", "arm", "Armenian"),
    ("id", "ind", "ind", "Indonesian"),
    ("is", "isl", "ice", "Icelandic"),
    ("it", "ita", "ita", "Italian"),
    ("ja", "jpn", "jpn", "Japanese"),
    ("ka", "kat", "geo", "Georgian"),
    ("ko", "kor", "kor", "Korean"),
    ("la", "lat", "lat", "Latin"),
    ("lt", "lit", "lit", "Lithuanian"),
    ("lv", "lav", "lav", "Latvian"),
    ("ms", "msa", "may", "Malay"),
    ("nl", "nld", "dut", "Dutch"),
    ("no", "nor", "nob", "Norwegian"),
    ("pl", "pol", "pol", "Polish"),
    ("pt", "por", "por", "Portuguese"),
    ("ro", "ron", "rum", "Romanian"),
    ("ru", "rus", "rus", "Russian"),
    ("sk", "slk", "slo", "Slovak"),
    ("sl", "slv", "slv", "Slovenian"),
    ("sr", "srp", "srp", "Serbian"),
    ("sv", "swe", "swe", "Swedish"),
    ("ta", "tam", "tam", "Tamil"),
    ("th", "tha", "tha", "Thai"),
    ("tl", "tgl", "fil", "Tagalog"),
    ("tr", "tur", "tur", "Turkish"),
    ("uk", "ukr", "ukr", "Ukrainian"),
    ("vi", "vie", "vie", "Vietnamese"),
    ("zh", "zho", "chi", "Chinese"),
];

/// The language's name, its code when it isn't in the table, or `None` when none is given.
pub fn name(code: &str) -> Option<String> {
    let code = code.trim().to_lowercase();
    let primary = code.split(['-', '_']).next().unwrap_or_default();
    if matches!(primary, "" | "und" | "mul" | "zxx" | "mis" | "unk") {
        return None;
    }
    let known = LANGUAGES.iter().find(|(two, three, other, _)| [*two, *three, *other].contains(&primary));
    Some(known.map_or_else(|| code.clone(), |(_, _, _, name)| (*name).to_owned()))
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_form_of_a_code_is_one_language() {
        for code in ["en", "en-US", "ENG", "en_GB"] {
            assert_eq!(super::name(code).as_deref(), Some("English"));
        }
        assert_eq!(super::name("ger"), super::name("deu"));
        assert_eq!(super::name("nah").as_deref(), Some("nah"));
        assert_eq!(super::name("und"), None);
        assert_eq!(super::name(" "), None);
    }
}
