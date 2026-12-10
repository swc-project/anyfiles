//! Clean-room XML 1.0 + Namespaces streaming parser, streaming writer,
//! lossless DOM tree, and QName path query/edit engine.

pub mod chars;
pub mod path;
pub mod reader;
pub mod tree;
pub mod writer;

pub use reader::{
    NsDecl, QName, StartElement, XmlAttribute, XmlDecl, XmlEvent, XmlReader, XmlReaderOptions,
};
pub use tree::{XmlDocument, XmlElement, XmlNode};
pub use writer::{ElementStart, XmlWriter};
