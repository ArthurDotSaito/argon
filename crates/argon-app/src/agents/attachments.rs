use std::borrow::Cow;
use std::fs::{File, OpenOptions};
use std::io::{Cursor, ErrorKind, Write as _};
use std::path::{Path, PathBuf};

use argon_agents::{Attachment, MAX_ATTACHMENT_BYTES, MAX_ATTACHMENTS, image_media_type};
use argon_core::Paths;
use gpui_kit::ImageFormat;

use super::panel_labels as labels;

const ATTACHMENTS_DIR: &str = "attachments";
const PASTED_STEM: &str = "colada";
const FALLBACK_STEM: &str = "imagem";
const STEM_LIMIT: usize = 48;
const CLAIM_ATTEMPTS: u32 = 1000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AttachError {
    Unsupported(String),
    TooLarge,
    TooMany,
    Io(String),
}

impl AttachError {
    pub fn message(&self) -> String {
        match self {
            AttachError::Unsupported(format) => labels::unsupported_image_format(format),
            AttachError::TooLarge => labels::IMAGE_TOO_LARGE.to_owned(),
            AttachError::TooMany => labels::TOO_MANY_IMAGES.to_owned(),
            AttachError::Io(error) => labels::image_io_failed(error),
        }
    }
}

fn io_error(error: std::io::Error) -> AttachError {
    AttachError::Io(error.to_string())
}

pub fn attachments_dir(session_id: &str) -> PathBuf {
    Paths::resolve()
        .sessions_dir()
        .join(session_id)
        .join(ATTACHMENTS_DIR)
}

pub fn check_room(pending: usize) -> Result<(), AttachError> {
    if pending >= MAX_ATTACHMENTS {
        Err(AttachError::TooMany)
    } else {
        Ok(())
    }
}

fn check_size(bytes: u64) -> Result<(), AttachError> {
    if bytes > MAX_ATTACHMENT_BYTES {
        Err(AttachError::TooLarge)
    } else {
        Ok(())
    }
}

fn format_label(path: &Path) -> String {
    path.extension()
        .or_else(|| path.file_name())
        .map(|name| name.to_string_lossy().to_uppercase())
        .unwrap_or_default()
}

pub fn sanitize_stem(name: &str) -> String {
    let mut stem = String::new();
    for ch in name.chars() {
        if ch.is_alphanumeric() || ch == '_' {
            stem.push(ch);
        } else if !stem.is_empty() && !stem.ends_with('-') {
            stem.push('-');
        }
        if stem.chars().count() >= STEM_LIMIT {
            break;
        }
    }
    let stem = stem.trim_end_matches('-');
    if stem.is_empty() {
        FALLBACK_STEM.to_owned()
    } else {
        stem.to_owned()
    }
}

fn leading_number(name: &str) -> Option<u32> {
    let rest = name
        .strip_prefix(PASTED_STEM)
        .and_then(|rest| rest.strip_prefix('-'))
        .unwrap_or(name);
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

pub fn next_index<'a>(names: impl IntoIterator<Item = &'a str>) -> u32 {
    names
        .into_iter()
        .filter_map(leading_number)
        .max()
        .map_or(1, |max| max.saturating_add(1))
}

pub fn file_name(index: u32, stem: Option<&str>, ext: &str) -> String {
    match stem {
        Some(stem) => format!("{index}-{}.{ext}", sanitize_stem(stem)),
        None => format!("{PASTED_STEM}-{index}.{ext}"),
    }
}

fn existing_names(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default()
}

fn claim_from(
    dir: &Path,
    first: u32,
    stem: Option<&str>,
    ext: &str,
) -> Result<(PathBuf, File), AttachError> {
    let mut index = first;
    for _ in 0..CLAIM_ATTEMPTS {
        let path = dir.join(file_name(index, stem, ext));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                index = index.saturating_add(1);
            }
            Err(error) => return Err(io_error(error)),
        }
    }
    Err(io_error(ErrorKind::AlreadyExists.into()))
}

fn claim(dir: &Path, stem: Option<&str>, ext: &str) -> Result<(PathBuf, File), AttachError> {
    std::fs::create_dir_all(dir).map_err(io_error)?;
    let names = existing_names(dir);
    claim_from(dir, next_index(names.iter().map(String::as_str)), stem, ext)
}

fn fill(target: &Path, write: impl FnOnce() -> std::io::Result<()>) -> Result<(), AttachError> {
    write().map_err(|error| {
        let _ = std::fs::remove_file(target);
        io_error(error)
    })
}

