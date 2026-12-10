use crate::{Error, Result};

/// A filename or comment encoding used by an archive.
#[derive(Clone, Copy, Debug)]
pub enum TextEncoding {
    /// UTF-8.
    Utf8,
    /// DOS code page 437.
    Cp437,
    /// ISO-8859-1, including its C1 control range.
    Latin1,
    /// An encoding implemented by encoding_rs.
    Other(&'static encoding_rs::Encoding),
}

const CP437: [char; 128] = [
    '\u{c7}', '\u{fc}', '\u{e9}', '\u{e2}', '\u{e4}', '\u{e0}', '\u{e5}', '\u{e7}', '\u{ea}',
    '\u{eb}', '\u{e8}', '\u{ef}', '\u{ee}', '\u{ec}', '\u{c4}', '\u{c5}', '\u{c9}', '\u{e6}',
    '\u{c6}', '\u{f4}', '\u{f6}', '\u{f2}', '\u{fb}', '\u{f9}', '\u{ff}', '\u{d6}', '\u{dc}',
    '\u{a2}', '\u{a3}', '\u{a5}', '\u{20a7}', '\u{192}', '\u{e1}', '\u{ed}', '\u{f3}', '\u{fa}',
    '\u{f1}', '\u{d1}', '\u{aa}', '\u{ba}', '\u{bf}', '\u{2310}', '\u{ac}', '\u{bd}', '\u{bc}',
    '\u{a1}', '\u{ab}', '\u{bb}', '\u{2591}', '\u{2592}', '\u{2593}', '\u{2502}', '\u{2524}',
    '\u{2561}', '\u{2562}', '\u{2556}', '\u{2555}', '\u{2563}', '\u{2551}', '\u{2557}', '\u{255d}',
    '\u{255c}', '\u{255b}', '\u{2510}', '\u{2514}', '\u{2534}', '\u{252c}', '\u{251c}', '\u{2500}',
    '\u{253c}', '\u{255e}', '\u{255f}', '\u{255a}', '\u{2554}', '\u{2569}', '\u{2566}', '\u{2560}',
    '\u{2550}', '\u{256c}', '\u{2567}', '\u{2568}', '\u{2564}', '\u{2565}', '\u{2559}', '\u{2558}',
    '\u{2552}', '\u{2553}', '\u{256b}', '\u{256a}', '\u{2518}', '\u{250c}', '\u{2588}', '\u{2584}',
    '\u{258c}', '\u{2590}', '\u{2580}', '\u{3b1}', '\u{df}', '\u{393}', '\u{3c0}', '\u{3a3}',
    '\u{3c3}', '\u{b5}', '\u{3c4}', '\u{3a6}', '\u{398}', '\u{3a9}', '\u{3b4}', '\u{221e}',
    '\u{3c6}', '\u{3b5}', '\u{2229}', '\u{2261}', '\u{b1}', '\u{2265}', '\u{2264}', '\u{2320}',
    '\u{2321}', '\u{f7}', '\u{2248}', '\u{b0}', '\u{2219}', '\u{b7}', '\u{221a}', '\u{207f}',
    '\u{b2}', '\u{25a0}', '\u{a0}',
];

impl TextEncoding {
    /// Look up a case-insensitive encoding label.
    pub fn for_label(label: &str) -> Result<Self> {
        Ok(match label.to_ascii_lowercase().as_str() {
            "cp437" | "ibm437" => Self::Cp437,
            "iso-8859-1" | "latin1" => Self::Latin1,
            "utf8" | "utf-8" => Self::Utf8,
            "cp932" => Self::Other(encoding_rs::SHIFT_JIS),
            "cp949" => Self::Other(encoding_rs::EUC_KR),
            "cp936" => Self::Other(encoding_rs::GBK),
            label => Self::Other(
                encoding_rs::Encoding::for_label(label.as_bytes())
                    .ok_or_else(|| Error::new("ERR_INVALID_ARG_VALUE", "unknown text encoding"))?,
            ),
        })
    }
    pub(crate) fn decode(self, bytes: &[u8]) -> Result<String> {
        let utf8 = || {
            std::str::from_utf8(bytes)
                .map(str::to_owned)
                .map_err(Error::invalid)
        };
        match self {
            Self::Utf8 => utf8(),
            Self::Cp437 if bytes.is_ascii() => utf8(),
            Self::Cp437 => Ok(bytes
                .iter()
                .map(|&b| {
                    if b < 128 {
                        char::from(b)
                    } else {
                        CP437[usize::from(b - 128)]
                    }
                })
                .collect()),
            Self::Latin1 => Ok(bytes.iter().copied().map(char::from).collect()),
            Self::Other(e) => e
                .decode_without_bom_handling_and_without_replacement(bytes)
                .map(|s| s.into_owned())
                .ok_or_else(|| Error::invalid("invalid encoded text")),
        }
    }
    pub(crate) fn comment(self, bytes: &[u8]) -> String {
        match self {
            Self::Utf8 => String::from_utf8_lossy(bytes).into_owned(),
            Self::Other(e) => e.decode_without_bom_handling(bytes).0.into_owned(),
            _ => self.decode(bytes).unwrap_or_default(),
        }
    }
}

impl TextEncoding {
    /// Encode text without silently replacing unrepresentable characters.
    pub fn encode(self, text: &str) -> Result<Vec<u8>> {
        let invalid = || {
            Error::new(
                "ERR_INVALID_ARG_VALUE",
                "text cannot be represented in the selected encoding",
            )
        };
        match self {
            Self::Utf8 => Ok(text.as_bytes().to_vec()),
            Self::Cp437 if text.is_ascii() => Ok(text.as_bytes().to_vec()),
            Self::Latin1 => text
                .chars()
                .map(|c| u8::try_from(u32::from(c)).map_err(|_| invalid()))
                .collect(),
            Self::Cp437 => text
                .chars()
                .map(|c| {
                    if c.is_ascii() {
                        Ok(c as u8)
                    } else {
                        CP437
                            .iter()
                            .position(|v| *v == c)
                            .map(|n| (n + 128) as u8)
                            .ok_or_else(invalid)
                    }
                })
                .collect(),
            Self::Other(e) => {
                let (bytes, effective, failed) = e.encode(text);
                if failed || effective != e {
                    Err(invalid())
                } else {
                    Ok(bytes.into_owned())
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cp437_decodes_ascii_and_high_bytes() {
        let encoding = TextEncoding::Cp437;
        assert_eq!(
            encoding.decode(b"readings/001.jsonl").unwrap(),
            "readings/001.jsonl"
        );
        assert_eq!(encoding.decode(b"caf\xC3\xA9.txt").unwrap(), "caf├⌐.txt");
        assert_eq!(encoding.encode("café.txt").unwrap(), b"caf\x82.txt");
    }

    #[test]
    fn rejects_substitute_output_encodings() {
        for label in ["utf-16le", "utf-16be"] {
            assert_eq!(
                TextEncoding::for_label(label)
                    .unwrap()
                    .encode("test")
                    .unwrap_err()
                    .code,
                "ERR_INVALID_ARG_VALUE"
            );
        }
    }
}
