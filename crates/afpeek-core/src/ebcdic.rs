//! EBCDIC code pages, for names and text.
//!
//! The AFPC references do not list code page contents: these tables come from
//! the IBM CDRA mappings as shipped in Python's `cp500` and `cp037` codecs.

/// Single-byte EBCDIC code page.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum CodePage {
    /// International Latin-1 (CCSID 500).
    #[default]
    Cp500,
    /// US/Canada (CCSID 37).
    Cp037,
}

impl CodePage {
    pub const ALL: [CodePage; 2] = [CodePage::Cp500, CodePage::Cp037];

    pub fn name(self) -> &'static str {
        match self {
            CodePage::Cp500 => "CP500",
            CodePage::Cp037 => "CP037",
        }
    }

    /// From its name, case ignored: `cp500`, `CP037`.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|cp| cp.name().eq_ignore_ascii_case(name))
    }

    fn table(self) -> &'static [char; 256] {
        match self {
            CodePage::Cp500 => &CP500,
            CodePage::Cp037 => &CP037,
        }
    }

    pub fn char(self, byte: u8) -> char {
        self.table()[usize::from(byte)]
    }

    /// Byte encoding `c`, if the code page has it.
    pub fn encode(self, c: char) -> Option<u8> {
        self.table().iter().position(|&t| t == c).map(|b| b as u8)
    }
}

pub fn decode(bytes: &[u8], cp: CodePage) -> String {
    bytes.iter().map(|&b| cp.char(b)).collect()
}

/// For display: control characters become `·`, trailing spaces are dropped.
pub fn decode_printable(bytes: &[u8], cp: CodePage) -> String {
    let text: String = bytes
        .iter()
        .map(|&b| cp.char(b))
        .map(|c| if c.is_control() { '·' } else { c })
        .collect();
    text.trim_end_matches(' ').to_owned()
}

