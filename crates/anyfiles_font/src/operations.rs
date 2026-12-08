//! Requests shared by the Node.js and Python bindings.
use super::*;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Input owned by an operation, safe to move to a worker.
pub enum Source {
    Path(PathBuf),
    Bytes(Arc<[u8]>),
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
    Open {},
    Faces {
        language: Option<String>,
    },
    Info(FontInfoOptions),
    Coverage {
        face: Option<FaceSelector>,
        #[serde(default)]
        cmap: CmapPolicy,
    },
    Glyphs {
        face: Option<FaceSelector>,
        #[serde(default)]
        cmap: CmapPolicy,
        text: Option<String>,
        #[serde(default)]
        resolve_variations: bool,
    },
    Convert {
        face: Option<FaceSelector>,
        format: OutputFormat,
    },
    Subset(Box<SubsetOptions>),
}

/// A binding operation returns a shared snapshot, a binary font, or inspection records.
pub enum Response {
    File(FontFile),
    Bytes(Vec<u8>),
    Records(String),
}

fn records(value: &impl Serialize) -> Result<Response> {
    serde_json::to_string(value)
        .map(Response::Records)
        .map_err(|e| Error::Value(e.to_string()))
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
            Self::Glyphs {
                face,
                cmap,
                text,
                resolve_variations,
            } => records(&file.glyphs(face.as_ref(), cmap, text.as_deref(), resolve_variations)?),
            Self::Convert { face, format } => {
                file.convert(format, face.as_ref()).map(Response::Bytes)
            }
            Self::Subset(options) => file.subset(&options).map(Response::Bytes),
        }
    }
}
