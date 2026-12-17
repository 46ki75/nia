use crate::{RichText, wire};

wire::payloads! {
    /// The shared payload of image, audio, video, PDF and file blocks.
    pub struct Media {
        /// Location or upload reference for the binary content.
        #[serde(flatten)]
        pub source: FileSource,
        /// Display name, if provided.
        pub name: Option<String>,
        /// Caption runs in reading order.
        #[serde(default)]
        pub caption: Vec<RichText>,
    }

    /// How Notion identifies the underlying media.
    #[serde(tag = "type", rename_all = "snake_case")]
    pub enum FileSource {
        /// Media hosted outside Notion.
        External {
            /// URL of the external asset.
            external: Link,
        },
        /// Media served through a temporary Notion URL.
        File {
            /// Signed URL and its expiration.
            file: HostedFile,
        },
        /// An upload that has not been resolved to a URL.
        FileUpload {
            /// Reference to the upload.
            file_upload: Upload,
        },
        /// A source type not recognized by this crate.
        #[serde(other)]
        Unknown,
    }

    /// A URL used by a link, external asset, or preview.
    pub struct Link {
        /// Destination URL as supplied by Notion.
        pub url: String,
    }

    /// A signed Notion URL is temporary, not a permanent asset identifier.
    pub struct HostedFile {
        /// Temporary download URL.
        pub url: String,
        /// ISO 8601 timestamp at which the URL expires.
        pub expiry_time: String,
    }

    /// A file upload referenced by ID rather than by download URL.
    pub struct Upload {
        /// Notion upload identifier.
        pub id: String,
    }

    /// An image-based emoji defined by the workspace.
    pub struct CustomEmoji {
        /// Workspace emoji identifier.
        pub id: String,
        /// Short name used to insert the emoji.
        pub name: String,
        /// URL of the emoji image.
        pub url: String,
    }

    /// Icons on callouts and on paragraphs used as tab labels.
    #[serde(tag = "type", rename_all = "snake_case")]
    pub enum Icon {
        /// A Unicode emoji.
        Emoji {
            /// The full Unicode sequence for the emoji.
            emoji: String,
        },
        /// A workspace-defined emoji.
        CustomEmoji {
            /// Name and image of the workspace emoji.
            custom_emoji: CustomEmoji,
        },
        /// A built-in Notion icon.
        Icon {
            /// Icon library name and optional color.
            icon: NativeIcon,
        },
        /// An externally hosted icon.
        External {
            /// URL of the external asset.
            external: Link,
        },
        /// An icon served through a temporary Notion URL.
        File {
            /// Signed URL and its expiration.
            file: HostedFile,
        },
        /// An icon type not recognized by this crate.
        #[serde(other)]
        Unknown,
    }

    /// An icon selected from the Notion icon library.
    pub struct NativeIcon {
        /// Name of the glyph in the icon library.
        pub name: String,
        /// Icon color token, if supplied.
        pub color: Option<String>,
    }
}
