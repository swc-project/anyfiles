//! Python binding for the video family of `anyformat`.

use anyformat::video::VideoFormat;
use pyo3::prelude::*;

/// A format identified by `detect`.
#[pyclass(frozen, eq, hash, get_all, module = "anyformat_video")]
#[derive(PartialEq, Eq, Hash)]
struct DetectedFormat {
    /// The stable lowercase identifier of the format, for example `"mp4"`.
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

/// Identifies the video format of `data` from its leading bytes.
///
/// Returns `None` when the format is not recognized.
#[pyfunction]
fn detect(data: &[u8]) -> Option<DetectedFormat> {
    anyformat::video::detect(data).map(|format| DetectedFormat {
        format: format.as_str(),
        mime_type: format.mime_type(),
    })
}

/// Returns the identifiers of every format that `detect` can return.
#[pyfunction]
fn supported_formats() -> Vec<&'static str> {
    VideoFormat::ALL
        .iter()
        .copied()
        .map(VideoFormat::as_str)
        .collect()
}

#[pymodule(name = "_native")]
fn anyformat_video_python(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<DetectedFormat>()?;
    m.add_function(wrap_pyfunction!(detect, m)?)?;
    m.add_function(wrap_pyfunction!(supported_formats, m)?)?;
    Ok(())
}
