/// Defines a format enum with a stable lowercase identifier, a MIME type, and
/// the usual file extensions for each variant.
///
/// The bindings expose the identifier (`as_str`) to JavaScript and Python, so
/// do not change an identifier after it is published.
macro_rules! define_formats {
    (
        $(#[$meta:meta])*
        $vis:vis enum $name:ident {
            $(
                $(#[$variant_meta:meta])*
                $variant:ident => (
                    $id:literal,
                    $mime:literal,
                    [$($extension:literal),+ $(,)?] $(,)?
                ),
            )+
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        #[non_exhaustive]
        $vis enum $name {
            $(
                $(#[$variant_meta])*
                $variant,
            )+
        }

        impl $name {
            /// Every format in this enum.
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            /// Returns the stable lowercase identifier of the format.
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $id,)+
                }
            }

            /// Returns the most common MIME type of the format.
            pub const fn mime_type(self) -> &'static str {
                match self {
                    $(Self::$variant => $mime,)+
                }
            }

            /// Returns the usual file extensions of the format, without a
            /// dot. The first extension is the most common one.
            pub const fn extensions(self) -> &'static [&'static str] {
                match self {
                    $(Self::$variant => &[$($extension),+],)+
                }
            }
        }

        impl ::std::fmt::Display for $name {
            fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                f.write_str(self.as_str())
            }
        }
    };
}

pub(crate) use define_formats;

#[cfg(test)]
mod tests {
    define_formats! {
        /// A test format.
        enum TestFormat {
            /// Portable Network Graphics.
            Png => ("png", "image/png", ["png"]),
            /// JPEG.
            Jpeg => ("jpeg", "image/jpeg", ["jpg", "jpeg"]),
        }
    }

    #[test]
    fn defines_formats() {
        assert_eq!(TestFormat::Png.as_str(), "png");
        assert_eq!(TestFormat::Png.mime_type(), "image/png");
        assert_eq!(TestFormat::Jpeg.extensions(), &["jpg", "jpeg"]);
        assert_eq!(TestFormat::Jpeg.to_string(), "jpeg");
        assert_eq!(TestFormat::ALL, &[TestFormat::Png, TestFormat::Jpeg]);
    }
}