pub fn store_file(dir: &Path, source: &Path) -> Result<Attachment, AttachError> {
    let unsupported = || AttachError::Unsupported(format_label(source));
    let ext = source.extension().ok_or_else(unsupported)?;
    let media_type = image_media_type(ext).ok_or_else(unsupported)?;
    let mut input = File::open(source).map_err(io_error)?;
    check_size(input.metadata().map_err(io_error)?.len())?;
    let stem = source
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let (target, mut output) = claim(
        dir,
        Some(&stem),
        &ext.to_string_lossy().to_ascii_lowercase(),
    )?;
    fill(&target, || std::io::copy(&mut input, &mut output).map(drop))?;
    Ok(Attachment {
        path: target,
        media_type: media_type.to_owned(),
    })
}

pub struct ClipboardPicture<'a> {
    pub bytes: Cow<'a, [u8]>,
    pub ext: &'static str,
    pub media_type: &'static str,
}

fn format_name(format: ImageFormat) -> &'static str {
    match format {
        ImageFormat::Png => "PNG",
        ImageFormat::Jpeg => "JPEG",
        ImageFormat::Webp => "WEBP",
        ImageFormat::Gif => "GIF",
        ImageFormat::Svg => "SVG",
        ImageFormat::Bmp => "BMP",
        ImageFormat::Tiff => "TIFF",
        ImageFormat::Ico => "ICO",
        ImageFormat::Pnm => "PNM",
    }
}

fn convertible(format: ImageFormat) -> Option<image::ImageFormat> {
    match format {
        ImageFormat::Bmp => Some(image::ImageFormat::Bmp),
        ImageFormat::Tiff => Some(image::ImageFormat::Tiff),
        ImageFormat::Ico => Some(image::ImageFormat::Ico),
        ImageFormat::Pnm => Some(image::ImageFormat::Pnm),
        _ => None,
    }
}

fn to_png(bytes: &[u8], format: image::ImageFormat) -> Option<Vec<u8>> {
    let decoded = image::load_from_memory_with_format(bytes, format).ok()?;
    let mut png = Vec::new();
    decoded
        .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
        .ok()?;
    Some(png)
}

pub fn clipboard_picture(
    format: ImageFormat,
    bytes: &[u8],
) -> Result<ClipboardPicture<'_>, AttachError> {
    let native = match format {
        ImageFormat::Png => Some(("png", "image/png")),
        ImageFormat::Jpeg => Some(("jpg", "image/jpeg")),
        ImageFormat::Gif => Some(("gif", "image/gif")),
        ImageFormat::Webp => Some(("webp", "image/webp")),
        _ => None,
    };
    if let Some((ext, media_type)) = native {
        return Ok(ClipboardPicture {
            bytes: Cow::Borrowed(bytes),
            ext,
            media_type,
        });
    }
    let png = convertible(format)
        .and_then(|source| to_png(bytes, source))
        .ok_or_else(|| AttachError::Unsupported(format_name(format).to_owned()))?;
    Ok(ClipboardPicture {
        bytes: Cow::Owned(png),
        ext: "png",
        media_type: "image/png",
    })
}

pub fn store_clipboard(
    dir: &Path,
    picture: &ClipboardPicture<'_>,
) -> Result<Attachment, AttachError> {
    check_size(picture.bytes.len() as u64)?;
    let (target, mut output) = claim(dir, None, picture.ext)?;
    fill(&target, || output.write_all(&picture.bytes))?;
    Ok(Attachment {
        path: target,
        media_type: picture.media_type.to_owned(),
    })
}

