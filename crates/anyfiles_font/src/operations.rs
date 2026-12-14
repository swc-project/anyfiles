//! Requests shared by the Node.js and Python bindings.
use super::*;
use serde::{Deserialize, Serialize};
use std::{io, path::PathBuf};

/// Input owned by an operation, safe to move to a worker.
pub enum Source {
    /// A local file to read on the worker.
    Path(PathBuf),
    /// An immutable copy of the input byte view.
    Bytes(Arc<[u8]>),
    /// A previously opened snapshot.
    File(FontFile),
}

impl Source {
    /// Read or reuse an immutable input snapshot.
    pub fn open(&self) -> Result<FontFile> {
        match self {
            Self::Path(path) => FontFile::open(path),
            Self::Bytes(data) => FontFile::from_bytes(data.clone()),
            Self::File(file) => Ok(file.clone()),
        }
    }
}

/// Binding options for the selected operation.
#[derive(Deserialize)]
#[serde(
    tag = "operation",
    content = "options",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Request {
    /// Create a reusable snapshot.
    Open {},
    /// List the available faces.
    Faces {
        /// The language of the face names, as a BCP 47 tag. The default is `"en"`.
        language: Option<String>,
    },
    /// Read one face’s metadata.
    Info(FontInfoOptions),
    /// Read the nominal cmap and variation sequences.
    Coverage {
        /// The face to read. The default is the first face.
        face: Option<FaceSelector>,
        /// How to choose the character map.
        #[serde(default)]
        cmap: CmapPolicy,
    },
    /// Check nominal coverage of a text sample.
    PlanCoverage {
        /// The face to read. Defaults to the first face.
        face: Option<FaceSelector>,
        /// How to choose the character map.
        #[serde(default)]
        cmap: CmapPolicy,
        /// The Unicode sample to partition.
        text: String,
    },
    /// Read original glyph identities and advances.
    Glyphs {
        /// The face to read. The default is the first face.
        face: Option<FaceSelector>,
        /// How to choose the character map.
        #[serde(default)]
        cmap: CmapPolicy,
        /// The text to look up, in text order. Without text, every glyph is
        /// returned in glyph ID order.
        text: Option<String>,
        /// Whether to resolve a variation selector that follows a character
        /// of `text`. Requires `text`.
        #[serde(default)]
        resolve_variations: bool,
    },
    /// Repackage complete faces.
    Convert {
        /// The face to extract as a standalone font. The default is the whole
        /// font, including every face of a collection.
        face: Option<FaceSelector>,
        /// The container of the output.
        format: OutputFormat,
        /// Compression effort for WOFF2 output (0 to 11, default 8).
        woff2_quality: Option<u32>,
    },
    /// Build a single-face subset.
    Subset(Box<SubsetOptions>),
}

/// A binding operation returns a shared snapshot, a binary font, or inspection records.
pub enum Response {
    /// A previously opened snapshot.
    File(FontFile),
    /// Independently owned output bytes.
    Bytes(Vec<u8>),
    /// Serialized inspection records with lossless integer timestamps.
    Records(String),
}

/// A writer that stops at a byte limit.
struct Bounded {
    buffer: Vec<u8>,
    limit: usize,
}

impl io::Write for Bounded {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > self.limit - self.buffer.len() {
            return Err(io::ErrorKind::OutOfMemory.into());
        }
        self.buffer.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Serialize records, failing with [`Error::Limit`] when the text exceeds `limit` bytes.
fn encode(value: &impl Serialize, limit: usize) -> Result<String> {
    let mut out = Bounded {
        buffer: Vec::new(),
        limit,
    };
    match serde_json::to_writer(&mut out, value) {
        Ok(()) => String::from_utf8(out.buffer).map_err(|e| Error::Value(e.to_string())),
        Err(e) if e.is_io() => Err(Error::Limit),
        Err(e) => Err(Error::Value(e.to_string())),
    }
}

fn records(value: &impl Serialize) -> Result<Response> {
    encode(value, MAX_OUTPUT).map(Response::Records)
}

impl Request {
    /// Decode options and run this request on an owned input.
    pub fn execute(input: &Source, request: &str) -> Result<Response> {
        let request: Self =
            serde_json::from_str(request).map_err(|e| Error::Value(e.to_string()))?;
        let file = input.open()?;
        match request {
            Self::Open {} => Ok(Response::File(file)),
            Self::Faces { language } => records(&file.faces(language.as_deref())?),
            Self::Info(options) => records(&file.info(&options)?),
            Self::Coverage { face, cmap } => records(&file.coverage(face.as_ref(), cmap)?),
            Self::PlanCoverage { face, cmap, text } => {
                records(&file.plan_coverage(face.as_ref(), cmap, &text)?)
            }
            Self::Glyphs {
                face,
                cmap,
                text,
                resolve_variations,
            } => records(&file.glyphs(face.as_ref(), cmap, text.as_deref(), resolve_variations)?),
            Self::Convert {
                face,
                format,
                woff2_quality,
            } => file
                .convert_with_quality(format, face.as_ref(), woff2_quality)
                .map(Response::Bytes),
            Self::Subset(options) => file.subset(&options).map(Response::Bytes),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoded_records_stop_at_the_limit() {
        let value = vec!["alpha", "beta"];
        let text = serde_json::to_string(&value).unwrap();
        assert_eq!(encode(&value, text.len()).unwrap(), text);
        assert!(matches!(encode(&value, text.len() - 1), Err(Error::Limit)));
    }

    #[test]
    fn palette_text_can_exceed_its_memory_estimate() {
        let palette = FontPalette {
            index: 0,
            flags: 0,
            name_id: Some(u16::MAX - 1),
            colors: vec![u32::MAX; 16],
            entry_name_ids: vec![Some(u16::MAX - 1); 16],
        };
        let estimate = 16 * 8;
        assert!(matches!(encode(&palette, estimate), Err(Error::Limit)));
        assert!(encode(&palette, MAX_OUTPUT).unwrap().len() > estimate);
    }
}
