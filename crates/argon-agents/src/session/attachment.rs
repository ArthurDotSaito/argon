use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};

use crate::Transport;

pub const MAX_ATTACHMENTS: usize = 8;
pub const MAX_ATTACHMENT_BYTES: u64 = 5 * 1024 * 1024;
pub const IMAGES_UNSUPPORTED: &str = "Este agente ainda não recebe imagens pelo Argon";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    pub path: PathBuf,
    pub media_type: String,
}

impl Attachment {
    pub fn file_name(&self) -> String {
        self.path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default()
    }
}

pub fn image_media_type(path_or_ext: impl AsRef<Path>) -> Option<&'static str> {
    let path = path_or_ext.as_ref();
    let ext = path
        .extension()
        .or_else(|| path.file_name())?
        .to_str()?
        .to_ascii_lowercase();
    match ext.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

pub fn supports_images(transport: Transport) -> bool {
    matches!(
        transport,
        Transport::ClaudeStream | Transport::CodexAppServer | Transport::OpencodeServe
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EncodedImage {
    pub media_type: String,
    pub data: String,
}

impl EncodedImage {
    pub fn data_url(&self) -> String {
        format!("data:{};base64,{}", self.media_type, self.data)
    }
}

pub(crate) async fn encode_images(
    attachments: &[Attachment],
) -> std::result::Result<Vec<EncodedImage>, String> {
    let mut encoded = Vec::with_capacity(attachments.len());
    for attachment in attachments {
        let bytes = tokio::fs::read(&attachment.path).await.map_err(|error| {
            format!(
                "não consegui ler a imagem {}: {error}",
                attachment.path.display()
            )
        })?;
        encoded.push(EncodedImage {
            media_type: attachment.media_type.clone(),
            data: STANDARD.encode(bytes),
        });
    }
    Ok(encoded)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_type_comes_from_the_extension_or_a_bare_extension() {
        assert_eq!(image_media_type("shot.PNG"), Some("image/png"));
        assert_eq!(image_media_type("a/b/photo.jpg"), Some("image/jpeg"));
        assert_eq!(image_media_type("photo.jpeg"), Some("image/jpeg"));
        assert_eq!(image_media_type("anim.gif"), Some("image/gif"));
        assert_eq!(image_media_type("pic.webp"), Some("image/webp"));
        assert_eq!(image_media_type("webp"), Some("image/webp"));
        assert_eq!(image_media_type("jpg"), Some("image/jpeg"));
        assert_eq!(image_media_type("scan.bmp"), None);
        assert_eq!(image_media_type("notes.txt"), None);
        assert_eq!(image_media_type(""), None);
    }

    #[test]
    fn only_native_drivers_take_images() {
        assert!(supports_images(Transport::ClaudeStream));
        assert!(supports_images(Transport::CodexAppServer));
        assert!(supports_images(Transport::OpencodeServe));
        assert!(!supports_images(Transport::Acp));
        assert!(!supports_images(Transport::Headless));
    }

    #[test]
    fn file_name_is_the_last_path_component() {
        let attachment = Attachment {
            path: PathBuf::from("dir").join("1-shot.png"),
            media_type: "image/png".into(),
        };
        assert_eq!(attachment.file_name(), "1-shot.png");
    }

    #[test]
    fn data_url_carries_the_media_type() {
        let image = EncodedImage {
            media_type: "image/png".into(),
            data: "AAEC".into(),
        };
        assert_eq!(image.data_url(), "data:image/png;base64,AAEC");
    }

    #[tokio::test]
    async fn encoding_reads_and_base64s_each_file() {
        let path = std::env::temp_dir().join(format!("argon-encode-{}.png", std::process::id()));
        std::fs::write(&path, [0u8, 1, 2]).unwrap();
        let attachment = Attachment {
            path: path.clone(),
            media_type: "image/png".into(),
        };
        let encoded = encode_images(&[attachment]).await.unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(
            encoded,
            [EncodedImage {
                media_type: "image/png".into(),
                data: "AAEC".into(),
            }]
        );
    }

    #[tokio::test]
    async fn a_missing_file_fails_with_its_path() {
        let path = std::env::temp_dir().join("argon-encode-missing-file.png");
        let attachment = Attachment {
            path: path.clone(),
            media_type: "image/png".into(),
        };
        let error = encode_images(&[attachment]).await.unwrap_err();
        assert!(error.starts_with("não consegui ler a imagem"));
        assert!(error.contains(&path.display().to_string()));
    }
}
