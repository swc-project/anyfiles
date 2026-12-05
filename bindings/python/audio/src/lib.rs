//! Python binding for the audio family of `anyformat`.

use anyformat::audio::AudioFormat;
use pyo3::prelude::*;

/// A format identified by `detect`.
#[pyclass(frozen, eq, hash, get_all, module = "anyformat_audio")]
#[derive(PartialEq, Eq, Hash)]
struct DetectedFormat {
    /// The stable lowercase identifier of the format, for example `"mp3"`.
    format: &'static str,
    /// The most common MIME type of the format.
    mime_type: &'static str,
}

#[pymethods]
impl DetectedFormat {
    fn __repr__(&self) -> String {
        format!(
            "DetectedFormat(format='{}', mime_type='{}')",
            self.format, self.mime_type
        )
    }
}

/// Identifies the audio format of `data` from its leading bytes.
///
/// Returns `None` when the format is not recognized.
#[pyfunction]
fn detect(data: &[u8]) -> Option<DetectedFormat> {
    anyformat::audio::detect(data).map(|format| DetectedFormat {
        format: format.as_str(),
        mime_type: format.mime_type(),
    })
}

/// Returns the identifiers of every format that `detect` can return.
#[pyfunction]
fn supported_formats() -> Vec<&'static str> {
    AudioFormat::ALL
        .iter()
        .copied()
        .map(AudioFormat::as_str)
        .collect()
}

#[pymodule(name = "_native")]
fn anyformat_audio_python(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<DetectedFormat>()?;
    m.add_function(wrap_pyfunction!(detect, m)?)?;
    m.add_function(wrap_pyfunction!(supported_formats, m)?)?;
    Ok(())
}
