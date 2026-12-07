//! Resource Interchange File Format (RIFF) helpers.

use crate::{FourCc, read_fourcc};

/// Returns the form type of a RIFF file, for example `WAVE`, `WEBP`, or
/// `AVI `, or `None` when `data` does not start with a RIFF header.
pub fn form_type(data: &[u8]) -> Option<FourCc> {
    if read_fourcc(data, 0)? != *b"RIFF" {
        return None;
    }
    read_fourcc(data, 8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_form_type() {
        assert_eq!(form_type(b"RIFF\x24\x00\x00\x00WAVEfmt "), Some(*b"WAVE"));
        assert_eq!(form_type(b"RIFX\x24\x00\x00\x00WAVEfmt "), None);
        assert_eq!(form_type(b"RIFF\x24\x00"), None);
    }
}