pub fn discard(attachment: &Attachment) {
    if let Err(error) = std::fs::remove_file(&attachment.path) {
        tracing::warn!(%error, path = %attachment.path.display(), "failed to delete an attachment");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("argon-attach-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn stems_keep_letters_and_digits_and_collapse_the_rest() {
        assert_eq!(
            sanitize_stem("Captura de tela 2026"),
            "Captura-de-tela-2026"
        );
        assert_eq!(sanitize_stem("a..b//c"), "a-b-c");
        assert_eq!(sanitize_stem("ação_1"), "ação_1");
        assert_eq!(sanitize_stem("  !!"), FALLBACK_STEM);
        assert_eq!(sanitize_stem(""), FALLBACK_STEM);
        assert!(sanitize_stem(&"x".repeat(200)).chars().count() <= STEM_LIMIT);
    }

    #[test]
    fn file_names_number_named_and_pasted_images() {
        assert_eq!(file_name(3, Some("Tela 1"), "png"), "3-Tela-1.png");
        assert_eq!(file_name(2, None, "jpg"), "colada-2.jpg");
    }

    #[test]
    fn next_index_follows_the_highest_number_of_either_pattern() {
        assert_eq!(next_index([]), 1);
        assert_eq!(next_index(["1-a.png", "colada-4.png", "2-b.png"]), 5);
        assert_eq!(next_index(["notes.txt", "7-x.gif"]), 8);
    }

    #[test]
    fn room_runs_out_at_the_attachment_limit() {
        assert_eq!(check_room(0), Ok(()));
        assert_eq!(check_room(MAX_ATTACHMENTS - 1), Ok(()));
        assert_eq!(check_room(MAX_ATTACHMENTS), Err(AttachError::TooMany));
    }

    #[test]
    fn size_limit_is_inclusive() {
        assert_eq!(check_size(MAX_ATTACHMENT_BYTES), Ok(()));
        assert_eq!(
            check_size(MAX_ATTACHMENT_BYTES + 1),
            Err(AttachError::TooLarge)
        );
    }

    #[test]
    fn errors_read_as_the_composer_messages() {
        assert_eq!(
            AttachError::Unsupported("BMP".into()).message(),
            "Formato de imagem não suportado (BMP)"
        );
        assert_eq!(AttachError::TooLarge.message(), "Imagem maior que 5 MB");
        assert_eq!(
            AttachError::TooMany.message(),
            "Máximo de 8 imagens por mensagem"
        );
    }

    #[test]
    fn storing_a_file_copies_it_under_a_numbered_name() {
        let dir = scratch("file");
        let source = dir.join("Minha Tela.PNG");
        std::fs::write(&source, [1u8, 2, 3]).unwrap();
        let store = dir.join("attachments");

        let first = store_file(&store, &source).unwrap();
        let second = store_file(&store, &source).unwrap();

        assert_eq!(first.path, store.join("1-Minha-Tela.png"));
        assert_eq!(second.path, store.join("2-Minha-Tela.png"));
        assert_eq!(first.media_type, "image/png");
        assert_eq!(std::fs::read(&first.path).unwrap(), [1, 2, 3]);
        discard(&first);
        assert!(!first.path.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn claiming_skips_names_that_already_exist() {
        let dir = scratch("claim");
        std::fs::write(dir.join("1-a.png"), [7u8]).unwrap();
        std::fs::write(dir.join("2-a.png"), [7u8]).unwrap();

        let (path, _) = claim_from(&dir, 1, Some("a"), "png").unwrap();

        assert_eq!(path, dir.join("3-a.png"));
        assert_eq!(std::fs::read(dir.join("1-a.png")).unwrap(), [7]);
        let (next, _) = claim_from(&dir, 1, Some("a"), "png").unwrap();
        assert_eq!(next, dir.join("4-a.png"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_named_like_an_extension_is_unsupported() {
        let dir = scratch("bare");
        let source = dir.join("png");
        std::fs::write(&source, [1u8]).unwrap();
        assert_eq!(
            store_file(&dir.join("attachments"), &source),
            Err(AttachError::Unsupported("PNG".into()))
        );
        assert!(!dir.join("attachments").join("1-png.").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn storing_rejects_other_formats() {
        let dir = scratch("format");
        let source = dir.join("doc.pdf");
        std::fs::write(&source, [1u8]).unwrap();
        assert_eq!(
            store_file(&dir.join("attachments"), &source),
            Err(AttachError::Unsupported("PDF".into()))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pasted_pictures_are_named_colada() {
        let dir = scratch("paste");
        let picture = clipboard_picture(ImageFormat::Png, &[9, 9]).unwrap();
        let stored = store_clipboard(&dir, &picture).unwrap();
        assert_eq!(stored.path, dir.join("colada-1.png"));
        assert_eq!(std::fs::read(&stored.path).unwrap(), [9, 9]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn oversized_pastes_are_rejected() {
        let dir = scratch("big");
        let bytes = vec![0u8; MAX_ATTACHMENT_BYTES as usize + 1];
        let picture = clipboard_picture(ImageFormat::Jpeg, &bytes).unwrap();
        assert_eq!(store_clipboard(&dir, &picture), Err(AttachError::TooLarge));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bitmaps_become_png_and_svg_is_refused() {
        let mut bmp = Vec::new();
        image::RgbImage::new(2, 2)
            .write_to(&mut Cursor::new(&mut bmp), image::ImageFormat::Bmp)
            .unwrap();
        let picture = clipboard_picture(ImageFormat::Bmp, &bmp).unwrap();
        assert_eq!((picture.ext, picture.media_type), ("png", "image/png"));
        assert!(picture.bytes.starts_with(&[0x89, b'P', b'N', b'G']));
        assert_eq!(
            clipboard_picture(ImageFormat::Svg, b"<svg/>").err(),
            Some(AttachError::Unsupported("SVG".into()))
        );
        assert_eq!(
            clipboard_picture(ImageFormat::Bmp, b"junk").err(),
            Some(AttachError::Unsupported("BMP".into()))
        );
    }
}