static CP500: [char; 256] = [
    '\u{00}', '\u{01}', '\u{02}', '\u{03}', '\u{9c}', '\u{09}', '\u{86}', '\u{7f}', // 00
    '\u{97}', '\u{8d}', '\u{8e}', '\u{0b}', '\u{0c}', '\u{0d}', '\u{0e}', '\u{0f}', // 08
    '\u{10}', '\u{11}', '\u{12}', '\u{13}', '\u{9d}', '\u{85}', '\u{08}', '\u{87}', // 10
    '\u{18}', '\u{19}', '\u{92}', '\u{8f}', '\u{1c}', '\u{1d}', '\u{1e}', '\u{1f}', // 18
    '\u{80}', '\u{81}', '\u{82}', '\u{83}', '\u{84}', '\u{0a}', '\u{17}', '\u{1b}', // 20
    '\u{88}', '\u{89}', '\u{8a}', '\u{8b}', '\u{8c}', '\u{05}', '\u{06}', '\u{07}', // 28
    '\u{90}', '\u{91}', '\u{16}', '\u{93}', '\u{94}', '\u{95}', '\u{96}', '\u{04}', // 30
    '\u{98}', '\u{99}', '\u{9a}', '\u{9b}', '\u{14}', '\u{15}', '\u{9e}', '\u{1a}', // 38
    ' ', '\u{a0}', 'â', 'ä', 'à', 'á', 'ã', 'å', // 40
    'ç', 'ñ', '[', '.', '<', '(', '+', '!', // 48
    '&', 'é', 'ê', 'ë', 'è', 'í', 'î', 'ï', // 50
    'ì', 'ß', ']', '$', '*', ')', ';', '^', // 58
    '-', '/', 'Â', 'Ä', 'À', 'Á', 'Ã', 'Å', // 60
    'Ç', 'Ñ', '¦', ',', '%', '_', '>', '?', // 68
    'ø', 'É', 'Ê', 'Ë', 'È', 'Í', 'Î', 'Ï', // 70
    'Ì', '`', ':', '#', '@', '\'', '=', '"', // 78
    'Ø', 'a', 'b', 'c', 'd', 'e', 'f', 'g', // 80
    'h', 'i', '«', '»', 'ð', 'ý', 'þ', '±', // 88
    '°', 'j', 'k', 'l', 'm', 'n', 'o', 'p', // 90
    'q', 'r', 'ª', 'º', 'æ', '¸', 'Æ', '¤', // 98
    'µ', '~', 's', 't', 'u', 'v', 'w', 'x', // A0
    'y', 'z', '¡', '¿', 'Ð', 'Ý', 'Þ', '®', // A8
    '¢', '£', '¥', '·', '©', '§', '¶', '¼', // B0
    '½', '¾', '¬', '|', '¯', '¨', '´', '×', // B8
    '{', 'A', 'B', 'C', 'D', 'E', 'F', 'G', // C0
    'H', 'I', '\u{ad}', 'ô', 'ö', 'ò', 'ó', 'õ', // C8
    '}', 'J', 'K', 'L', 'M', 'N', 'O', 'P', // D0
    'Q', 'R', '¹', 'û', 'ü', 'ù', 'ú', 'ÿ', // D8
    '\\', '÷', 'S', 'T', 'U', 'V', 'W', 'X', // E0
    'Y', 'Z', '²', 'Ô', 'Ö', 'Ò', 'Ó', 'Õ', // E8
    '0', '1', '2', '3', '4', '5', '6', '7', // F0
    '8', '9', '³', 'Û', 'Ü', 'Ù', 'Ú', '\u{9f}', // F8
];
static CP037: [char; 256] = [
    '\u{00}', '\u{01}', '\u{02}', '\u{03}', '\u{9c}', '\u{09}', '\u{86}', '\u{7f}', // 00
    '\u{97}', '\u{8d}', '\u{8e}', '\u{0b}', '\u{0c}', '\u{0d}', '\u{0e}', '\u{0f}', // 08
    '\u{10}', '\u{11}', '\u{12}', '\u{13}', '\u{9d}', '\u{85}', '\u{08}', '\u{87}', // 10
    '\u{18}', '\u{19}', '\u{92}', '\u{8f}', '\u{1c}', '\u{1d}', '\u{1e}', '\u{1f}', // 18
    '\u{80}', '\u{81}', '\u{82}', '\u{83}', '\u{84}', '\u{0a}', '\u{17}', '\u{1b}', // 20
    '\u{88}', '\u{89}', '\u{8a}', '\u{8b}', '\u{8c}', '\u{05}', '\u{06}', '\u{07}', // 28
    '\u{90}', '\u{91}', '\u{16}', '\u{93}', '\u{94}', '\u{95}', '\u{96}', '\u{04}', // 30
    '\u{98}', '\u{99}', '\u{9a}', '\u{9b}', '\u{14}', '\u{15}', '\u{9e}', '\u{1a}', // 38
    ' ', '\u{a0}', 'â', 'ä', 'à', 'á', 'ã', 'å', // 40
    'ç', 'ñ', '¢', '.', '<', '(', '+', '|', // 48
    '&', 'é', 'ê', 'ë', 'è', 'í', 'î', 'ï', // 50
    'ì', 'ß', '!', '$', '*', ')', ';', '¬', // 58
    '-', '/', 'Â', 'Ä', 'À', 'Á', 'Ã', 'Å', // 60
    'Ç', 'Ñ', '¦', ',', '%', '_', '>', '?', // 68
    'ø', 'É', 'Ê', 'Ë', 'È', 'Í', 'Î', 'Ï', // 70
    'Ì', '`', ':', '#', '@', '\'', '=', '"', // 78
    'Ø', 'a', 'b', 'c', 'd', 'e', 'f', 'g', // 80
    'h', 'i', '«', '»', 'ð', 'ý', 'þ', '±', // 88
    '°', 'j', 'k', 'l', 'm', 'n', 'o', 'p', // 90
    'q', 'r', 'ª', 'º', 'æ', '¸', 'Æ', '¤', // 98
    'µ', '~', 's', 't', 'u', 'v', 'w', 'x', // A0
    'y', 'z', '¡', '¿', 'Ð', 'Ý', 'Þ', '®', // A8
    '^', '£', '¥', '·', '©', '§', '¶', '¼', // B0
    '½', '¾', '[', ']', '¯', '¨', '´', '×', // B8
    '{', 'A', 'B', 'C', 'D', 'E', 'F', 'G', // C0
    'H', 'I', '\u{ad}', 'ô', 'ö', 'ò', 'ó', 'õ', // C8
    '}', 'J', 'K', 'L', 'M', 'N', 'O', 'P', // D0
    'Q', 'R', '¹', 'û', 'ü', 'ù', 'ú', 'ÿ', // D8
    '\\', '÷', 'S', 'T', 'U', 'V', 'W', 'X', // E0
    'Y', 'Z', '²', 'Ô', 'Ö', 'Ò', 'Ó', 'Õ', // E8
    '0', '1', '2', '3', '4', '5', '6', '7', // F0
    '8', '9', '³', 'Û', 'Ü', 'Ù', 'Ú', '\u{9f}', // F8
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_are_permutations() {
        for cp in [CodePage::Cp500, CodePage::Cp037] {
            let mut chars = cp.table().to_vec();
            chars.sort_unstable();
            chars.dedup();
            assert_eq!(chars.len(), 256, "{}", cp.name());
            assert!(chars.iter().all(|&c| u32::from(c) < 256));
        }
    }

    #[test]
    fn decodes_names() {
        let page = [0xD7, 0xC1, 0xC7, 0xC5, 0xF0, 0xF0, 0xF0, 0xF1];
        assert_eq!(decode(&page, CodePage::default()), "PAGE0001");
        assert_eq!(decode(&[0x81, 0x40, 0x5A], CodePage::Cp500), "a ]");
    }

    #[test]
    fn names() {
        assert_eq!(CodePage::from_name("cp037"), Some(CodePage::Cp037));
        assert_eq!(CodePage::from_name("CP500"), Some(CodePage::Cp500));
        assert_eq!(CodePage::from_name("cp1047"), None);
    }

    #[test]
    fn encodes_back() {
        assert_eq!(CodePage::Cp500.encode('['), Some(0x4A));
        assert_eq!(CodePage::Cp037.encode('['), Some(0xBA));
        assert_eq!(CodePage::Cp500.encode('€'), None);
    }

    #[test]
    fn code_pages_differ() {
        assert_eq!(CodePage::Cp500.char(0x4A), '[');
        assert_eq!(CodePage::Cp037.char(0x4A), '¢');
    }

    #[test]
    fn printable_drops_controls_and_trailing_spaces() {
        assert_eq!(
            decode_printable(&[0xC1, 0x00, 0xC2, 0x40, 0x40], CodePage::Cp500),
            "A·B"
        );
        // X'FFFF', the "any name" of End fields.
        assert_eq!(decode_printable(&[0xFF, 0xFF, 0x40], CodePage::Cp500), "··");
    }
}
